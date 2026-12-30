use std::fmt;

#[derive(Debug)]
pub enum ElfError {
    Message(String),
}
impl fmt::Display for ElfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ElfError::Message(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for ElfError {}
fn err(msg: impl Into<String>) -> ElfError {
    ElfError::Message(msg.into())
}
type R<T> = Result<T, ElfError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum ElfType {
    Exec = 2,
    Dyn = 3,
    Other(u16),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum Machine {
    X86_64 = 62,
    AArch64 = 183,
    Other(u16),
}

#[derive(Debug, Clone)]
pub struct ElfFile {
    pub bytes: Vec<u8>,
    pub is64: bool,
    pub little_endian: bool,
    pub etype: u16,
    pub machine: u16,
    pub entry: u64,
    pub phoff: u64,
    pub shoff: u64,
    pub phentsize: u16,
    pub phnum: u16,
    pub shentsize: u16,
    pub shnum: u16,
    pub shstrndx: u16,
    pub phdrs: Vec<Phdr>,
    pub shdrs: Vec<Shdr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Pt {
    Null = 0,
    Load = 1,
    Dynamic = 2,
    Interp = 3,
    Note = 4,
    Phdr = 6,
    Tls = 7,
    GnuEhFrame = 0x6474e550,
    GnuStack = 0x6474e551,
    GnuRelro = 0x6474e552,
    Other(u32),
}

#[derive(Debug, Clone)]
pub struct Phdr {
    pub ptype: u32,
    pub flags: u32,
    pub offset: u64,
    pub vaddr: u64,
    pub paddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub align: u64,
}

#[derive(Debug, Clone)]
pub struct Shdr {
    pub name_off: u32,
    pub shtype: u32,
    pub flags: u64,
    pub addr: u64,
    pub offset: u64,
    pub size: u64,
    pub link: u32,
    pub info: u32,
    pub addralign: u64,
    pub entsize: u64,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct DynEntry {
    pub tag: i64,
    pub val: u64,
}

#[derive(Debug, Clone)]
pub struct Sym {
    pub name: String,
    pub value: u64,
    pub size: u64,
    pub info: u8,
    pub other: u8,
    pub shndx: u16,
}

impl Sym {
    pub fn bind(&self) -> u8 {
        self.info >> 4
    }
    pub fn typ(&self) -> u8 {
        self.info & 0xf
    }
    pub fn is_undef(&self) -> bool {
        self.shndx == 0
    }
}

#[derive(Debug, Clone)]
pub struct Rela {
    pub offset: u64,
    pub sym: u32,
    pub rtype: u32,
    pub addend: i64,
}

impl ElfFile {
    pub fn parse(bytes: &[u8]) -> R<Self> {
        if bytes.len() < 16 || &bytes[0..4] != b"\x7fELF" {
            return Err(err("not an ELF file"));
        }
        let is64 = bytes[4] == 2;
        let little_endian = bytes[5] == 1;
        if !is64 {
            return Err(err("only ELF64 supported (Fase 5 MVP)"));
        }
        if !little_endian {
            return Err(err("only little-endian ELF supported"));
        }
        let rd16 = |off: usize| -> R<u16> {
            Ok(u16::from_le_bytes(
                bytes
                    .get(off..off + 2)
                    .ok_or_else(|| err("eof"))?
                    .try_into()
                    .unwrap(),
            ))
        };
        let rd32 = |off: usize| -> R<u32> {
            Ok(u32::from_le_bytes(
                bytes
                    .get(off..off + 4)
                    .ok_or_else(|| err("eof"))?
                    .try_into()
                    .unwrap(),
            ))
        };
        let rd64 = |off: usize| -> R<u64> {
            Ok(u64::from_le_bytes(
                bytes
                    .get(off..off + 8)
                    .ok_or_else(|| err("eof"))?
                    .try_into()
                    .unwrap(),
            ))
        };
        let etype = rd16(16)?;
        let machine = rd16(18)?;
        let entry = rd64(24)?;
        let phoff = rd64(32)?;
        let shoff = rd64(40)?;
        let phentsize = rd16(54)?;
        let phnum = rd16(56)?;
        let shentsize = rd16(58)?;
        let shnum = rd16(60)?;
        let shstrndx = rd16(62)?;

        let mut phdrs = Vec::new();
        for i in 0..(phnum as usize) {
            let o = phoff as usize + i * phentsize as usize;
            phdrs.push(Phdr {
                ptype: rd32(o)?,
                flags: rd32(o + 4)?,
                offset: rd64(o + 8)?,
                vaddr: rd64(o + 16)?,
                paddr: rd64(o + 24)?,
                filesz: rd64(o + 32)?,
                memsz: rd64(o + 40)?,
                align: rd64(o + 48)?,
            });
        }

        let mut shdrs = Vec::new();
        for i in 0..(shnum as usize) {
            let o = shoff as usize + i * shentsize as usize;
            shdrs.push(Shdr {
                name_off: rd32(o)?,
                shtype: rd32(o + 4)?,
                flags: rd64(o + 8)?,
                addr: rd64(o + 16)?,
                offset: rd64(o + 24)?,
                size: rd64(o + 32)?,
                link: rd32(o + 40)?,
                info: rd32(o + 44)?,
                addralign: rd64(o + 48)?,
                entsize: rd64(o + 56)?,
                name: String::new(),
            });
        }
        // resolve section names
        if (shstrndx as usize) < shdrs.len() {
            let strsh = shdrs[shstrndx as usize].clone();
            for sh in &mut shdrs {
                sh.name = read_cstr(bytes, strsh.offset as usize, sh.name_off as usize)
                    .unwrap_or_default();
            }
        }

        Ok(Self {
            bytes: bytes.to_vec(),
            is64,
            little_endian,
            etype,
            machine,
            entry,
            phoff,
            shoff,
            phentsize,
            phnum,
            shentsize,
            shnum,
            shstrndx,
            phdrs,
            shdrs,
        })
    }

    pub fn section_by_name(&self, name: &str) -> Option<&Shdr> {
        self.shdrs.iter().find(|s| s.name == name)
    }
    pub fn section_by_type(&self, shtype: u32) -> Option<&Shdr> {
        self.shdrs.iter().find(|s| s.shtype == shtype)
    }

    pub fn dyn_entries(&self) -> R<Vec<DynEntry>> {
        let sh = self
            .section_by_name(".dynamic")
            .or_else(|| self.section_by_type(6)); // SHT_DYNAMIC=6
        let Some(sh) = sh else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        let mut off = sh.offset as usize;
        let end = off + sh.size as usize;
        while off + 16 <= end {
            let tag = i64::from_le_bytes(self.bytes[off..off + 8].try_into().unwrap());
            let val = u64::from_le_bytes(self.bytes[off + 8..off + 16].try_into().unwrap());
            out.push(DynEntry { tag, val });
            if tag == 0 {
                break;
            }
            off += 16;
        }
        Ok(out)
    }

    pub fn dynstr(&self) -> R<Vec<u8>> {
        let sh = self
            .section_by_name(".dynstr")
            .or_else(|| self.section_by_type(3).filter(|s| s.name == ".dynstr"));
        let Some(sh) = sh else {
            return Ok(Vec::new());
        };
        let start = sh.offset as usize;
        let end = start + sh.size as usize;
        Ok(self.bytes.get(start..end).unwrap_or(&[]).to_vec())
    }

    pub fn dynsyms(&self) -> R<Vec<Sym>> {
        let sh = self
            .section_by_name(".dynsym")
            .or_else(|| self.section_by_type(11));
        let Some(sh) = sh else {
            return Ok(Vec::new());
        };
        let strtab = if (sh.link as usize) < self.shdrs.len() {
            let ss = &self.shdrs[sh.link as usize];
            self.bytes
                .get(ss.offset as usize..(ss.offset + ss.size) as usize)
                .unwrap_or(&[])
                .to_vec()
        } else {
            self.dynstr()?
        };
        parse_syms(&self.bytes, sh, &strtab)
    }

    pub fn rela_entries(&self, sh_name: &str) -> R<Vec<Rela>> {
        let Some(sh) = self.section_by_name(sh_name) else {
            return Ok(Vec::new());
        };
        parse_rela(&self.bytes, sh)
    }

    pub fn needed(&self) -> R<Vec<String>> {
        let dyns = self.dyn_entries()?;
        let strtab = self.dynstr()?;
        let mut out = Vec::new();
        for d in dyns {
            if d.tag == 1 {
                out.push(read_cstr_bytes(&strtab, d.val as usize));
            }
        }
        Ok(out)
    }
}

fn read_cstr(bytes: &[u8], base: usize, off: usize) -> Option<String> {
    let start = base.checked_add(off)?;
    let slice = bytes.get(start..)?;
    let end = slice.iter().position(|b| *b == 0).unwrap_or(slice.len());
    Some(String::from_utf8_lossy(&slice[..end]).into_owned())
}
fn read_cstr_bytes(bytes: &[u8], off: usize) -> String {
    let Some(slice) = bytes.get(off..) else {
        return String::new();
    };
    let end = slice.iter().position(|b| *b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

fn parse_syms(bytes: &[u8], sh: &Shdr, strtab: &[u8]) -> R<Vec<Sym>> {
    let mut out = Vec::new();
    let entsize = if sh.entsize == 0 {
        24
    } else {
        sh.entsize as usize
    };
    let mut off = sh.offset as usize;
    let end = off + sh.size as usize;
    while off + entsize <= end {
        let name_off = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        let info = bytes[off + 4];
        let other = bytes[off + 5];
        let shndx = u16::from_le_bytes(bytes[off + 6..off + 8].try_into().unwrap());
        let value = u64::from_le_bytes(bytes[off + 8..off + 16].try_into().unwrap());
        let size = u64::from_le_bytes(bytes[off + 16..off + 24].try_into().unwrap());
        let name = read_cstr_bytes(strtab, name_off);
        out.push(Sym {
            name,
            value,
            size,
            info,
            other,
            shndx,
        });
        off += entsize;
    }
    Ok(out)
}

fn parse_rela(bytes: &[u8], sh: &Shdr) -> R<Vec<Rela>> {
    let mut out = Vec::new();
    let entsize = if sh.entsize == 0 {
        24
    } else {
        sh.entsize as usize
    };
    let mut off = sh.offset as usize;
    let end = off + sh.size as usize;
    while off + entsize <= end {
        let offset = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
        let info = u64::from_le_bytes(bytes[off + 8..off + 16].try_into().unwrap());
        let addend = i64::from_le_bytes(bytes[off + 16..off + 24].try_into().unwrap());
        let sym = (info >> 32) as u32;
        let rtype = (info & 0xffff_ffff) as u32;
        out.push(Rela {
            offset,
            sym,
            rtype,
            addend,
        });
        off += entsize;
    }
    Ok(out)
}
