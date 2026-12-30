//! Binary Android XML (AXML) parser — written from the published format
//! description and verified against `aapt dump xmltree` on self-generated
//! samples (see `docs/PROVENANCE.md`). Builds a small element tree with
//! namespace-, name- and resource-id-aware attributes.

use crate::reader::{ParseResult, Reader};
use crate::string_pool::{StringPool, NO_INDEX};

pub const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";

const CHUNK_XML: u16 = 0x0003;
const CHUNK_STRING_POOL: u16 = 0x0001;
// Verified against `aapt dump xmltree` chunk walks (see PROVENANCE):
// resource map is 0x0180, then namespace/element/cdata are 0x0100..0x0104.
const CHUNK_RESOURCE_MAP: u16 = 0x0180;
const CHUNK_NAMESPACE_START: u16 = 0x0100;
const CHUNK_NAMESPACE_END: u16 = 0x0101;
const CHUNK_START_ELEMENT: u16 = 0x0102;
const CHUNK_END_ELEMENT: u16 = 0x0103;
const CHUNK_CDATA: u16 = 0x0104;

#[derive(Debug)]
pub struct AxmlError(pub String);

impl std::fmt::Display for AxmlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AXML: {}", self.0)
    }
}
impl std::error::Error for AxmlError {}

#[derive(Debug, Clone, PartialEq)]
pub enum TypedValue {
    Null,
    /// `@0x7f010000` style resource reference (dataType 0x01).
    Reference(u32),
    Str(String),
    Int(i32),
    Bool(bool),
    Float(f32),
    Dimension(u32),
    Fraction(u32),
    /// Any other dataType, kept verbatim for lossless display.
    Other {
        data_type: u8,
        data: u32,
    },
}

