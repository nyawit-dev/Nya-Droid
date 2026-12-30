//! Native ELF executor (Fase 5 — Linux, macOS, and Windows).
//!
//! Maps PT_LOAD segments from loaded Android `.so` images into executable host
//! memory using W^X transitions, patches internal ELF relocations to real host
//! addresses, flushes the instruction cache where required, frees mappings on
//! `Drop`, and dispatches calls using the guest ABI (`extern "sysv64"` on
//! Windows x86_64, `extern "C"` on Unix).
//!
//! Clean-room: no AOSP/bionic source copied; follows public ELF64, JNI,
//! System V AMD64, AAPCS64, and Win32/POSIX virtual memory specs only.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::ffi::c_void;

use crate::elf::ElfError;
use crate::jni::{LiveJniContext, NativeBinding, RegisteredNative};
use crate::loader::LoadedImage;

// Win32 kernel32 virtual memory bindings (zero external dependencies).
#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;

    pub const MEM_COMMIT: u32 = 0x1000;
    pub const MEM_RESERVE: u32 = 0x2000;
    pub const MEM_RELEASE: u32 = 0x8000;

    pub const PAGE_NOACCESS: u32 = 0x01;
    pub const PAGE_READONLY: u32 = 0x02;
    pub const PAGE_READWRITE: u32 = 0x04;
    pub const PAGE_EXECUTE: u32 = 0x10;
    pub const PAGE_EXECUTE_READ: u32 = 0x20;
    pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;

    extern "system" {
        pub fn VirtualAlloc(
            lp_address: *mut c_void,
            dw_size: usize,
            fl_allocation_type: u32,
            fl_protect: u32,
        ) -> *mut c_void;
        pub fn VirtualProtect(
            lp_address: *mut c_void,
            dw_size: usize,
            fl_new_protect: u32,
            lpfl_old_protect: *mut u32,
        ) -> i32;
        pub fn VirtualFree(lp_address: *mut c_void, dw_size: usize, dw_free_type: u32) -> i32;
        pub fn GetCurrentProcess() -> *mut c_void;
        pub fn FlushInstructionCache(
            h_process: *mut c_void,
            lp_base_address: *const c_void,
            dw_size: usize,
        ) -> i32;
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
extern "C" {
    fn sys_icache_invalidate(start: *mut c_void, len: usize);
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
type GuestOnLoadFn = unsafe extern "sysv64" fn(*mut c_void, *mut c_void) -> i32;
#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
type GuestOnLoadFn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32;

/// Invoke a guest function address using the guest ABI (SysV64 on Windows
/// x86_64, native C ABI on Linux/macOS) with up to 8 integer/pointer args.
unsafe fn invoke_guest(host: *mut u8, args: &[u64]) -> u64 {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    match args.len() {
        0 => std::mem::transmute::<*mut u8, unsafe extern "sysv64" fn() -> u64>(host)(),
        1 => std::mem::transmute::<*mut u8, unsafe extern "sysv64" fn(u64) -> u64>(host)(args[0]),
        2 => std::mem::transmute::<*mut u8, unsafe extern "sysv64" fn(u64, u64) -> u64>(host)(
            args[0], args[1],
        ),
        3 => std::mem::transmute::<*mut u8, unsafe extern "sysv64" fn(u64, u64, u64) -> u64>(host)(
            args[0], args[1], args[2],
        ),
        4 => std::mem::transmute::<*mut u8, unsafe extern "sysv64" fn(u64, u64, u64, u64) -> u64>(
            host,
        )(args[0], args[1], args[2], args[3]),
        5 => std::mem::transmute::<
            *mut u8,
            unsafe extern "sysv64" fn(u64, u64, u64, u64, u64) -> u64,
        >(host)(args[0], args[1], args[2], args[3], args[4]),
        6 => std::mem::transmute::<
            *mut u8,
            unsafe extern "sysv64" fn(u64, u64, u64, u64, u64, u64) -> u64,
        >(host)(args[0], args[1], args[2], args[3], args[4], args[5]),
        7 => std::mem::transmute::<
            *mut u8,
            unsafe extern "sysv64" fn(u64, u64, u64, u64, u64, u64, u64) -> u64,
        >(host)(
            args[0], args[1], args[2], args[3], args[4], args[5], args[6],
        ),
        8 => std::mem::transmute::<
            *mut u8,
            unsafe extern "sysv64" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> u64,
        >(host)(
            args[0], args[1], args[2], args[3], args[4], args[5], args[6], args[7],
        ),
        _ => unreachable!(),
    }

    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    match args.len() {
        0 => std::mem::transmute::<*mut u8, unsafe extern "C" fn() -> u64>(host)(),
        1 => std::mem::transmute::<*mut u8, unsafe extern "C" fn(u64) -> u64>(host)(args[0]),
        2 => std::mem::transmute::<*mut u8, unsafe extern "C" fn(u64, u64) -> u64>(host)(
            args[0], args[1],
        ),
        3 => std::mem::transmute::<*mut u8, unsafe extern "C" fn(u64, u64, u64) -> u64>(host)(
            args[0], args[1], args[2],
        ),
        4 => std::mem::transmute::<*mut u8, unsafe extern "C" fn(u64, u64, u64, u64) -> u64>(host)(
            args[0], args[1], args[2], args[3],
        ),
        5 => std::mem::transmute::<*mut u8, unsafe extern "C" fn(u64, u64, u64, u64, u64) -> u64>(
            host,
        )(args[0], args[1], args[2], args[3], args[4]),
        6 => std::mem::transmute::<
            *mut u8,
            unsafe extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64,
        >(host)(args[0], args[1], args[2], args[3], args[4], args[5]),
        7 => std::mem::transmute::<
            *mut u8,
            unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, u64) -> u64,
        >(host)(
            args[0], args[1], args[2], args[3], args[4], args[5], args[6],
        ),
        8 => std::mem::transmute::<
            *mut u8,
            unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> u64,
        >(host)(
            args[0], args[1], args[2], args[3], args[4], args[5], args[6], args[7],
        ),
        _ => unreachable!(),
    }
}

/// Errors from native execution.
#[derive(Debug)]
pub enum ExecutionError {
    Elf(ElfError),
    NotImplemented(&'static str),
    SymbolNotFound(String),
    CallFailed(String),
    MmapFailed(String),
}

impl std::fmt::Display for ExecutionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExecutionError::Elf(e) => write!(f, "elf: {e}"),
            ExecutionError::NotImplemented(what) => {
                write!(f, "native execution not implemented: {what}")
            }
            ExecutionError::SymbolNotFound(sym) => write!(f, "symbol not found: {sym}"),
            ExecutionError::CallFailed(why) => write!(f, "native call failed: {why}"),
            ExecutionError::MmapFailed(why) => write!(f, "mmap failed: {why}"),
        }
    }
}

