//! Clean-room DEX parser for NyawitDroid (Fase 0).
//!
//! Parses the DEX container format from the published specification
//! (see `docs/PROVENANCE.md`): header, string/type/proto/field/method ids,
//! class definitions, class data, code items (including try/catch handler
//! lists), and the map list. All offsets are bounds-checked; malformed
//! input yields [`DexError`], never a panic.

pub mod opcode;

use std::fmt::Write as _;

const HEADER_SIZE: usize = 112;
const NO_INDEX: u32 = u32::MAX;
const ENDIAN_TAG: u32 = 0x1234_5678;

#[derive(Debug)]
pub enum DexError {
    Truncated { offset: usize, needed: usize },
    InvalidMagic,
    UnsupportedVersion(u32),
    UnsupportedEndian(u32),
    InvalidHeader(&'static str),
    InvalidChecksum { stored: u32, computed: u32 },
    InvalidOffset { context: &'static str, offset: u32 },
    InvalidIndex { what: &'static str, index: u32 },
    InvalidMutf8 { offset: u32 },
    UlebOverflow { offset: usize },
}

impl std::fmt::Display for DexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DexError::Truncated { offset, needed } => {
                write!(f, "truncated DEX at offset {offset} (need {needed} bytes)")
            }
            DexError::InvalidMagic => write!(f, "invalid DEX magic"),
            DexError::UnsupportedVersion(v) => write!(f, "unsupported DEX version {v}"),
            DexError::UnsupportedEndian(v) => write!(f, "unsupported endian tag 0x{v:08x}"),
            DexError::InvalidHeader(what) => write!(f, "invalid DEX header: {what}"),
            DexError::InvalidChecksum { stored, computed } => {
                write!(
                    f,
                    "bad Adler-32 checksum: stored {stored:#010x}, computed {computed:#010x}"
                )
            }
            DexError::InvalidOffset { context, offset } => {
                write!(f, "invalid offset {offset} for {context}")
            }
            DexError::InvalidIndex { what, index } => {
                write!(f, "invalid {what} index {index}")
            }
            DexError::InvalidMutf8 { offset } => write!(f, "invalid MUTF-8 string at {offset}"),
            DexError::UlebOverflow { offset } => write!(f, "ULEB128 overflow at offset {offset}"),
        }
    }
}

impl std::error::Error for DexError {}

type Result<T> = std::result::Result<T, DexError>;

fn u16_at(bytes: &[u8], off: usize) -> Result<u16> {
    let s = bytes.get(off..off + 2).ok_or(DexError::Truncated {
        offset: off,
        needed: 2,
    })?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(bytes: &[u8], off: usize) -> Result<u32> {
    let s = bytes.get(off..off + 4).ok_or(DexError::Truncated {
        offset: off,
        needed: 4,
    })?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn ensure_range(bytes: &[u8], context: &'static str, off: u32, size: u64) -> Result<()> {
    let start = off as usize;
    let end = start
        .checked_add(size as usize)
        .ok_or(DexError::InvalidOffset {
            context,
            offset: off,
        })?;
    if end <= bytes.len() {
        Ok(())
    } else {
        Err(DexError::InvalidOffset {
            context,
            offset: off,
        })
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8], pos: usize) -> Self {
        Self { bytes, pos }
    }
    fn u8(&mut self) -> Result<u8> {
        let b = *self.bytes.get(self.pos).ok_or(DexError::Truncated {
            offset: self.pos,
            needed: 1,
        })?;
        self.pos += 1;
        Ok(b)
    }
    fn u16(&mut self) -> Result<u16> {
        let v = u16_at(self.bytes, self.pos)?;
        self.pos += 2;
        Ok(v)
    }
    fn u32(&mut self) -> Result<u32> {
        let v = u32_at(self.bytes, self.pos)?;
        self.pos += 4;
        Ok(v)
    }
    fn uleb128(&mut self) -> Result<u32> {
        let start = self.pos;
        let mut result: u64 = 0;
        let mut shift = 0u32;
        loop {
            let byte = self.u8()?;
            result |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift >= 35 {
                return Err(DexError::UlebOverflow { offset: start });
            }
        }
        if result > u32::MAX as u64 {
            return Err(DexError::UlebOverflow { offset: start });
        }
        Ok(result as u32)
    }
    fn sleb128(&mut self) -> Result<i32> {
        let start = self.pos;
        let mut result: i64 = 0;
        let mut shift = 0u32;
        loop {
            let byte = self.u8()?;
            result |= ((byte & 0x7f) as i64) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                if shift < 64 && byte & 0x40 != 0 {
                    result |= -1i64 << shift;
                }
                break;
            }
            if shift >= 35 {
                return Err(DexError::UlebOverflow { offset: start });
            }
        }
        Ok(result as i32)
    }
}

