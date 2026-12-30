use crate::elf::{ElfError, ElfFile};
use std::collections::HashMap;

/// A loaded ELF image mapped into a host-owned buffer (MVP: no actual mmap/exec).
#[derive(Debug)]
pub struct LoadedImage {
    pub elf: ElfFile,
    pub base: u64,
    pub mem: Vec<u8>,
    pub symbols: HashMap<String, u64>,
    pub unsupported: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct RelocReport {
    pub applied: usize,
    pub unresolved: Vec<String>,
    pub unsupported_relocs: Vec<u32>,
}

impl LoadedImage {
    /// Load PT_LOAD segments into a contiguous buffer at `base`.
    pub fn load(bytes: &[u8], base: u64) -> Result<Self, ElfError> {
        let elf = ElfFile::parse(bytes)?;
        let mut max_end: u64 = 0;
        for ph in &elf.phdrs {
            if ph.ptype == 1 {
                let end = ph.vaddr + ph.memsz;
                if end > max_end {
                    max_end = end;
                }
            }
        }
        let mut mem = vec![0u8; max_end as usize];
        for ph in &elf.phdrs {
            if ph.ptype != 1 {
                continue;
            }
            let dst = ph.vaddr as usize;
            let src = ph.offset as usize;
            let n = ph.filesz as usize;
            if src + n <= elf.bytes.len() && dst + n <= mem.len() {
                mem[dst..dst + n].copy_from_slice(&elf.bytes[src..src + n]);
            }
        }
        let mut symbols = HashMap::new();
        for sym in elf.dynsyms().unwrap_or_default() {
            if !sym.name.is_empty() && !sym.is_undef() {
                symbols.insert(sym.name.clone(), base + sym.value);
            }
        }
        Ok(Self {
            elf,
            base,
            mem,
            symbols,
            unsupported: Vec::new(),
        })
    }

    pub fn resolve(&self, name: &str) -> Option<u64> {
        self.symbols.get(name).copied()
    }

    /// Apply RELA relocations from .rela.dyn and .rela.plt.
    /// `resolver` returns the absolute address for an undefined symbol.
    pub fn apply_relocations<F>(&mut self, mut resolver: F) -> Result<RelocReport, ElfError>
    where
        F: FnMut(&str) -> Option<u64>,
    {
        let dynsyms = self.elf.dynsyms().unwrap_or_default();
        let mut report = RelocReport {
            applied: 0,
            unresolved: Vec::new(),
            unsupported_relocs: Vec::new(),
        };
        for sec_name in [".rela.dyn", ".rela.plt"] {
            let relas = self.elf.rela_entries(sec_name)?;
            for r in relas {
                let sym = dynsyms.get(r.sym as usize);
                let sym_name = sym.map(|s| s.name.as_str()).unwrap_or("");
                let sym_val = if let Some(s) = sym {
                    if s.is_undef() {
                        resolver(&s.name)
                    } else {
                        Some(self.base + s.value)
                    }
                } else {
                    None
                };
                let ok =
                    self.apply_one(r.rtype, r.offset, r.addend, sym_val, sym_name, &mut report);
                if ok {
                    report.applied += 1;
                }
            }
        }
        report.unresolved.sort();
        report.unresolved.dedup();
        report.unsupported_relocs.sort();
        report.unsupported_relocs.dedup();
        self.unsupported = report.unresolved.clone();
        Ok(report)
    }

    fn apply_one(
        &mut self,
        rtype: u32,
        offset: u64,
        addend: i64,
        sym_val: Option<u64>,
        sym_name: &str,
        report: &mut RelocReport,
    ) -> bool {
        // x86_64
        const R_X86_64_NONE: u32 = 0;
        const R_X86_64_64: u32 = 1;
        const R_X86_64_GLOB_DAT: u32 = 6;
        const R_X86_64_JUMP_SLOT: u32 = 7;
        const R_X86_64_RELATIVE: u32 = 8;
        // aarch64
        const R_AARCH64_ABS64: u32 = 257;
        const R_AARCH64_GLOB_DAT: u32 = 1025;
        const R_AARCH64_JUMP_SLOT: u32 = 1026;
        const R_AARCH64_RELATIVE: u32 = 1027;

        match rtype {
            R_X86_64_NONE => true,
            R_X86_64_RELATIVE | R_AARCH64_RELATIVE => {
                let val = (self.base as i64 + addend) as u64;
                self.write_u64(offset, val)
            }
            R_X86_64_64 | R_AARCH64_ABS64 => {
                if let Some(s) = sym_val {
                    self.write_u64(offset, (s as i64 + addend) as u64)
                } else {
                    if !sym_name.is_empty() {
                        report.unresolved.push(sym_name.to_string());
                    }
                    false
                }
            }
            R_X86_64_GLOB_DAT | R_X86_64_JUMP_SLOT | R_AARCH64_GLOB_DAT | R_AARCH64_JUMP_SLOT => {
                if let Some(s) = sym_val {
                    self.write_u64(offset, s)
                } else {
                    if !sym_name.is_empty() {
                        report.unresolved.push(sym_name.to_string());
                    }
                    false
                }
            }
            other => {
                report.unsupported_relocs.push(other);
                false
            }
        }
    }

    fn write_u64(&mut self, offset: u64, value: u64) -> bool {
        let off = offset as usize;
        if off + 8 > self.mem.len() {
            return false;
        }
        self.mem[off..off + 8].copy_from_slice(&value.to_le_bytes());
        true
    }

    pub fn read_u64(&self, offset: u64) -> Option<u64> {
        let off = offset as usize;
        if off + 8 > self.mem.len() {
            return None;
        }
        Some(u64::from_le_bytes(self.mem[off..off + 8].try_into().ok()?))
    }
}

pub fn load_named_libs(
    libs: &[(String, Vec<u8>)],
    base_start: u64,
) -> Result<Vec<(String, LoadedImage, RelocReport)>, ElfError> {
    let mut out = Vec::new();
    let mut exported: HashMap<String, u64> = HashMap::new();
    let mut base = base_start;
    for (name, bytes) in libs {
        let mut img = LoadedImage::load(bytes, base)?;
        // Resolve undefined symbols against (1) previously loaded libraries in
        // this batch, then (2) real host-backed bionic/libc shim function pointers.
        let report = img.apply_relocations(|sym| {
            exported
                .get(sym)
                .copied()
                .or_else(|| crate::shim::resolve_host_shim(sym))
        })?;
        for (sym_name, sym_addr) in &img.symbols {
            exported.entry(sym_name.clone()).or_insert(*sym_addr);
        }
        base += ((img.mem.len() as u64) + 0x1000) & !0xfff;
        out.push((name.clone(), img, report));
    }
    Ok(out)
}