impl std::error::Error for ExecutionError {}

impl From<ElfError> for ExecutionError {
    fn from(e: ElfError) -> Self {
        ExecutionError::Elf(e)
    }
}

/// Memory protection flags for mapped segments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct Prot {
    pub read: bool,
    pub write: bool,
    pub exec: bool,
}

impl Prot {
    pub const NONE: Self = Self {
        read: false,
        write: false,
        exec: false,
    };
    pub const READ: Self = Self {
        read: true,
        write: false,
        exec: false,
    };
    pub const READ_WRITE: Self = Self {
        read: true,
        write: true,
        exec: false,
    };
    pub const READ_EXEC: Self = Self {
        read: true,
        write: false,
        exec: true,
    };
    pub const READ_WRITE_EXEC: Self = Self {
        read: true,
        write: true,
        exec: true,
    };
}

/// A mapped ELF segment in the executor address space.
#[derive(Debug, Clone)]
pub struct MappedSegment {
    pub image_idx: usize,
    pub vaddr: u64,
    pub memsz: u64,
    pub file_off: u64,
    pub filesz: u64,
    pub prot: Prot,
    /// Actual host address matching `vaddr` (populated by `map_segments`).
    pub host_addr: Option<u64>,
}

/// A native executor holding loaded `.so` images, keyed by library name.
#[derive(Debug, Default)]
pub struct NativeExecutor {
    images: Vec<(String, LoadedImage)>,
    segments: Vec<MappedSegment>,
    /// Allocated page-aligned host regions `(base, len)` freed on `Drop`.
    mapped_regions: Vec<(u64, usize)>,
    /// Entries dynamically registered via `(*env)->RegisterNatives`,
    /// keyed by `"class|method|sig"`.
    registered_natives: HashMap<String, RegisteredNative>,
    mapped: bool,
}

impl Drop for NativeExecutor {
    fn drop(&mut self) {
        #[cfg(unix)]
        for (base, len) in self.mapped_regions.drain(..) {
            unsafe {
                libc::munmap(base as *mut c_void, len);
            }
        }
        #[cfg(target_os = "windows")]
        for (base, _len) in self.mapped_regions.drain(..) {
            unsafe {
                win32::VirtualFree(base as *mut c_void, 0, win32::MEM_RELEASE);
            }
        }
    }
}