impl TypedValue {
    /// Lossy display used by inspect output for unresolved values.
    pub fn describe(&self) -> String {
        match self {
            TypedValue::Null => "null".to_owned(),
            TypedValue::Reference(id) => format!("@0x{id:08x}"),
            TypedValue::Str(s) => s.clone(),
            TypedValue::Int(i) => i.to_string(),
            TypedValue::Bool(b) => b.to_string(),
            TypedValue::Float(fl) => fl.to_string(),
            TypedValue::Dimension(d) => format!("0x{d:08x}"),
            TypedValue::Fraction(fr) => format!("0x{fr:08x}"),
            TypedValue::Other { data_type, data } => {
                format!("(type 0x{data_type:02x})0x{data:08x}")
            }
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            TypedValue::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i32> {
        match self {
            TypedValue::Int(i) => Some(*i),
            TypedValue::Str(s) => s.parse().ok(),
            TypedValue::Bool(b) => Some(i32::from(*b)),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            TypedValue::Bool(b) => Some(*b),
            TypedValue::Int(i) => Some(*i != 0),
            TypedValue::Str(s) => match s.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }
}

/// Decode a Res_value. `pool_strings` resolves dataType 0x03 (string).
/// Tolerant variant used by both parsers: out-of-range string indexes
/// become `Other` instead of failing the whole document.
pub(crate) fn decode_value(data_type: u8, data: u32, pool_strings: &[String]) -> TypedValue {
    match data_type {
        0x00 => TypedValue::Null,
        0x01 | 0x02 => TypedValue::Reference(data),
        0x03 => match pool_strings.get(data as usize) {
            Some(s) => TypedValue::Str(s.clone()),
            None => TypedValue::Other { data_type, data },
        },
        0x04 => TypedValue::Float(f32::from_bits(data)),
        // Res_value types: 0x05 dimension, 0x06 fraction (verified via
        // aapt2 dump resources on a sparse overlay APK, Fase 1).
        // 0x1c..0x1f are color types and fall through to Other.
        0x05 => TypedValue::Dimension(data),
        0x06 => TypedValue::Fraction(data),
        0x10 | 0x11 => TypedValue::Int(data as i32),
        0x12 => TypedValue::Bool(data != 0),
        other => TypedValue::Other {
            data_type: other,
            data,
        },
    }
}

#[derive(Debug, Clone)]
pub struct Attribute {
    pub ns_uri: Option<String>,
    pub name: String,
    /// Resource id from the chunk resource map (e.g. android:name -> 0x01010003), if mapped.
    pub resource_id: Option<u32>,
    pub raw_value: Option<String>,
    pub value: TypedValue,
}

impl Attribute {
    /// True if this is the given attribute in the android namespace,
    /// identified by local name with the android ns (or no ns), or by
    /// a well-known resource id from `ids`.
    pub fn is_android(&self, local: &str, ids: &[u32]) -> bool {
        let ns_ok = self.ns_uri.as_deref().is_none_or(|uri| uri == ANDROID_NS);
        (self.name == local && ns_ok)
            || self
                .resource_id
                .is_some_and(|id| ids.contains(&id) && self.name == local)
    }
}

#[derive(Debug, Clone)]
pub struct Element {
    pub name: String,
    pub ns_uri: Option<String>,
    pub attributes: Vec<Attribute>,
    pub children: Vec<Element>,
}

impl Element {
    /// First attribute with this local name in the android namespace
    /// (or unqualified), optionally also matching resource ids.
    pub fn android_attr(&self, local: &str, ids: &[u32]) -> Option<&Attribute> {
        self.attributes.iter().find(|a| a.is_android(local, ids))
    }
    pub fn attr_str(&self, local: &str, ids: &[u32]) -> Option<String> {
        let a = self.android_attr(local, ids)?;
        match &a.value {
            TypedValue::Str(s) => Some(s.clone()),
            _ => a.raw_value.clone(),
        }
    }
    pub fn attr_int(&self, local: &str, ids: &[u32]) -> Option<i32> {
        self.android_attr(local, ids).and_then(|a| a.value.as_int())
    }
    pub fn attr_bool(&self, local: &str, ids: &[u32]) -> Option<bool> {
        self.android_attr(local, ids)
            .and_then(|a| a.value.as_bool())
    }
    pub fn attr_value(&self, local: &str, ids: &[u32]) -> Option<TypedValue> {
        self.android_attr(local, ids).map(|a| a.value.clone())
    }
    /// Attribute with no namespace (e.g. manifest `package=`).
    pub fn plain_attr(&self, local: &str) -> Option<&Attribute> {
        self.attributes
            .iter()
            .find(|a| a.name == local && a.ns_uri.is_none())
    }
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }
    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
}

pub fn parse(bytes: &[u8]) -> Result<Element, AxmlError> {
    parse_inner(bytes).map_err(AxmlError)
}

fn parse_inner(bytes: &[u8]) -> ParseResult<Element> {
    let r = Reader::new(bytes, 0);
    let header = r.chunk_header(0)?;
    if header.type_ != CHUNK_XML {
        return Err(format!("not an AXML file (chunk type {:#x})", header.type_));
    }
    let mut pool: Option<StringPool> = None;
    let mut resource_map: Vec<u32> = Vec::new();
    let mut namespaces: Vec<(u32, u32)> = Vec::new(); // (prefix idx, uri idx)
    let mut stack: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;

    let mut pos = header.header_size as usize;
    while pos < bytes.len() {
        let chunk = r.chunk_header(pos)?;
        let chunk_end = pos + chunk.size as usize;
        match chunk.type_ {
            CHUNK_STRING_POOL => {
                let (p, _) = crate::string_pool::parse(bytes, pos)?;
                pool = Some(p);
            }
            CHUNK_RESOURCE_MAP => {
                let count = ((chunk.size - chunk.header_size) / 4) as usize;
                resource_map = Vec::with_capacity(count);
                for i in 0..count {
                    resource_map.push(r.u32_at(pos + chunk.header_size as usize + 4 * i)?);
                }
            }
            CHUNK_NAMESPACE_START => {
                let prefix = r.u32_at(pos + 16)?;
                let uri = r.u32_at(pos + 20)?;
                namespaces.push((prefix, uri));
            }
            CHUNK_NAMESPACE_END => {
                let prefix = r.u32_at(pos + 16)?;
                let uri = r.u32_at(pos + 20)?;
                if let Some(idx) = namespaces
                    .iter()
                    .rposition(|(p, u)| *p == prefix && *u == uri)
                {
                    namespaces.remove(idx);
                }
            }
            CHUNK_START_ELEMENT => {
                let pool = pool.as_ref().ok_or("start element before string pool")?;
                let ns_idx = r.u32_at(pos + 16)?;
                let name_idx = r.u32_at(pos + 20)?;
                let attr_start = r.u16_at(pos + 24)? as usize;
                let attr_size = r.u16_at(pos + 26)? as usize;
                let attr_count = r.u16_at(pos + 28)? as usize;
                let name = pool
                    .get(name_idx)
                    .ok_or_else(|| format!("element name index {name_idx} out of range"))?
                    .to_owned();
                let ns_uri = pool.get(ns_idx).map(str::to_owned);
                let attrs_base = pos + 16 + attr_start;
                let mut attributes = Vec::with_capacity(attr_count);
                for i in 0..attr_count {
                    let base = attrs_base + i * attr_size;
                    let a_ns = r.u32_at(base)?;
                    let a_name_idx = r.u32_at(base + 4)?;
                    let a_raw = r.u32_at(base + 8)?;
                    let data_type = r.slice_at(base + 15, 1)?[0];
                    let data = r.u32_at(base + 16)?;
                    let a_name = pool
                        .get(a_name_idx)
                        .ok_or_else(|| format!("attribute name index {a_name_idx} out of range"))?
                        .to_owned();
                    let mut value = decode_value_strict(data_type, data, &pool.strings)?;
                    // Prefer the raw literal for plain strings (matches aapt).
                    let raw_value = pool.get(a_raw).map(str::to_owned);
                    if data_type == 0x03 {
                        if let Some(raw) = &raw_value {
                            value = TypedValue::Str(raw.clone());
                        }
                    }
                    attributes.push(Attribute {
                        ns_uri: pool.get(a_ns).map(str::to_owned),
                        name: a_name,
                        resource_id: resource_map
                            .get(a_name_idx as usize)
                            .copied()
                            .filter(|id| *id != 0),
                        raw_value,
                        value,
                    });
                }
                stack.push(Element {
                    name,
                    ns_uri,
                    attributes,
                    children: Vec::new(),
                });
            }
            CHUNK_END_ELEMENT => {
                let el = stack.pop().ok_or("end element without matching start")?;
                let name_idx = r.u32_at(pos + 20)?;
                let pool = pool.as_ref().ok_or("end element before string pool")?;
                let expected = pool.get(name_idx).ok_or("end element name out of range")?;
                if el.name != expected {
                    return Err(format!(
                        "mismatched end element: started {}, ended {expected}",
                        el.name
                    ));
                }
                match stack.last_mut() {
                    Some(parent) => parent.children.push(el),
                    None => {
                        if root.is_some() {
                            return Err("multiple root elements".to_owned());
                        }
                        root = Some(el);
                    }
                }
            }
            CHUNK_CDATA => {
                // Character data is irrelevant for manifests; skip.
            }
            _ => {}
        }
        if chunk.size == 0 {
            return Err(format!("zero-size chunk at {pos}"));
        }
        pos = chunk_end;
    }
    if !stack.is_empty() {
        return Err("unclosed elements at end of AXML".to_owned());
    }
    root.ok_or_else(|| "AXML has no root element".to_owned())
}

fn decode_value_strict(
    data_type: u8,
    data: u32,
    pool_strings: &[String],
) -> ParseResult<TypedValue> {
    if data_type == 0x03 && data == NO_INDEX {
        return Ok(TypedValue::Null);
    }
    if data_type == 0x03 && pool_strings.get(data as usize).is_none() {
        return Err(format!("string value index {data} out of range"));
    }
    Ok(decode_value(data_type, data, pool_strings))
}