/// Adler-32 as used for the DEX header checksum (over bytes 12..).
fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in bytes.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

/// Decode MUTF-8. Returns the string and the number of UTF-16 code units
/// it encodes (supplementary characters count as 2 via surrogate pairs,
/// each surrogate itself arrives as a 3-byte sequence).
fn decode_mutf8(bytes: &[u8], offset: u32) -> Result<(String, u32)> {
    let mut units: Vec<u16> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b0 = bytes[i];
        if b0 < 0x80 {
            units.push(b0 as u16);
            i += 1;
        } else if b0 & 0xe0 == 0xc0 {
            if i + 1 >= bytes.len() || bytes[i + 1] & 0xc0 != 0x80 {
                return Err(DexError::InvalidMutf8 { offset });
            }
            let unit = (((b0 & 0x1f) as u16) << 6) | ((bytes[i + 1] & 0x3f) as u16);
            units.push(unit);
            i += 2;
        } else if b0 & 0xf0 == 0xe0 {
            if i + 2 >= bytes.len() || bytes[i + 1] & 0xc0 != 0x80 || bytes[i + 2] & 0xc0 != 0x80 {
                return Err(DexError::InvalidMutf8 { offset });
            }
            let unit = (((b0 & 0x0f) as u16) << 12)
                | (((bytes[i + 1] & 0x3f) as u16) << 6)
                | ((bytes[i + 2] & 0x3f) as u16);
            units.push(unit);
            i += 3;
        } else {
            return Err(DexError::InvalidMutf8 { offset });
        }
    }
    let count = units.len() as u32;
    let mut s = String::new();
    let mut i = 0usize;
    while i < units.len() {
        let u = units[i];
        if (0xd800..0xdc00).contains(&(u as u32))
            && i + 1 < units.len()
            && (0xdc00..0xe000).contains(&(units[i + 1] as u32))
        {
            let hi = (u as u32) - 0xd800;
            let lo = (units[i + 1] as u32) - 0xdc00;
            let cp = 0x1_0000 + ((hi << 10) | lo);
            s.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
            i += 2;
        } else {
            s.push(char::from_u32(u as u32).unwrap_or('\u{fffd}'));
            i += 1;
        }
    }
    Ok((s, count))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proto {
    pub shorty: String,
    pub return_type: String,
    pub params: Vec<String>,
}

impl Proto {
    /// `(params)return` signature, e.g. `(Ljava/lang/String;)V`.
    pub fn signature(&self) -> String {
        let mut s = String::from("(");
        for p in &self.params {
            s.push_str(p);
        }
        s.push(')');
        s.push_str(&self.return_type);
        s
    }
    /// Slotted register width of this proto's parameter list alone
    /// (wide `J`/`D` parameters count 2; `this` is not included).
    pub fn param_slots(&self) -> usize {
        self.params.iter().map(|p| slot_width(p)).sum()
    }
}