impl NativeExecutor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a loaded image `(name, image)` to the executor and record its
    /// PT_LOAD segments for mapping.
    ///
    /// Guest virtual addresses are stored as `image.base + ph.vaddr` so they
    /// match `resolve` (which returns `base + sym.value`).
    pub fn add_image(&mut self, name: String, image: LoadedImage) {
        let image_idx = self.images.len();
        let base = image.base;
        for ph in &image.elf.phdrs {
            if ph.ptype != 1 {
                continue;
            }
            let prot = Prot {
                read: ph.flags & 0x4 != 0,
                write: ph.flags & 0x2 != 0,
                exec: ph.flags & 0x1 != 0,
            };
            self.segments.push(MappedSegment {
                image_idx,
                vaddr: base.wrapping_add(ph.vaddr),
                memsz: ph.memsz,
                file_off: ph.offset,
                filesz: ph.filesz,
                prot,
                host_addr: None,
            });
        }
        self.mapped = false;
        self.images.push((name, image));
    }

    /// Record entries registered via `(*env)->RegisterNatives`.
    pub fn record_registered_natives(&mut self, regs: impl IntoIterator<Item = RegisteredNative>) {
        for r in regs {
            let key = format!("{}|{}|{}", r.class_name, r.method_name, r.signature);
            self.registered_natives.insert(key, r);
        }
    }

    /// Look up a dynamically registered native method host address.
    pub fn resolve_registered(
        &self,
        class_desc: &str,
        method_name: &str,
        sig: &str,
    ) -> Option<u64> {
        let cls = class_desc
            .trim_start_matches('L')
            .trim_end_matches(';')
            .replace('.', "/");
        let key = format!("{cls}|{method_name}|{sig}");
        self.registered_natives.get(&key).map(|r| r.fn_ptr)
    }

    pub fn registered_natives(&self) -> impl Iterator<Item = &RegisteredNative> {
        self.registered_natives.values()
    }

    fn build_image_page_ranges(&self, image_idx: usize) -> Vec<(u64, u64, Prot)> {
        let mut raw_ranges: Vec<(u64, u64, Prot)> = self
            .segments
            .iter()
            .filter(|seg| seg.image_idx == image_idx && seg.memsz > 0)
            .map(|seg| {
                let page_start = seg.vaddr & !0xfff;
                let page_end = (seg.vaddr + seg.memsz + 0xfff) & !0xfff;
                (page_start, page_end, seg.prot)
            })
            .collect();
        raw_ranges.sort_by_key(|r| r.0);

        let mut ranges: Vec<(u64, u64, Prot)> = Vec::new();
        for (start, end, prot) in raw_ranges {
            if let Some(last) = ranges.last_mut() {
                if start < last.1 {
                    last.1 = last.1.max(end);
                    last.2.read |= prot.read;
                    last.2.write |= prot.write;
                    last.2.exec |= prot.exec;
                    continue;
                }
            }
            ranges.push((start, end, prot));
        }
        ranges
    }

    /// Patch internal RELATIVE and intra-process symbol relocations to point to
    /// the real mapped host addresses (leaving host-shim addresses untouched).
    fn patch_internal_relocations(&self) {
        const R_X86_64_64: u32 = 1;
        const R_X86_64_GLOB_DAT: u32 = 6;
        const R_X86_64_JUMP_SLOT: u32 = 7;
        const R_X86_64_RELATIVE: u32 = 8;
        const R_AARCH64_ABS64: u32 = 257;
        const R_AARCH64_GLOB_DAT: u32 = 1025;
        const R_AARCH64_JUMP_SLOT: u32 = 1026;
        const R_AARCH64_RELATIVE: u32 = 1027;

        for (_name, img) in &self.images {
            let dynsyms = img.elf.dynsyms().unwrap_or_default();
            for sec_name in [".rela.dyn", ".rela.plt"] {
                let Ok(relas) = img.elf.rela_entries(sec_name) else {
                    continue;
                };
                for r in relas {
                    let slot_guest = img.base.wrapping_add(r.offset);
                    let Some(slot_host) = self.host_addr_for(slot_guest) else {
                        continue;
                    };
                    let patched: Option<u64> = match r.rtype {
                        R_X86_64_RELATIVE | R_AARCH64_RELATIVE => {
                            let target_guest = (img.base as i64).wrapping_add(r.addend) as u64;
                            self.host_addr_for(target_guest).map(|p| p as u64)
                        }
                        R_X86_64_64 | R_AARCH64_ABS64 => {
                            let sym = dynsyms.get(r.sym as usize);
                            if let Some(s) = sym {
                                if !s.is_undef() {
                                    let target_guest = img.base.wrapping_add(s.value);
                                    self.host_addr_for(target_guest)
                                        .map(|p| ((p as i64).wrapping_add(r.addend)) as u64)
                                } else {
                                    self.resolve(&s.name)
                                        .and_then(|g| self.host_addr_for(g))
                                        .map(|p| ((p as i64).wrapping_add(r.addend)) as u64)
                                }
                            } else {
                                None
                            }
                        }
                        R_X86_64_GLOB_DAT | R_X86_64_JUMP_SLOT | R_AARCH64_GLOB_DAT
                        | R_AARCH64_JUMP_SLOT => {
                            let sym = dynsyms.get(r.sym as usize);
                            if let Some(s) = sym {
                                if !s.is_undef() {
                                    let target_guest = img.base.wrapping_add(s.value);
                                    self.host_addr_for(target_guest).map(|p| p as u64)
                                } else {
                                    // Inter-library symbol → translate to host ptr;
                                    // host shims are already real host pointers so
                                    // leave them untouched.
                                    self.resolve(&s.name)
                                        .and_then(|g| self.host_addr_for(g))
                                        .map(|p| p as u64)
                                }
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let Some(val) = patched {
                        unsafe {
                            std::ptr::copy_nonoverlapping(val.to_le_bytes().as_ptr(), slot_host, 8);
                        }
                    }
                }
            }
        }
    }

    /// Map all recorded PT_LOAD segments into executable host memory using W^X.
    ///
    /// Each loaded image receives ONE contiguous virtual-memory reservation so
    /// RIP-relative / PC-relative references between `.text`, `.rodata`, `.got`,
    /// and `.data` remain exact at runtime.
    pub fn map_segments(&mut self) -> Result<(), ExecutionError> {
        if self.mapped {
            return Ok(());
        }

        let mut protect_plan: Vec<(u64, u64, usize, Prot)> = Vec::new();

        // 1. Reserve one contiguous RW region per image and assign host_addr.
        for image_idx in 0..self.images.len() {
            let ranges = self.build_image_page_ranges(image_idx);
            if ranges.is_empty() {
                continue;
            }
            let min_page = ranges.first().unwrap().0;
            let max_page = ranges.last().unwrap().1;
            let span = (max_page - min_page) as usize;
            let image_host_base = alloc_rw(span)?;
            self.mapped_regions.push((image_host_base, span));

            for seg in &mut self.segments {
                if seg.image_idx == image_idx && seg.memsz > 0 {
                    seg.host_addr = Some(image_host_base + (seg.vaddr - min_page));
                }
            }
            for (page_start, page_end, prot) in ranges {
                let host_start = image_host_base + (page_start - min_page);
                let len = (page_end - page_start) as usize;
                protect_plan.push((page_start, host_start, len, prot));
            }
        }

        // 2. Copy PT_LOAD file contents into mapped RW memory.
        for (_name, img) in &self.images {
            for ph in &img.elf.phdrs {
                if ph.ptype != 1 || ph.filesz == 0 {
                    continue;
                }
                let guest = img.base.wrapping_add(ph.vaddr);
                let dst = self.host_addr_for(guest).ok_or_else(|| {
                    ExecutionError::CallFailed(format!("no host mapping for guest 0x{guest:x}"))
                })?;
                let src = ph.vaddr as usize;
                let n = ph.filesz as usize;
                if src + n > img.mem.len() {
                    return Err(ExecutionError::CallFailed(format!(
                        "file data out of range for guest 0x{guest:x}"
                    )));
                }
                unsafe {
                    std::ptr::copy_nonoverlapping(img.mem.as_ptr().add(src), dst, n);
                }
            }
        }

        // 3. Re-patch internal relocations to real host addresses.
        self.patch_internal_relocations();

        // 4. Transition protections per segment range (W^X) and flush icache.
        for (page_start, host_start, len, prot) in protect_plan {
            protect_region(page_start, host_start, len, prot)?;
        }

        self.mapped = true;
        Ok(())
    }

    /// Host address for a guest virtual address, if mapped.
    pub fn host_addr_for(&self, vaddr: u64) -> Option<*mut u8> {
        for seg in &self.segments {
            if vaddr >= seg.vaddr && vaddr < seg.vaddr + seg.memsz {
                let offset = vaddr - seg.vaddr;
                return seg.host_addr.map(|h| (h + offset) as *mut u8);
            }
        }
        None
    }

    /// Resolve a symbol across all loaded images (returns guest vaddr).
    pub fn resolve(&self, symbol: &str) -> Option<u64> {
        for (_, img) in &self.images {
            if let Some(addr) = img.resolve(symbol) {
                return Some(addr);
            }
        }
        None
    }

    /// Host address for a symbol (guest vaddr → host ptr), if mapped.
    pub fn symbol_host_addr(&self, symbol: &str) -> Option<*mut u8> {
        let addr = self.resolve(symbol)?;
        self.host_addr_for(addr)
    }

    /// List loaded library names.
    pub fn libraries(&self) -> Vec<String> {
        self.images.iter().map(|(n, _)| n.clone()).collect()
    }

    /// Call `JNI_OnLoad` in the named library with a live ABI-compatible
    /// `JavaVM` / `JNIEnv`, capturing any `RegisterNatives` registrations.
    pub fn call_jni_on_load(
        &mut self,
        lib: &str,
        vm_ptr: u64,
        reserved: u64,
    ) -> Result<i32, ExecutionError> {
        self.map_segments()?;
        let sym_addr = {
            let (_, img) = self
                .images
                .iter()
                .find(|(n, _)| n == lib)
                .ok_or_else(|| ExecutionError::SymbolNotFound(lib.to_string()))?;
            img.resolve("JNI_OnLoad").ok_or_else(|| {
                ExecutionError::SymbolNotFound(format!("{lib}: JNI_OnLoad not exported"))
            })?
        };
        let host_addr = self
            .host_addr_for(sym_addr)
            .ok_or_else(|| ExecutionError::SymbolNotFound(format!("0x{sym_addr:x}")))?;

        let mut ctx = LiveJniContext::new(vm_ptr);
        let result = unsafe {
            let f: GuestOnLoadFn = std::mem::transmute(host_addr);
            f(ctx.java_vm_raw(), reserved as *mut c_void)
        };
        let regs = ctx.take_registered();
        self.record_registered_natives(regs);
        Ok(result)
    }

    /// Call a JNI native method function pointer (either a mapped guest vaddr
    /// or a direct host address registered via `RegisterNatives`) with a live
    /// `JNIEnv*` and `jclass`/`jobject` prepended.
    pub fn call_jni_method(
        &mut self,
        target_addr: u64,
        class_desc: &str,
        args: &[u64],
    ) -> Result<u64, ExecutionError> {
        self.map_segments()?;
        let host = self
            .host_addr_for(target_addr)
            .unwrap_or(target_addr as *mut u8);
        if host.is_null() {
            return Err(ExecutionError::SymbolNotFound("null native target".into()));
        }
        if args.len() > 6 {
            return Err(ExecutionError::CallFailed(
                "more than 6 JNI method args not yet supported".into(),
            ));
        }
        let mut ctx = LiveJniContext::new(0);
        let env_raw = ctx.jni_env_raw() as u64;
        let cls_ref = ctx.state_mut().find_class(class_desc).0;
        let mut full_args = Vec::with_capacity(2 + args.len());
        full_args.push(env_raw);
        full_args.push(cls_ref);
        full_args.extend_from_slice(args);
        let result = unsafe { invoke_guest(host, &full_args) };
        let regs = ctx.take_registered();
        self.record_registered_natives(regs);
        Ok(result)
    }

    /// Call a raw guest address with up to 8 u64 arguments using the guest ABI.
    pub fn call_address(&mut self, addr: u64, args: &[u64]) -> Result<u64, ExecutionError> {
        self.map_segments()?;
        let host = self
            .host_addr_for(addr)
            .ok_or_else(|| ExecutionError::SymbolNotFound(format!("0x{addr:x}")))?;
        if args.len() > 8 {
            return Err(ExecutionError::CallFailed(
                "more than 8 args not yet supported".into(),
            ));
        }
        Ok(unsafe { invoke_guest(host, args) })
    }

    /// Bind a JNI `native` method to a `.so` symbol via the executor.
    pub fn bind_native(&self, binding: &NativeBinding) -> Result<u64, ExecutionError> {
        match binding.address {
            Some(addr) => Ok(addr),
            None => Err(ExecutionError::SymbolNotFound(binding.symbol.clone())),
        }
    }

    /// Iterate mapped segments (for inspection / debugging).
    pub fn segments(&self) -> &[MappedSegment] {
        &self.segments
    }

    /// Whether segments have been mapped.
    pub fn is_mapped(&self) -> bool {
        self.mapped
    }
}

fn alloc_rw(len: usize) -> Result<u64, ExecutionError> {
    #[cfg(unix)]
    {
        let addr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_ANONYMOUS | libc::MAP_PRIVATE,
                -1,
                0,
            )
        };
        if addr == libc::MAP_FAILED {
            return Err(ExecutionError::MmapFailed(format!("mmap len={len}")));
        }
        Ok(addr as u64)
    }
    #[cfg(target_os = "windows")]
    {
        let addr = unsafe {
            win32::VirtualAlloc(
                std::ptr::null_mut(),
                len,
                win32::MEM_COMMIT | win32::MEM_RESERVE,
                win32::PAGE_READWRITE,
            )
        };
        if addr.is_null() {
            return Err(ExecutionError::MmapFailed(format!(
                "VirtualAlloc len={len} failed"
            )));
        }
        Ok(addr as u64)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = len;
        Err(ExecutionError::NotImplemented(
            "virtual memory mapping unsupported on this OS",
        ))
    }
}

