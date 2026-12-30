//! Bionic/libc shim table and real host-backed implementations (Fase 5).
//!
//! Android `x86_64` `.so` libraries always follow the System V AMD64 ABI, even
//! when hosted on Windows x86_64 (whose native C ABI is MS x64). Every host
//! shim exported to guest `.so` code therefore uses `extern "sysv64"` on
//! Windows x86_64 and `extern "C"` on all other targets.
//!
//! Clean-room: symbol names are public Android NDK / POSIX ABI names; all
//! implementations are written directly on top of Rust `std` with no bionic
//! source copied.

use std::alloc::{alloc, alloc_zeroed, dealloc, Layout};
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::CStr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Define guest-callable functions using SysV AMD64 ABI on Windows x86_64
/// and the native C ABI everywhere else (Linux x86_64/arm64, macOS arm64/x86_64).
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
macro_rules! guest_extern {
    (fn $name:ident ($($arg:ident : $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        unsafe extern "sysv64" fn $name ($($arg : $ty),*) $(-> $ret)? $body
    };
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
macro_rules! guest_extern {
    (fn $name:ident ($($arg:ident : $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        unsafe extern "C" fn $name ($($arg : $ty),*) $(-> $ret)? $body
    };
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
type GuestInitFn = unsafe extern "sysv64" fn();
#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
type GuestInitFn = unsafe extern "C" fn();

const ALLOC_HDR_SIZE: usize = 16;
const ALLOC_ALIGN: usize = 16;

#[repr(C)]
struct AllocHeader {
    size: usize,
    _pad: usize,
}

thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static GUEST_ERRNO: Cell<i32> = const { Cell::new(0) };
    #[allow(clippy::missing_const_for_thread_local)]
    static TLS_SLOTS: std::cell::RefCell<std::collections::BTreeMap<u32, usize>> =
        const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
}

static NEXT_TLS_KEY: AtomicU32 = AtomicU32::new(1);

fn log_buffer() -> &'static Mutex<Vec<String>> {
    static BUF: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    BUF.get_or_init(|| Mutex::new(Vec::new()))
}

fn push_android_log(prio: i32, tag: &str, msg: &str) {
    let level = match prio {
        2 => 'V',
        3 => 'D',
        4 => 'I',
        5 => 'W',
        6 => 'E',
        7 => 'F',
        _ => '?',
    };
    let line = format!("{level}/{tag}: {msg}");
    eprintln!("{line}");
    if let Ok(mut buf) = log_buffer().lock() {
        buf.push(line);
        if buf.len() > 2000 {
            let drain = buf.len() - 2000;
            buf.drain(0..drain);
        }
    }
}

/// Drain captured `__android_log_*` lines (used by tests and ADB logcat).
pub fn drain_android_logs() -> Vec<String> {
    if let Ok(mut buf) = log_buffer().lock() {
        std::mem::take(&mut *buf)
    } else {
        Vec::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShimKind {
    /// Return zero / do nothing (safe stub).
    StubZero,
    /// Return -1 / errno-style failure (safe stub).
    StubMinusOne,
    /// Backed by a host libc equivalent (per-OS shim).
    Host(&'static str),
}

// ---------------------------------------------------------------------------
// Memory allocation shims (16-byte header preserves SysV64 / SIMD alignment)
// ---------------------------------------------------------------------------

unsafe fn alloc_with_header(size: usize, zeroed: bool) -> *mut u8 {
    if size == 0 {
        return std::ptr::null_mut();
    }
    let Some(total) = size.checked_add(ALLOC_HDR_SIZE) else {
        return std::ptr::null_mut();
    };
    let Ok(layout) = Layout::from_size_align(total, ALLOC_ALIGN) else {
        return std::ptr::null_mut();
    };
    let raw = if zeroed {
        alloc_zeroed(layout)
    } else {
        alloc(layout)
    };
    if raw.is_null() {
        return std::ptr::null_mut();
    }
    *(raw as *mut AllocHeader) = AllocHeader { size, _pad: 0 };
    raw.add(ALLOC_HDR_SIZE)
}

guest_extern!(
    fn shim_malloc(size: usize) -> *mut u8 {
        alloc_with_header(size, false)
    }
);

guest_extern!(
    fn shim_calloc(nmemb: usize, size: usize) -> *mut u8 {
        let Some(total) = nmemb.checked_mul(size) else {
            return std::ptr::null_mut();
        };
        alloc_with_header(total, true)
    }
);

guest_extern!(
    fn shim_free(ptr: *mut u8) {
        if ptr.is_null() {
            return;
        }
        let raw = ptr.sub(ALLOC_HDR_SIZE);
        let hdr = &*(raw as *const AllocHeader);
        let total = hdr.size + ALLOC_HDR_SIZE;
        let layout = Layout::from_size_align_unchecked(total, ALLOC_ALIGN);
        dealloc(raw, layout);
    }
);

guest_extern!(
    fn shim_realloc(ptr: *mut u8, new_size: usize) -> *mut u8 {
        if ptr.is_null() {
            return shim_malloc(new_size);
        }
        if new_size == 0 {
            shim_free(ptr);
            return std::ptr::null_mut();
        }
        let raw = ptr.sub(ALLOC_HDR_SIZE);
        let old_size = (*(raw as *const AllocHeader)).size;
        let new_ptr = shim_malloc(new_size);
        if new_ptr.is_null() {
            return std::ptr::null_mut();
        }
        std::ptr::copy_nonoverlapping(ptr, new_ptr, old_size.min(new_size));
        shim_free(ptr);
        new_ptr
    }
);

// ---------------------------------------------------------------------------
// Memory / string shims
// ---------------------------------------------------------------------------

guest_extern!(
    fn shim_memcpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
        if !dst.is_null() && !src.is_null() && n > 0 {
            std::ptr::copy_nonoverlapping(src, dst, n);
        }
        dst
    }
);

guest_extern!(
    fn shim_memmove(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
        if !dst.is_null() && !src.is_null() && n > 0 {
            std::ptr::copy(src, dst, n);
        }
        dst
    }
);

guest_extern!(
    fn shim_memset(dst: *mut u8, val: i32, n: usize) -> *mut u8 {
        if !dst.is_null() && n > 0 {
            std::ptr::write_bytes(dst, val as u8, n);
        }
        dst
    }
);

guest_extern!(
    fn shim_memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        for i in 0..n {
            let ba = *a.add(i);
            let bb = *b.add(i);
            if ba != bb {
                return ba as i32 - bb as i32;
            }
        }
        0
    }
);

guest_extern!(
    fn shim_memchr(s: *const u8, c: i32, n: usize) -> *const u8 {
        if s.is_null() {
            return std::ptr::null();
        }
        let needle = c as u8;
        for i in 0..n {
            if *s.add(i) == needle {
                return s.add(i);
            }
        }
        std::ptr::null()
    }
);

guest_extern!(
    fn shim_strlen(s: *const i8) -> usize {
        if s.is_null() {
            return 0;
        }
        let mut len = 0usize;
        while *s.add(len) != 0 {
            len += 1;
        }
        len
    }
);

guest_extern!(
    fn shim_strcmp(a: *const u8, b: *const u8) -> i32 {
        let mut i = 0usize;
        loop {
            let ba = *a.add(i);
            let bb = *b.add(i);
            if ba != bb || ba == 0 {
                return ba as i32 - bb as i32;
            }
            i += 1;
        }
    }
);

guest_extern!(
    fn shim_strncmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        for i in 0..n {
            let ba = *a.add(i);
            let bb = *b.add(i);
            if ba != bb || ba == 0 {
                return ba as i32 - bb as i32;
            }
        }
        0
    }
);

guest_extern!(
    fn shim_strcpy(dst: *mut u8, src: *const u8) -> *mut u8 {
        let mut i = 0usize;
        loop {
            let b = *src.add(i);
            *dst.add(i) = b;
            if b == 0 {
                break;
            }
            i += 1;
        }
        dst
    }
);

guest_extern!(
    fn shim_strncpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
        let mut i = 0usize;
        while i < n {
            let b = *src.add(i);
            *dst.add(i) = b;
            i += 1;
            if b == 0 {
                break;
            }
        }
        while i < n {
            *dst.add(i) = 0;
            i += 1;
        }
        dst
    }
);

guest_extern!(
    fn shim_strcat(dst: *mut u8, src: *const u8) -> *mut u8 {
        let mut d = 0usize;
        while *dst.add(d) != 0 {
            d += 1;
        }
        shim_strcpy(dst.add(d), src);
        dst
    }
);

guest_extern!(
    fn shim_strchr(s: *const u8, c: i32) -> *const u8 {
        if s.is_null() {
            return std::ptr::null();
        }
        let needle = c as u8;
        let mut i = 0usize;
        loop {
            let b = *s.add(i);
            if b == needle {
                return s.add(i);
            }
            if b == 0 {
                return std::ptr::null();
            }
            i += 1;
        }
    }
);

guest_extern!(
    fn shim_strrchr(s: *const u8, c: i32) -> *const u8 {
        if s.is_null() {
            return std::ptr::null();
        }
        let needle = c as u8;
        let mut found = std::ptr::null();
        let mut i = 0usize;
        loop {
            let b = *s.add(i);
            if b == needle {
                found = s.add(i);
            }
            if b == 0 {
                return found;
            }
            i += 1;
        }
    }
);

guest_extern!(
    fn shim_strstr(haystack: *const u8, needle: *const u8) -> *const u8 {
        if haystack.is_null() || needle.is_null() {
            return std::ptr::null();
        }
        let h_len = shim_strlen(haystack as *const i8);
        let n_len = shim_strlen(needle as *const i8);
        if n_len == 0 {
            return haystack;
        }
        if n_len > h_len {
            return std::ptr::null();
        }
        for i in 0..=(h_len - n_len) {
            if shim_memcmp(haystack.add(i), needle, n_len) == 0 {
                return haystack.add(i);
            }
        }
        std::ptr::null()
    }
);

guest_extern!(
    fn shim_strdup(s: *const i8) -> *mut u8 {
        if s.is_null() {
            return std::ptr::null_mut();
        }
        let len = shim_strlen(s) + 1;
        let out = shim_malloc(len);
        if !out.is_null() {
            std::ptr::copy_nonoverlapping(s as *const u8, out, len);
        }
        out
    }
);

// ---------------------------------------------------------------------------
// Process / errno / time / Android logging shims
// ---------------------------------------------------------------------------

guest_extern!(
    fn shim_abort() -> ! {
        std::process::abort()
    }
);

guest_extern!(
    fn shim_exit(code: i32) -> ! {
        std::process::exit(code)
    }
);

guest_extern!(
    fn shim_errno() -> *mut i32 {
        GUEST_ERRNO.with(|c| c.as_ptr())
    }
);

guest_extern!(
    fn shim_time(tloc: *mut i64) -> i64 {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if !tloc.is_null() {
            *tloc = secs;
        }
        secs
    }
);

guest_extern!(
    fn shim_android_log_write(prio: i32, tag: *const i8, text: *const i8) -> i32 {
        let tag_s = if tag.is_null() {
            "nyawit"
        } else {
            CStr::from_ptr(tag).to_str().unwrap_or("nyawit")
        };
        let text_s = if text.is_null() {
            ""
        } else {
            CStr::from_ptr(text).to_str().unwrap_or("")
        };
        push_android_log(prio, tag_s, text_s);
        text_s.len() as i32
    }
);

guest_extern!(
    fn shim_android_log_print(prio: i32, tag: *const i8, fmt: *const i8) -> i32 {
        // Stable Rust cannot consume C varargs in sysv64/C ABI, so safely log the
        // tag and format string without touching extra argument registers/stack.
        shim_android_log_write(prio, tag, fmt)
    }
);

// ---------------------------------------------------------------------------
// pthread (single-process MVP semantics) / dlfcn / C++ guards / atomics
// ---------------------------------------------------------------------------

guest_extern!(
    fn shim_ret_zero() -> i32 {
        0
    }
);

guest_extern!(
    fn shim_pthread_self() -> usize {
        1
    }
);

guest_extern!(
    fn shim_pthread_once(control: *mut i32, init: Option<GuestInitFn>) -> i32 {
        if !control.is_null() && *control == 0 {
            *control = 1;
            if let Some(f) = init {
                f();
            }
            *control = 2;
        }
        0
    }
);

guest_extern!(
    fn shim_pthread_key_create(key_out: *mut u32, _dtor: usize) -> i32 {
        if key_out.is_null() {
            return 22; // EINVAL
        }
        let key = NEXT_TLS_KEY.fetch_add(1, Ordering::Relaxed);
        *key_out = key;
        0
    }
);

guest_extern!(
    fn shim_pthread_key_delete(key: u32) -> i32 {
        TLS_SLOTS.with(|m| {
            m.borrow_mut().remove(&key);
        });
        0
    }
);

guest_extern!(
    fn shim_pthread_getspecific(key: u32) -> usize {
        TLS_SLOTS.with(|m| m.borrow().get(&key).copied().unwrap_or(0))
    }
);

guest_extern!(
    fn shim_pthread_setspecific(key: u32, val: usize) -> i32 {
        TLS_SLOTS.with(|m| {
            m.borrow_mut().insert(key, val);
        });
        0
    }
);

guest_extern!(
    fn shim_dlopen(_filename: *const i8, _flags: i32) -> usize {
        0
    }
);

guest_extern!(
    fn shim_dlsym(_handle: usize, symbol: *const i8) -> usize {
        if symbol.is_null() {
            return 0;
        }
        let Ok(name) = CStr::from_ptr(symbol).to_str() else {
            return 0;
        };
        resolve_host_shim(name).unwrap_or(0) as usize
    }
);

guest_extern!(
    fn shim_dlerror() -> *const i8 {
        std::ptr::null()
    }
);

guest_extern!(
    fn shim_cxa_guard_acquire(guard: *mut u8) -> i32 {
        if guard.is_null() {
            return 0;
        }
        if *guard == 0 {
            1
        } else {
            0
        }
    }
);

guest_extern!(
    fn shim_cxa_guard_release(guard: *mut u8) {
        if !guard.is_null() {
            *guard = 1;
        }
    }
);

guest_extern!(
    fn shim_cxa_guard_abort(_guard: *mut u8) {}
);

guest_extern!(
    fn shim_atomic_load_8(ptr: *const AtomicU64, _order: i32) -> u64 {
        (*ptr).load(Ordering::SeqCst)
    }
);

guest_extern!(
    fn shim_atomic_store_8(ptr: *const AtomicU64, val: u64, _order: i32) {
        (*ptr).store(val, Ordering::SeqCst);
    }
);

guest_extern!(
    fn shim_atomic_add_8(ptr: *const AtomicU64, val: u64, _order: i32) -> u64 {
        (*ptr).fetch_add(val, Ordering::SeqCst)
    }
);

guest_extern!(
    fn shim_atomic_sub_8(ptr: *const AtomicU64, val: u64, _order: i32) -> u64 {
        (*ptr).fetch_sub(val, Ordering::SeqCst)
    }
);

guest_extern!(
    fn shim_atomic_exchange_8(ptr: *const AtomicU64, val: u64, _order: i32) -> u64 {
        (*ptr).swap(val, Ordering::SeqCst)
    }
);

guest_extern!(
    fn shim_sync_fetch_and_add(ptr: *const AtomicU64, val: u64) -> u64 {
        (*ptr).fetch_add(val, Ordering::SeqCst)
    }
);

guest_extern!(
    fn shim_sync_fetch_and_sub(ptr: *const AtomicU64, val: u64) -> u64 {
        (*ptr).fetch_sub(val, Ordering::SeqCst)
    }
);

/// Resolve a bionic/libc symbol name to a real, callable guest-ABI function
/// pointer inside the NyawitDroid host process.
pub fn resolve_host_shim(name: &str) -> Option<u64> {
    let addr: usize = match name {
        // Memory allocation
        "malloc" => shim_malloc as *const () as usize,
        "calloc" => shim_calloc as *const () as usize,
        "free" => shim_free as *const () as usize,
        "realloc" => shim_realloc as *const () as usize,
        // Memory / string
        "memcpy" => shim_memcpy as *const () as usize,
        "memmove" => shim_memmove as *const () as usize,
        "memset" => shim_memset as *const () as usize,
        "memcmp" => shim_memcmp as *const () as usize,
        "memchr" => shim_memchr as *const () as usize,
        "strlen" => shim_strlen as *const () as usize,
        "strcmp" => shim_strcmp as *const () as usize,
        "strncmp" => shim_strncmp as *const () as usize,
        "strcpy" => shim_strcpy as *const () as usize,
        "strncpy" => shim_strncpy as *const () as usize,
        "strcat" => shim_strcat as *const () as usize,
        "strchr" => shim_strchr as *const () as usize,
        "strrchr" => shim_strrchr as *const () as usize,
        "strstr" => shim_strstr as *const () as usize,
        "strdup" => shim_strdup as *const () as usize,
        // Process / errno / time / log
        "abort" | "__cxa_pure_virtual" | "__cxa_deleted_virtual" => {
            shim_abort as *const () as usize
        }
        "exit" => shim_exit as *const () as usize,
        "__errno" | "__errno_location" | "errno" => shim_errno as *const () as usize,
        "time" => shim_time as *const () as usize,
        "__android_log_write" => shim_android_log_write as *const () as usize,
        "__android_log_print" | "__android_log_vprint" => {
            shim_android_log_print as *const () as usize
        }
        // pthread (single-process MVP)
        "pthread_self" => shim_pthread_self as *const () as usize,
        "pthread_once" => shim_pthread_once as *const () as usize,
        "pthread_key_create" => shim_pthread_key_create as *const () as usize,
        "pthread_key_delete" => shim_pthread_key_delete as *const () as usize,
        "pthread_getspecific" => shim_pthread_getspecific as *const () as usize,
        "pthread_setspecific" => shim_pthread_setspecific as *const () as usize,
        "pthread_mutex_init"
        | "pthread_mutex_destroy"
        | "pthread_mutex_lock"
        | "pthread_mutex_unlock"
        | "pthread_cond_init"
        | "pthread_cond_destroy"
        | "pthread_cond_signal"
        | "pthread_cond_broadcast"
        | "pthread_attr_init"
        | "pthread_attr_destroy"
        | "pthread_attr_setdetachstate"
        | "dlclose" => shim_ret_zero as *const () as usize,
        // dlfcn
        "dlopen" => shim_dlopen as *const () as usize,
        "dlsym" => shim_dlsym as *const () as usize,
        "dlerror" => shim_dlerror as *const () as usize,
        // C++ guards
        "__cxa_guard_acquire" => shim_cxa_guard_acquire as *const () as usize,
        "__cxa_guard_release" => shim_cxa_guard_release as *const () as usize,
        "__cxa_guard_abort" => shim_cxa_guard_abort as *const () as usize,
        // Atomics
        "__atomic_load_8" => shim_atomic_load_8 as *const () as usize,
        "__atomic_store_8" => shim_atomic_store_8 as *const () as usize,
        "__atomic_add_8" => shim_atomic_add_8 as *const () as usize,
        "__atomic_sub_8" => shim_atomic_sub_8 as *const () as usize,
        "__atomic_exchange_8" => shim_atomic_exchange_8 as *const () as usize,
        "__sync_fetch_and_add" => shim_sync_fetch_and_add as *const () as usize,
        "__sync_fetch_and_sub" => shim_sync_fetch_and_sub as *const () as usize,
        _ => return None,
    };
    Some(addr as u64)
}

/// Public libc / bionic symbol names Android NDK apps commonly reference.
pub fn builtin_shims() -> HashMap<&'static str, ShimKind> {
    let mut m = HashMap::new();
    // memory / string
    for n in [
        "malloc", "free", "calloc", "realloc", "memcpy", "memmove", "memset", "memcmp", "memchr",
        "strlen", "strcmp", "strncmp", "strcpy", "strncpy", "strdup", "strstr", "strcat", "strchr",
        "strrchr", "abort", "exit",
    ] {
        m.insert(n, ShimKind::Host("libc"));
    }
    // logging
    for n in [
        "__android_log_print",
        "__android_log_write",
        "__android_log_vprint",
    ] {
        m.insert(n, ShimKind::Host("log"));
    }
    // pthread minimal
    for n in [
        "pthread_create",
        "pthread_join",
        "pthread_exit",
        "pthread_self",
        "pthread_mutex_lock",
        "pthread_mutex_unlock",
        "pthread_mutex_init",
        "pthread_mutex_destroy",
        "pthread_cond_wait",
        "pthread_cond_signal",
        "pthread_cond_broadcast",
        "pthread_cond_init",
        "pthread_cond_destroy",
        "pthread_key_create",
        "pthread_key_delete",
        "pthread_getspecific",
        "pthread_setspecific",
        "pthread_once",
        "pthread_attr_init",
        "pthread_attr_destroy",
        "pthread_attr_setdetachstate",
    ] {
        m.insert(n, ShimKind::Host("pthread"));
    }
    // dl
    for n in ["dlopen", "dlsym", "dlclose", "dlerror"] {
        m.insert(n, ShimKind::Host("dl"));
    }
    // stdio / file
    for n in [
        "fopen",
        "fclose",
        "fread",
        "fwrite",
        "fseek",
        "ftell",
        "fflush",
        "remove",
        "rename",
        "tmpfile",
        "fgets",
        "fputs",
        "fprintf",
        "printf",
        "sprintf",
        "snprintf",
        "vfprintf",
        "vsprintf",
        "vsnprintf",
    ] {
        m.insert(n, ShimKind::Host("libc"));
    }
    // time
    for n in [
        "time",
        "clock_gettime",
        "gettimeofday",
        "mktime",
        "localtime",
        "gmtime",
        "difftime",
        "strftime",
    ] {
        m.insert(n, ShimKind::Host("libc"));
    }
    // socket / errno
    for n in [
        "socket", "bind", "listen", "accept", "connect", "send", "recv", "close", "ioctl", "fcntl",
        "errno", "__errno",
    ] {
        m.insert(n, ShimKind::Host("libc"));
    }
    // atomic / compiler helpers
    for n in [
        "__atomic_load_8",
        "__atomic_store_8",
        "__atomic_add_8",
        "__atomic_sub_8",
        "__atomic_exchange_8",
        "__atomic_compare_exchange_8",
        "__sync_fetch_and_add",
        "__sync_fetch_and_sub",
        "__sync_val_compare_and_swap",
    ] {
        m.insert(n, ShimKind::Host("libatomic"));
    }
    // C++ / unwind (commonly referenced by NDK libs)
    for n in [
        "__cxa_guard_acquire",
        "__cxa_guard_release",
        "__cxa_guard_abort",
        "__cxa_pure_virtual",
        "__cxa_deleted_virtual",
        "__cxa_throw",
        "__cxa_begin_catch",
        "__cxa_end_catch",
        "_Unwind_RaiseException",
        "_Unwind_Resume",
        "_Unwind_Backtrace",
    ] {
        m.insert(n, ShimKind::Host("libunwind"));
    }
    m
}

/// Minimum Android API level where a public bionic/NDK symbol is guaranteed
/// available (used by Fase 8 per-level SDK image validation).
pub fn symbol_min_api(name: &str) -> u32 {
    match name {
        "__android_log_write" | "__android_log_print" | "__android_log_vprint" => 3,
        "dlopen" | "dlsym" | "dlclose" | "dlerror" => 1,
        "pthread_create" | "pthread_join" | "pthread_mutex_lock" | "pthread_once" => 1,
        "memfd_create" => 30,
        "getrandom" => 28,
        "android_get_device_api_level" => 29,
        "AImageReader_newWithUsage" => 26,
        _ => 21,
    }
}

/// Classify symbols for a target SDK API level into:
/// `(supported, missing, requires_newer_api)`.
pub fn classify_symbols_for_api<'a>(
    needed: impl Iterator<Item = &'a str>,
    api_level: u32,
) -> (Vec<String>, Vec<String>, Vec<(String, u32)>) {
    let table = builtin_shims();
    let mut ok = Vec::new();
    let mut missing = Vec::new();
    let mut newer = Vec::new();
    for n in needed {
        if !table.contains_key(n) {
            missing.push(n.to_string());
        } else {
            let min_api = symbol_min_api(n);
            if min_api > api_level {
                newer.push((n.to_string(), min_api));
            } else {
                ok.push(n.to_string());
            }
        }
    }
    ok.sort();
    ok.dedup();
    missing.sort();
    missing.dedup();
    newer.sort();
    newer.dedup();
    (ok, missing, newer)
}

pub fn classify_symbols<'a>(needed: impl Iterator<Item = &'a str>) -> (Vec<String>, Vec<String>) {
    let table = builtin_shims();
    let mut ok = Vec::new();
    let mut missing = Vec::new();
    for n in needed {
        if table.contains_key(n) {
            ok.push(n.to_string());
        } else {
            missing.push(n.to_string());
        }
    }
    ok.sort();
    ok.dedup();
    missing.sort();
    missing.dedup();
    (ok, missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_known_and_missing() {
        let (ok, missing) =
            classify_symbols(["malloc", "strlen", "some_vendor_symbol"].into_iter());
        assert!(ok.contains(&"malloc".to_string()));
        assert!(ok.contains(&"strlen".to_string()));
        assert!(missing.contains(&"some_vendor_symbol".to_string()));
    }

    #[test]
    fn pthread_and_dl_are_known() {
        let table = builtin_shims();
        assert!(table.contains_key("pthread_create"));
        assert!(table.contains_key("dlopen"));
        assert!(table.contains_key("__android_log_print"));
    }

    #[test]
    fn unknown_symbol_missing() {
        let (ok, missing) = classify_symbols(["totally_not_a_real_symbol"].into_iter());
        assert!(ok.is_empty());
        assert!(missing.contains(&"totally_not_a_real_symbol".to_string()));
    }

    #[test]
    fn real_host_shims_work() {
        assert!(resolve_host_shim("malloc").is_some());
        assert!(resolve_host_shim("free").is_some());
        assert!(resolve_host_shim("strlen").is_some());
        assert!(resolve_host_shim("__android_log_write").is_some());
        assert!(resolve_host_shim("definitely_unknown_sym").is_none());

        unsafe {
            let p = shim_malloc(32);
            assert!(!p.is_null());
            assert_eq!(p as usize % ALLOC_ALIGN, 0);
            shim_memset(p, b'A' as i32, 5);
            *p.add(5) = 0;
            assert_eq!(shim_strlen(p as *const i8), 5);
            let dup = shim_strdup(p as *const i8);
            assert_eq!(shim_strcmp(p, dup), 0);
            let p2 = shim_realloc(dup, 64);
            assert!(!p2.is_null());
            assert_eq!(shim_strcmp(p, p2), 0);
            shim_free(p2);
            shim_free(p);

            let tag = b"nytest\0";
            let msg = b"hello shim\0";
            shim_android_log_write(4, tag.as_ptr() as *const i8, msg.as_ptr() as *const i8);
            let logs = drain_android_logs();
            assert!(logs.iter().any(|l| l == "I/nytest: hello shim"));
        }
    }
}