/// Register slots occupied by a type descriptor (`J`/`D` are wide: 2).
pub fn slot_width(type_desc: &str) -> usize {
    match type_desc {
        "J" | "D" => 2,
        _ => 1,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRef {
    pub class_idx: u16,
    pub type_idx: u16,
    pub name_idx: u32,
    pub class: String,
    pub type_: String,
    pub name: String,
}

impl FieldRef {
    /// `Class;->name:Type` rendering.
    pub fn describe(&self) -> String {
        format!("{};->{}:{}", self.class, self.name, self.type_)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodRef {
    pub class_idx: u16,
    pub proto_idx: u16,
    pub name_idx: u32,
    pub class: String,
    pub name: String,
    pub proto: Proto,
}

impl MethodRef {
    pub fn signature(&self) -> String {
        self.proto.signature()
    }
    /// `Class;->name(sig)` rendering.
    pub fn describe(&self) -> String {
        format!("{};->{}{}", self.class, self.name, self.proto.signature())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedField {
    pub field_idx: u32,
    pub access_flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedMethod {
    pub method_idx: u32,
    pub access_flags: u32,
    pub code_off: u32,
    pub code: Option<CodeItem>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ClassData {
    pub static_fields: Vec<EncodedField>,
    pub instance_fields: Vec<EncodedField>,
    pub direct_methods: Vec<EncodedMethod>,
    pub virtual_methods: Vec<EncodedMethod>,
}

impl ClassData {
    pub fn all_methods(&self) -> impl Iterator<Item = &EncodedMethod> {
        self.direct_methods
            .iter()
            .chain(self.virtual_methods.iter())
    }
    pub fn all_fields(&self) -> impl Iterator<Item = &EncodedField> {
        self.static_fields.iter().chain(self.instance_fields.iter())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TryItem {
    pub start_addr: u32,
    pub insn_count: u32,
    pub handler_off: u32,
    /// Index into `CodeItem::handlers` resolved from `handler_off`
    /// during parsing (`usize::MAX` if it could not be resolved).
    pub handler_index: usize,
}

/// One catch handler: ordered `(type_idx, address)` pairs; `type_idx`
/// is `None` for the catch-all handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatchHandler {
    pub entries: Vec<(Option<u32>, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeItem {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    pub debug_info_off: u32,
    pub insns: Vec<u16>,
    pub tries: Vec<TryItem>,
    pub handlers: Vec<CatchHandler>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassDef {
    pub class_idx: u32,
    pub class: String,
    pub access_flags: u32,
    pub superclass_idx: u32,
    pub superclass: Option<String>,
    pub interfaces: Vec<String>,
    pub source_file: Option<String>,
    pub annotations_off: u32,
    pub static_values_off: u32,
    pub class_data: Option<ClassData>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapItem {
    pub type_: u16,
    pub size: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DexFile {
    pub version: u32,
    pub strings: Vec<String>,
    pub types: Vec<String>,
    pub protos: Vec<Proto>,
    pub fields: Vec<FieldRef>,
    pub methods: Vec<MethodRef>,
    pub class_defs: Vec<ClassDef>,
    pub map: Vec<MapItem>,
}

fn get_str<'a>(table: &'a [String], idx: u32, what: &'static str) -> Result<&'a str> {
    table
        .get(idx as usize)
        .map(String::as_str)
        .ok_or(DexError::InvalidIndex { what, index: idx })
}

fn parse_type_list(bytes: &[u8], off: u32, types: &[String]) -> Result<Vec<String>> {
    if off == 0 {
        return Ok(Vec::new());
    }
    ensure_range(bytes, "type_list", off, 4)?;
    let size = u32_at(bytes, off as usize)?;
    ensure_range(bytes, "type_list", off, 4 + 2 * size as u64)?;
    let mut out = Vec::with_capacity(size as usize);
    for i in 0..size {
        let idx = u16_at(bytes, off as usize + 4 + 2 * i as usize)?;
        out.push(get_str(types, idx as u32, "type")?.to_owned());
    }
    Ok(out)
}

fn parse_code_item(bytes: &[u8], code_off: u32) -> Result<CodeItem> {
    ensure_range(bytes, "code_item", code_off, 16)?;
    let base = code_off as usize;
    let mut r = Reader::new(bytes, base);
    let registers_size = r.u16()?;
    let ins_size = r.u16()?;
    let outs_size = r.u16()?;
    let tries_size = r.u16()?;
    let debug_info_off = r.u32()?;
    let insns_size = r.u32()?;
    ensure_range(
        bytes,
        "code_item insns",
        (base + 16) as u32,
        2 * insns_size as u64,
    )?;
    let mut insns = Vec::with_capacity(insns_size as usize);
    for _ in 0..insns_size {
        insns.push(r.u16()?);
    }
    let mut tries = Vec::new();
    let mut handlers = Vec::new();
    if tries_size > 0 {
        // Padding to a 4-byte boundary if insns count is odd.
        if insns_size % 2 == 1 {
            let _ = r.u16()?;
        }
        ensure_range(bytes, "tries", r.pos as u32, 8 * tries_size as u64)?;
        for _ in 0..tries_size {
            // TryItem is 8 bytes: start_addr u32, insn_count u16,
            // handler_off u16. handler_off is relative to the start
            // of the encoded_catch_handler_list (verified vs dexdump).
            let start_addr = r.u32()?;
            let insn_count = r.u16()? as u32;
            let handler_off = r.u16()? as u32;
            tries.push(TryItem {
                start_addr,
                insn_count,
                handler_off,
                handler_index: usize::MAX,
            });
        }
        // The encoded catch-handler list sits immediately after the
        // tries. Each TryItem.handler_off is the byte offset (from the
        // *list* start) of its encoded_catch_handler, so track each
        // handler's offset relative to the list while parsing and
        // resolve handler_index per try. (Verified against dexdump on
        // a generated try/catch/finally sample; see PROVENANCE.)
        {
            let list_off = r.pos;
            ensure_range(bytes, "catch handlers", list_off as u32, 1)?;
            let mut hr = Reader::new(bytes, list_off);
            let handler_count = hr.uleb128()?;
            let mut handler_offsets: Vec<usize> = Vec::with_capacity(handler_count as usize);
            for _ in 0..handler_count {
                handler_offsets.push(hr.pos - list_off);
                let size = hr.sleb128()?;
                let catch_all = size <= 0;
                let count = size.unsigned_abs();
                let mut entries = Vec::with_capacity(count as usize + usize::from(catch_all));
                for _ in 0..count {
                    let type_idx = hr.uleb128()?;
                    let addr = hr.uleb128()?;
                    entries.push((Some(type_idx), addr));
                }
                if catch_all {
                    let addr = hr.uleb128()?;
                    entries.push((None, addr));
                }
                handlers.push(CatchHandler { entries });
            }
            for t in tries.iter_mut() {
                t.handler_index = handler_offsets
                    .iter()
                    .position(|off| *off == t.handler_off as usize)
                    .unwrap_or(usize::MAX);
            }
        }
    }
    Ok(CodeItem {
        registers_size,
        ins_size,
        outs_size,
        debug_info_off,
        insns,
        tries,
        handlers,
    })
}

impl DexFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < HEADER_SIZE {
            return Err(DexError::Truncated {
                offset: 0,
                needed: HEADER_SIZE,
            });
        }
        if &bytes[0..4] != b"dex\n" || bytes[7] != 0 {
            return Err(DexError::InvalidMagic);
        }
        let mut version: u32 = 0;
        for &b in &bytes[4..7] {
            if !b.is_ascii_digit() {
                return Err(DexError::InvalidMagic);
            }
            version = version * 10 + (b - b'0') as u32;
        }
        if !(35..=41).contains(&version) {
            return Err(DexError::UnsupportedVersion(version));
        }
        let file_size = u32_at(bytes, 32)?;
        if file_size as usize != bytes.len() {
            return Err(DexError::InvalidHeader(
                "file_size does not match input length",
            ));
        }
        if u32_at(bytes, 36)? as usize != HEADER_SIZE {
            return Err(DexError::InvalidHeader("header_size is not 112"));
        }
        let endian = u32_at(bytes, 40)?;
        if endian != ENDIAN_TAG {
            return Err(DexError::UnsupportedEndian(endian));
        }
        let stored_checksum = u32_at(bytes, 8)?;
        let computed = adler32(&bytes[12..]);
        if stored_checksum != computed {
            return Err(DexError::InvalidChecksum {
                stored: stored_checksum,
                computed,
            });
        }

        let sec = |size_off: usize, off_off: usize| -> Result<(u32, u32)> {
            Ok((u32_at(bytes, size_off)?, u32_at(bytes, off_off)?))
        };

        // Strings.
        let (string_count, string_off) = sec(56, 60)?;
        ensure_range(bytes, "string_ids", string_off, 4 * string_count as u64)?;
        let mut strings = Vec::with_capacity(string_count as usize);
        for i in 0..string_count as usize {
            let data_off = u32_at(bytes, string_off as usize + 4 * i)?;
            ensure_range(bytes, "string_data", data_off, 1)?;
            let mut r = Reader::new(bytes, data_off as usize);
            let utf16_size = r.uleb128()?;
            let start = r.pos;
            let mut end = start;
            while end < bytes.len() && bytes[end] != 0 {
                end += 1;
            }
            if end >= bytes.len() {
                return Err(DexError::InvalidMutf8 { offset: data_off });
            }
            let (s, units) = decode_mutf8(&bytes[start..end], data_off)?;
            if units != utf16_size {
                return Err(DexError::InvalidMutf8 { offset: data_off });
            }
            strings.push(s);
        }

        // Types.
        let (type_count, type_off) = sec(64, 68)?;
        ensure_range(bytes, "type_ids", type_off, 4 * type_count as u64)?;
        let mut types = Vec::with_capacity(type_count as usize);
        for i in 0..type_count as usize {
            let desc_idx = u32_at(bytes, type_off as usize + 4 * i)?;
            types.push(get_str(&strings, desc_idx, "string")?.to_owned());
        }

        // Protos.
        let (proto_count, proto_off) = sec(72, 76)?;
        ensure_range(bytes, "proto_ids", proto_off, 12 * proto_count as u64)?;
        let mut protos = Vec::with_capacity(proto_count as usize);
        for i in 0..proto_count {
            let base = proto_off as usize + 12 * i as usize;
            let shorty_idx = u32_at(bytes, base)?;
            let return_idx = u32_at(bytes, base + 4)?;
            let params_off = u32_at(bytes, base + 8)?;
            protos.push(Proto {
                shorty: get_str(&strings, shorty_idx, "string")?.to_owned(),
                return_type: get_str(&types, return_idx, "type")?.to_owned(),
                params: parse_type_list(bytes, params_off, &types)?,
            });
        }

        // Fields.
        let (field_count, field_off) = sec(80, 84)?;
        ensure_range(bytes, "field_ids", field_off, 8 * field_count as u64)?;
        let mut fields = Vec::with_capacity(field_count as usize);
        for i in 0..field_count {
            let base = field_off as usize + 8 * i as usize;
            let class_idx = u16_at(bytes, base)?;
            let type_idx = u16_at(bytes, base + 2)?;
            let name_idx = u32_at(bytes, base + 4)?;
            fields.push(FieldRef {
                class_idx,
                type_idx,
                name_idx,
                class: get_str(&types, class_idx as u32, "type")?.to_owned(),
                type_: get_str(&types, type_idx as u32, "type")?.to_owned(),
                name: get_str(&strings, name_idx, "string")?.to_owned(),
            });
        }

        // Methods.
        let (method_count, method_off) = sec(88, 92)?;
        ensure_range(bytes, "method_ids", method_off, 8 * method_count as u64)?;
        let mut methods = Vec::with_capacity(method_count as usize);
        for i in 0..method_count {
            let base = method_off as usize + 8 * i as usize;
            let class_idx = u16_at(bytes, base)?;
            let proto_idx = u16_at(bytes, base + 2)?;
            let name_idx = u32_at(bytes, base + 4)?;
            let proto = protos
                .get(proto_idx as usize)
                .cloned()
                .ok_or(DexError::InvalidIndex {
                    what: "proto",
                    index: proto_idx as u32,
                })?;
            methods.push(MethodRef {
                class_idx,
                proto_idx,
                name_idx,
                class: get_str(&types, class_idx as u32, "type")?.to_owned(),
                name: get_str(&strings, name_idx, "string")?.to_owned(),
                proto,
            });
        }

        // Class defs (class data is parsed after, it references ids above).
        let (class_count, class_off) = sec(96, 100)?;
        ensure_range(bytes, "class_defs", class_off, 32 * class_count as u64)?;
        let mut class_defs = Vec::with_capacity(class_count as usize);
        for i in 0..class_count {
            let base = class_off as usize + 32 * i as usize;
            let class_idx = u32_at(bytes, base)?;
            let access_flags = u32_at(bytes, base + 4)?;
            let superclass_idx = u32_at(bytes, base + 8)?;
            let interfaces_off = u32_at(bytes, base + 12)?;
            let source_file_idx = u32_at(bytes, base + 16)?;
            let annotations_off = u32_at(bytes, base + 20)?;
            let class_data_off = u32_at(bytes, base + 24)?;
            let static_values_off = u32_at(bytes, base + 28)?;
            let superclass = if superclass_idx == NO_INDEX {
                None
            } else {
                Some(get_str(&types, superclass_idx, "type")?.to_owned())
            };
            let source_file = if source_file_idx == NO_INDEX {
                None
            } else {
                Some(get_str(&strings, source_file_idx, "string")?.to_owned())
            };
            let class_data = if class_data_off == 0 {
                None
            } else {
                Some(parse_class_data(bytes, class_data_off)?)
            };
            class_defs.push(ClassDef {
                class_idx,
                class: get_str(&types, class_idx, "type")?.to_owned(),
                access_flags,
                superclass_idx,
                superclass,
                interfaces: parse_type_list(bytes, interfaces_off, &types)?,
                source_file,
                annotations_off,
                static_values_off,
                class_data,
            });
        }

        // Map list.
        let map_off = u32_at(bytes, 52)?;
        let mut map = Vec::new();
        if map_off != 0 {
            ensure_range(bytes, "map_list", map_off, 4)?;
            let size = u32_at(bytes, map_off as usize)?;
            ensure_range(bytes, "map_list", map_off, 4 + 12 * size as u64)?;
            for i in 0..size as usize {
                let base = map_off as usize + 4 + 12 * i;
                map.push(MapItem {
                    type_: u16_at(bytes, base)?,
                    size: u32_at(bytes, base + 4)?,
                    offset: u32_at(bytes, base + 8)?,
                });
            }
        }

        Ok(DexFile {
            version,
            strings,
            types,
            protos,
            fields,
            methods,
            class_defs,
            map,
        })
    }

    pub fn string_at(&self, idx: u32) -> Result<&str> {
        get_str(&self.strings, idx, "string")
    }
    pub fn type_at(&self, idx: u32) -> Result<&str> {
        get_str(&self.types, idx, "type")
    }
    pub fn proto_at(&self, idx: u32) -> Result<&Proto> {
        self.protos.get(idx as usize).ok_or(DexError::InvalidIndex {
            what: "proto",
            index: idx,
        })
    }
    pub fn field_at(&self, idx: u32) -> Result<&FieldRef> {
        self.fields.get(idx as usize).ok_or(DexError::InvalidIndex {
            what: "field",
            index: idx,
        })
    }
    pub fn method_at(&self, idx: u32) -> Result<&MethodRef> {
        self.methods
            .get(idx as usize)
            .ok_or(DexError::InvalidIndex {
                what: "method",
                index: idx,
            })
    }
    pub fn find_class(&self, descriptor: &str) -> Option<&ClassDef> {
        self.class_defs.iter().find(|c| c.class == descriptor)
    }

    /// Human-readable dump of the file, for `nyctl dump`.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "DEX version {}", self.version);
        let _ = writeln!(out, "strings: {}", self.strings.len());
        for (i, s) in self.strings.iter().enumerate() {
            let _ = writeln!(out, "  string@{i}: {s:?}");
        }
        let _ = writeln!(out, "types: {}", self.types.len());
        for (i, t) in self.types.iter().enumerate() {
            let _ = writeln!(out, "  type@{i}: {t}");
        }
        let _ = writeln!(out, "protos: {}", self.protos.len());
        for (i, p) in self.protos.iter().enumerate() {
            let _ = writeln!(out, "  proto@{i}: {} shorty={}", p.signature(), p.shorty);
        }
        let _ = writeln!(out, "fields: {}", self.fields.len());
        for (i, f) in self.fields.iter().enumerate() {
            let _ = writeln!(out, "  field@{i}: {}", f.describe());
        }
        let _ = writeln!(out, "methods: {}", self.methods.len());
        for (i, m) in self.methods.iter().enumerate() {
            let _ = writeln!(out, "  method@{i}: {}", m.describe());
        }
        let _ = writeln!(out, "classes: {}", self.class_defs.len());
        for c in &self.class_defs {
            let _ = writeln!(
                out,
                "  class {} extends {:?} access={:#x}",
                c.class, c.superclass, c.access_flags
            );
            if let Some(cd) = &c.class_data {
                for (label, ms) in [
                    ("direct", &cd.direct_methods),
                    ("virtual", &cd.virtual_methods),
                ] {
                    for m in ms {
                        if let Ok(mref) = self.method_at(m.method_idx) {
                            let _ = writeln!(
                                out,
                                "    {label} {} code_off={}",
                                mref.describe(),
                                m.code_off
                            );
                        }
                        if let Some(code) = &m.code {
                            let _ = writeln!(
                                out,
                                "      registers={} ins={} outs={} insns={} tries={}",
                                code.registers_size,
                                code.ins_size,
                                code.outs_size,
                                code.insns.len(),
                                code.tries.len()
                            );
                            for t in &code.tries {
                                let end = t.start_addr + t.insn_count;
                                let _ = writeln!(
                                    out,
                                    "      try {:#06x} - {:#06x} handler_index={}",
                                    t.start_addr, end, t.handler_index
                                );
                                if let Some(h) = code.handlers.get(t.handler_index) {
                                    for (type_idx, addr) in &h.entries {
                                        let what = match type_idx {
                                            Some(idx) => {
                                                self.type_at(*idx).unwrap_or("?").to_owned()
                                            }
                                            None => "<any>".to_owned(),
                                        };
                                        let _ = writeln!(out, "        {what} -> {addr:#06x}");
                                    }
                                }
                            }
                            let mut pc = 0usize;
                            while pc < code.insns.len() {
                                let word = code.insns[pc];
                                let op = (word & 0xff) as u8;
                                let w = opcode::width(op).max(1);
                                let name = opcode::name(op).unwrap_or("unknown");
                                let raw: Vec<String> = code.insns
                                    [pc..(pc + w).min(code.insns.len())]
                                    .iter()
                                    .map(|u| format!("{u:04x}"))
                                    .collect();
                                let _ = writeln!(out, "      {pc:04x}: {name} [{}]", raw.join(" "));
                                pc += w;
                            }
                        }
                    }
                }
            }
        }
        out
    }
}

fn parse_class_data(bytes: &[u8], off: u32) -> Result<ClassData> {
    ensure_range(bytes, "class_data", off, 1)?;
    let mut r = Reader::new(bytes, off as usize);
    let static_fields_size = r.uleb128()?;
    let instance_fields_size = r.uleb128()?;
    let direct_methods_size = r.uleb128()?;
    let virtual_methods_size = r.uleb128()?;

    fn fields(r: &mut Reader<'_>, count: u32) -> Result<Vec<EncodedField>> {
        let mut out = Vec::with_capacity(count as usize);
        let mut idx: u32 = 0;
        for _ in 0..count {
            idx += r.uleb128()?;
            let access_flags = r.uleb128()?;
            out.push(EncodedField {
                field_idx: idx,
                access_flags,
            });
        }
        Ok(out)
    }
    fn methods(bytes: &[u8], r: &mut Reader<'_>, count: u32) -> Result<Vec<EncodedMethod>> {
        let mut out = Vec::with_capacity(count as usize);
        let mut idx: u32 = 0;
        for _ in 0..count {
            idx += r.uleb128()?;
            let access_flags = r.uleb128()?;
            let code_off = r.uleb128()?;
            let code = if code_off == 0 {
                None
            } else {
                Some(parse_code_item(bytes, code_off)?)
            };
            out.push(EncodedMethod {
                method_idx: idx,
                access_flags,
                code_off,
                code,
            });
        }
        Ok(out)
    }

    Ok(ClassData {
        static_fields: fields(&mut r, static_fields_size)?,
        instance_fields: fields(&mut r, instance_fields_size)?,
        direct_methods: methods(bytes, &mut r, direct_methods_size)?,
        virtual_methods: methods(bytes, &mut r, virtual_methods_size)?,
    })
}