fn protect_region(
    page_start: u64,
    host_base: u64,
    len: usize,
    prot: Prot,
) -> Result<(), ExecutionError> {
    #[cfg(unix)]
    {
        let mut prot_flags: libc::c_int = 0;
        if prot.read {
            prot_flags |= libc::PROT_READ;
        }
        if prot.write {
            prot_flags |= libc::PROT_WRITE;
        }
        if prot.exec {
            prot_flags |= libc::PROT_EXEC;
        }
        let rc = unsafe { libc::mprotect(host_base as *mut c_void, len, prot_flags) };
        if rc != 0 {
            return Err(ExecutionError::MmapFailed(format!(
                "mprotect guest 0x{page_start:x} len={len} rc={rc}"
            )));
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if prot.exec {
            unsafe {
                sys_icache_invalidate(host_base as *mut c_void, len);
            }
        }
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let win_prot = match (prot.read, prot.write, prot.exec) {
            (_, true, true) => win32::PAGE_EXECUTE_READWRITE,
            (false, false, true) => win32::PAGE_EXECUTE,
            (true, false, true) => win32::PAGE_EXECUTE_READ,
            (_, true, false) => win32::PAGE_READWRITE,
            (true, false, false) => win32::PAGE_READONLY,
            (false, false, false) => win32::PAGE_NOACCESS,
        };
        let mut old_prot: u32 = 0;
        let ok = unsafe {
            win32::VirtualProtect(host_base as *mut c_void, len, win_prot, &mut old_prot)
        };
        if ok == 0 {
            return Err(ExecutionError::MmapFailed(format!(
                "VirtualProtect guest 0x{page_start:x} len={len} failed"
            )));
        }
        if prot.exec {
            unsafe {
                win32::FlushInstructionCache(
                    win32::GetCurrentProcess(),
                    host_base as *const c_void,
                    len,
                );
            }
        }
        Ok(())
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = (page_start, host_base, len, prot);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::load_named_libs;

    fn minimal_bytes() -> Vec<u8> {
        let mut b = vec![0u8; 64];
        b[0..4].copy_from_slice(b"\x7fELF");
        b[4] = 2;
        b[5] = 1;
        b[16..18].copy_from_slice(&3u16.to_le_bytes());
        b[18..20].copy_from_slice(&62u16.to_le_bytes());
        b[20..24].copy_from_slice(&1u32.to_le_bytes());
        b[52..54].copy_from_slice(&64u16.to_le_bytes());
        b
    }

    #[test]
    fn executor_resolve_absent() {
        let exec = NativeExecutor::new();
        assert_eq!(exec.resolve("nonexistent_symbol"), None);
    }

    #[test]
    fn executor_bind_missing_symbol_errors() {
        let exec = NativeExecutor::new();
        let binding = NativeBinding {
            symbol: "Java_NativeApp_add".into(),
            address: None,
            host_shim: true,
        };
        assert!(exec.bind_native(&binding).is_err());
    }

    #[test]
    fn executor_map_segments_assigns_host_addrs() {
        let bytes = minimal_bytes();
        let loaded = load_named_libs(&[("libdemo.so".to_string(), bytes)], 0x7000_0000).unwrap();
        let (name, image, _report) = loaded.into_iter().next().unwrap();
        let mut exec = NativeExecutor::new();
        exec.add_image(name, image);
        assert!(exec.map_segments().is_ok());
        assert!(exec.is_mapped());
        assert!(exec.segments().is_empty());
    }

    #[test]
    fn host_addr_for_absent() {
        let exec = NativeExecutor::new();
        assert_eq!(exec.host_addr_for(0x1000), None);
    }

    /// Synthetic ELF64 x86_64 shared object with a single RWE PT_LOAD at vaddr 0x1000.
    fn synthetic_load_elf() -> Vec<u8> {
        let seg_off = 0x400usize;
        let seg_size = 0x400usize;
        let mut b = vec![0u8; seg_off + seg_size];
        b[0..4].copy_from_slice(b"\x7fELF");
        b[4] = 2;
        b[5] = 1;
        b[6] = 1;
        b[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        b[18..20].copy_from_slice(&62u16.to_le_bytes()); // x86_64
        b[20..24].copy_from_slice(&1u32.to_le_bytes());
        b[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
        b[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
        b[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
        b[56..58].copy_from_slice(&1u16.to_le_bytes()); // e_phnum
        b[58..60].copy_from_slice(&64u16.to_le_bytes()); // e_shentsize
        let ph = 64usize;
        b[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
        b[ph + 4..ph + 8].copy_from_slice(&7u32.to_le_bytes()); // R|W|E
        b[ph + 8..ph + 16].copy_from_slice(&(seg_off as u64).to_le_bytes());
        b[ph + 16..ph + 24].copy_from_slice(&0x1000u64.to_le_bytes());
        b[ph + 24..ph + 32].copy_from_slice(&0x1000u64.to_le_bytes());
        b[ph + 32..ph + 40].copy_from_slice(&(seg_size as u64).to_le_bytes());
        b[ph + 40..ph + 48].copy_from_slice(&(seg_size as u64).to_le_bytes());
        b[ph + 48..ph + 56].copy_from_slice(&0x1000u64.to_le_bytes());
        for i in 0..seg_size {
            b[seg_off + i] = (i % 251) as u8;
        }
        b
    }

    #[test]
    fn guest_vaddr_maps_to_host_with_base_offset() {
        let bytes = synthetic_load_elf();
        let base = 0x7000_0000u64;
        let loaded = load_named_libs(&[("libsynthetic.so".to_string(), bytes)], base).unwrap();
        let (name, image, _report) = loaded.into_iter().next().unwrap();
        assert_eq!(image.base, base);

        let mut exec = NativeExecutor::new();
        exec.add_image(name, image);
        exec.map_segments().expect("map_segments");

        let start = base.wrapping_add(0x1000);
        let end = base.wrapping_add(0x1400);
        assert!(exec.host_addr_for(start).is_some());
        assert!(exec.host_addr_for(end - 1).is_some());
        assert_eq!(exec.host_addr_for(start.wrapping_sub(0x1000)), None);
        assert_ne!(exec.host_addr_for(start), exec.host_addr_for(0x1000));
    }

    /// Build a real executable ELF64 x86_64 `.so` with SysV AMD64 machine code:
    /// - `harness_add(int a, int b) -> a + b`
    /// - `Java_NativeApp_add(JNIEnv*, jclass, int a, int b) -> a + b`
    /// - `JNI_OnLoad(JavaVM* vm, void* reserved)` which calls
    ///   `(*vm)->GetEnv(vm, &env, JNI_VERSION_1_6)` and returns `JNI_VERSION_1_6`
    /// - `call_strlen(const char* s)` which calls host `strlen` via `.rela.plt` GOT slot!
    #[cfg(target_arch = "x86_64")]
    fn build_sysv64_test_so() -> Vec<u8> {
        let mut b = vec![0u8; 0x3000];

        // Code section at file offset 0x1000, vaddr 0x1000 (RX)
        let code_off = 0x1000usize;

        // 0x1000: harness_add(edi=a, esi=b) -> eax = a + b
        //   8d 04 37   lea eax, [rdi + rsi]
        //   c3         ret
        let harness_add_vaddr = 0x1000u64;
        b[code_off..code_off + 4].copy_from_slice(&[0x8d, 0x04, 0x37, 0xc3]);

        // 0x1010: Java_NativeApp_add(rdi=env, rsi=cls, edx=a, ecx=b) -> eax = a + b
        //   8d 04 0a   lea eax, [rdx + rcx]
        //   c3         ret
        let java_add_vaddr = 0x1010u64;
        b[code_off + 0x10..code_off + 0x14].copy_from_slice(&[0x8d, 0x04, 0x0a, 0xc3]);

        // 0x1020: JNI_OnLoad(rdi=JavaVM*, rsi=reserved)
        //   sub rsp, 0x18              ; align stack & reserve &env at [rsp+8]
        //   mov rax, [rdi]             ; rax = vm->functions
        //   lea rsi, [rsp+8]           ; rsi = &env
        //   mov edx, 0x00010006        ; edx = JNI_VERSION_1_6
        //   call qword ptr [rax + 48]  ; slot 6 * 8 = 48 (GetEnv)
        //   test eax, eax
        //   jnz .fail
        //   mov eax, 0x00010006
        //   add rsp, 0x18
        //   ret
        // .fail:
        //   mov eax, -1
        //   add rsp, 0x18
        //   ret
        let on_load_vaddr = 0x1020u64;
        let on_load_code: &[u8] = &[
            0x48, 0x83, 0xec, 0x18, // sub rsp, 0x18
            0x48, 0x8b, 0x07, // mov rax, [rdi]
            0x48, 0x8d, 0x74, 0x24, 0x08, // lea rsi, [rsp+8]
            0xba, 0x06, 0x00, 0x01, 0x00, // mov edx, 0x00010006
            0xff, 0x50, 0x30, // call qword ptr [rax + 0x30]
            0x85, 0xc0, // test eax, eax
            0x75, 0x0a, // jnz +10 (.fail)
            0xb8, 0x06, 0x00, 0x01, 0x00, // mov eax, 0x00010006
            0x48, 0x83, 0xc4, 0x18, // add rsp, 0x18
            0xc3, // ret
            0xb8, 0xff, 0xff, 0xff, 0xff, // mov eax, -1
            0x48, 0x83, 0xc4, 0x18, // add rsp, 0x18
            0xc3, // ret
        ];
        b[code_off + 0x20..code_off + 0x20 + on_load_code.len()].copy_from_slice(on_load_code);

        // 0x1060: call_strlen(rdi=s) -> jmp qword ptr [rip + (0x2000 - 0x1066)]
        let call_strlen_vaddr = 0x1060u64;
        let got_strlen_vaddr = 0x2000u64;
        let disp = (got_strlen_vaddr as i64 - (call_strlen_vaddr as i64 + 6)) as i32;
        let mut jmp_got = [0xff, 0x25, 0, 0, 0, 0];
        jmp_got[2..6].copy_from_slice(&disp.to_le_bytes());
        b[code_off + 0x60..code_off + 0x66].copy_from_slice(&jmp_got);

        // Section metadata at file offset 0x2100..
        // .dynstr
        let dynstr_off = 0x2100usize;
        let mut dynstr = Vec::new();
        let add_str = |buf: &mut Vec<u8>, s: &str| -> u32 {
            let off = buf.len() as u32;
            buf.extend_from_slice(s.as_bytes());
            buf.push(0);
            off
        };
        let _ = add_str(&mut dynstr, "");
        let s_hadd = add_str(&mut dynstr, "harness_add");
        let s_jadd = add_str(&mut dynstr, "Java_NativeApp_add");
        let s_onload = add_str(&mut dynstr, "JNI_OnLoad");
        let s_cstrlen = add_str(&mut dynstr, "call_strlen");
        let s_strlen = add_str(&mut dynstr, "strlen");
        b[dynstr_off..dynstr_off + dynstr.len()].copy_from_slice(&dynstr);

        // .dynsym (24 bytes per Elf64_Sym)
        let dynsym_off = 0x2200usize;
        let write_sym = |buf: &mut [u8], idx: usize, name: u32, shndx: u16, val: u64| {
            let o = dynsym_off + idx * 24;
            buf[o..o + 4].copy_from_slice(&name.to_le_bytes());
            buf[o + 4] = 0x12; // STB_GLOBAL | STT_FUNC
            buf[o + 6..o + 8].copy_from_slice(&shndx.to_le_bytes());
            buf[o + 8..o + 16].copy_from_slice(&val.to_le_bytes());
        };
        // idx 0: NULL
        write_sym(&mut b, 1, s_hadd, 1, harness_add_vaddr);
        write_sym(&mut b, 2, s_jadd, 1, java_add_vaddr);
        write_sym(&mut b, 3, s_onload, 1, on_load_vaddr);
        write_sym(&mut b, 4, s_cstrlen, 1, call_strlen_vaddr);
        write_sym(&mut b, 5, s_strlen, 0, 0); // SHN_UNDEF (host shim!)

        // .rela.plt (24 bytes: offset, info=(sym<<32)|R_X86_64_JUMP_SLOT(7), addend=0)
        let relaplt_off = 0x2300usize;
        let info = (5u64 << 32) | 7u64;
        b[relaplt_off..relaplt_off + 8].copy_from_slice(&got_strlen_vaddr.to_le_bytes());
        b[relaplt_off + 8..relaplt_off + 16].copy_from_slice(&info.to_le_bytes());

        // .shstrtab
        let shstr_off = 0x2400usize;
        let mut shstr = Vec::new();
        let _ = add_str(&mut shstr, "");
        let n_text = add_str(&mut shstr, ".text");
        let n_data = add_str(&mut shstr, ".got.plt");
        let n_dynstr = add_str(&mut shstr, ".dynstr");
        let n_dynsym = add_str(&mut shstr, ".dynsym");
        let n_relaplt = add_str(&mut shstr, ".rela.plt");
        let n_shstr = add_str(&mut shstr, ".shstrtab");
        b[shstr_off..shstr_off + shstr.len()].copy_from_slice(&shstr);

        // ELF64 header
        let phoff = 64u64;
        let shoff = 0x2500u64;
        b[0..4].copy_from_slice(b"\x7fELF");
        b[4] = 2;
        b[5] = 1;
        b[6] = 1;
        b[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        b[18..20].copy_from_slice(&62u16.to_le_bytes()); // x86_64
        b[20..24].copy_from_slice(&1u32.to_le_bytes());
        b[32..40].copy_from_slice(&phoff.to_le_bytes());
        b[40..48].copy_from_slice(&shoff.to_le_bytes());
        b[52..54].copy_from_slice(&64u16.to_le_bytes());
        b[54..56].copy_from_slice(&56u16.to_le_bytes());
        b[56..58].copy_from_slice(&2u16.to_le_bytes()); // 2 PT_LOAD
        b[58..60].copy_from_slice(&64u16.to_le_bytes());
        b[60..62].copy_from_slice(&7u16.to_le_bytes()); // 7 sections
        b[62..64].copy_from_slice(&6u16.to_le_bytes()); // .shstrtab index

        // PHDR 0: RX code segment [0x1000..0x1100)
        let write_ph = |buf: &mut [u8], idx: usize, flags: u32, off: u64, vaddr: u64, sz: u64| {
            let o = phoff as usize + idx * 56;
            buf[o..o + 4].copy_from_slice(&1u32.to_le_bytes());
            buf[o + 4..o + 8].copy_from_slice(&flags.to_le_bytes());
            buf[o + 8..o + 16].copy_from_slice(&off.to_le_bytes());
            buf[o + 16..o + 24].copy_from_slice(&vaddr.to_le_bytes());
            buf[o + 24..o + 32].copy_from_slice(&vaddr.to_le_bytes());
            buf[o + 32..o + 40].copy_from_slice(&sz.to_le_bytes());
            buf[o + 40..o + 48].copy_from_slice(&sz.to_le_bytes());
            buf[o + 48..o + 56].copy_from_slice(&0x1000u64.to_le_bytes());
        };
        write_ph(&mut b, 0, 5, 0x1000, 0x1000, 0x100); // PF_R | PF_X
        write_ph(&mut b, 1, 6, 0x2000, 0x2000, 0x100); // PF_R | PF_W

        // Section headers
        let write_sh = |buf: &mut [u8],
                        idx: usize,
                        name: u32,
                        shtype: u32,
                        off: u64,
                        sz: u64,
                        link: u32,
                        entsize: u64| {
            let o = shoff as usize + idx * 64;
            buf[o..o + 4].copy_from_slice(&name.to_le_bytes());
            buf[o + 4..o + 8].copy_from_slice(&shtype.to_le_bytes());
            buf[o + 24..o + 32].copy_from_slice(&off.to_le_bytes());
            buf[o + 32..o + 40].copy_from_slice(&sz.to_le_bytes());
            buf[o + 40..o + 44].copy_from_slice(&link.to_le_bytes());
            buf[o + 56..o + 64].copy_from_slice(&entsize.to_le_bytes());
        };
        write_sh(&mut b, 1, n_text, 1, 0x1000, 0x100, 0, 0);
        write_sh(&mut b, 2, n_data, 1, 0x2000, 0x100, 0, 0);
        write_sh(
            &mut b,
            3,
            n_dynstr,
            3,
            dynstr_off as u64,
            dynstr.len() as u64,
            0,
            0,
        );
        write_sh(&mut b, 4, n_dynsym, 11, dynsym_off as u64, 6 * 24, 3, 24);
        write_sh(&mut b, 5, n_relaplt, 4, relaplt_off as u64, 24, 4, 24);
        write_sh(
            &mut b,
            6,
            n_shstr,
            3,
            shstr_off as u64,
            shstr.len() as u64,
            0,
            0,
        );

        b
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn executes_real_sysv64_elf_and_host_shim() {
        let so = build_sysv64_test_so();
        let loaded = load_named_libs(&[("libtest.so".to_string(), so)], 0x7000_0000).unwrap();
        let (name, image, report) = loaded.into_iter().next().unwrap();
        assert_eq!(report.applied, 1, "expected 1 JUMP_SLOT reloc applied");
        assert!(
            report.unresolved.is_empty(),
            "unresolved: {:?}",
            report.unresolved
        );

        let mut exec = NativeExecutor::new();
        exec.add_image(name.clone(), image);
        exec.map_segments().expect("map_segments");

        // 1. JNI_OnLoad calls (*vm)->GetEnv(vm, &env, JNI_VERSION_1_6)
        let ver = exec.call_jni_on_load(&name, 0x1234, 0).expect("JNI_OnLoad");
        assert_eq!(ver, crate::jni::JNI_VERSION_1_6);

        // 2. Raw SysV64 call: harness_add(20, 22) == 42
        let h_add = exec.resolve("harness_add").expect("harness_add");
        assert_eq!(exec.call_address(h_add, &[20, 22]).unwrap(), 42);

        // 3. JNI method call: Java_NativeApp_add(env, cls, 19, 23) == 42
        let j_add = exec
            .resolve("Java_NativeApp_add")
            .expect("Java_NativeApp_add");
        assert_eq!(
            exec.call_jni_method(j_add, "NativeApp", &[19, 23]).unwrap(),
            42
        );

        // 4. Guest ELF calls host bionic shim `strlen` through GOT/JUMP_SLOT!
        let c_strlen = exec.resolve("call_strlen").expect("call_strlen");
        let msg = b"NyawitDroid!\0";
        let len = exec
            .call_address(c_strlen, &[msg.as_ptr() as u64])
            .expect("call_strlen");
        assert_eq!(len, 12);
    }
}
