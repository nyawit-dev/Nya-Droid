//! `resources.arsc` parser (minimal, Fase 1 scope: global string pool,
//! packages, type chunks, lookup by resource id).
//!
//! Layout facts verified byte-for-byte against a self-generated sample
//! (see `docs/PROVENANCE.md`):
//! - table header is 12 bytes; packages follow the global string pool;
//! - package header is 288 bytes in current files (`typeStrings` offset
//!   at +268, `keyStrings` at +276, both relative to the package start);
//! - in a type chunk, the entry-offset array begins at chunk
//!   `header_size`, and entry *i* lives at `chunk + entries_start +
//!   offsets[i]` (`0xffffffff` = absent);
//! - simple string/file values index the *global* string pool.
//!
//! Configuration selection is intentionally minimal: the default
//! (all-zero) config chunk wins, otherwise the first chunk of the type.

use crate::axml::{decode_value, TypedValue};
use crate::reader::{ParseResult, Reader};
use std::collections::HashMap;

const CHUNK_STRING_POOL: u16 = 0x0001;
const CHUNK_PACKAGE: u16 = 0x0200;
const CHUNK_TYPE: u16 = 0x0201;
const CHUNK_TYPE_SPEC: u16 = 0x0202;
const NO_ENTRY: u32 = u32::MAX;

#[derive(Debug)]
pub struct ResolvedResource {
    pub type_name: String,
    pub key: String,
    pub value: TypedValue,
}

#[derive(Debug, Clone)]
struct Entry {
    key_idx: u32,
    value: TypedValue,
}

#[derive(Debug, Clone)]
struct TypeChunk {
    id: u8,
    is_default_config: bool,
    entries: HashMap<u32, Entry>,
}

#[derive(Debug, Clone)]
struct Package {
    id: u32,
    type_strings: Vec<String>,
    key_strings: Vec<String>,
    types: Vec<TypeChunk>,
}

#[derive(Debug, Clone)]
pub struct Resources {
    packages: Vec<Package>,
}

impl Resources {
    pub fn package_count(&self) -> usize {
        self.packages.len()
    }

    /// Look up a full resource id (`0xPPTTEEEE`) in this table.
    pub fn lookup(&self, res_id: u32) -> Option<ResolvedResource> {
        let pkg_id = res_id >> 24;
        let type_id = ((res_id >> 16) & 0xff) as u8;
        let entry_idx = res_id & 0xffff;
        let pkg = self.packages.iter().find(|p| p.id == pkg_id)?;
        let chunk = pkg
            .types
            .iter()
            .filter(|t| t.id == type_id)
            .find(|t| t.is_default_config)
            .or_else(|| pkg.types.iter().find(|t| t.id == type_id))?;
        let entry = chunk.entries.get(&entry_idx)?;
        Some(ResolvedResource {
            type_name: pkg
                .type_strings
                .get((type_id as usize).saturating_sub(1))
                .cloned()
                .unwrap_or_else(|| format!("type{type_id}")),
            key: pkg
                .key_strings
                .get(entry.key_idx as usize)
                .cloned()
                .unwrap_or_default(),
            value: entry.value.clone(),
        })
    }

    /// Reverse lookup by type name + entry key (e.g. ("string", "app_name")).
    /// Default-config chunks are preferred on the first pass.
    pub fn lookup_id_by_name(&self, type_name: &str, key: &str) -> Option<u32> {
        for pass in 0..2 {
            let want_default = pass == 0;
            for pkg in &self.packages {
                for tc in &pkg.types {
                    if want_default && !tc.is_default_config {
                        continue;
                    }
                    let Some(tn) = pkg.type_strings.get((tc.id as usize).saturating_sub(1)) else {
                        continue;
                    };
                    if tn != type_name {
                        continue;
                    }
                    for (idx, entry) in &tc.entries {
                        if pkg
                            .key_strings
                            .get(entry.key_idx as usize)
                            .map(String::as_str)
                            == Some(key)
                        {
                            return Some((pkg.id << 24) | ((tc.id as u32) << 16) | idx);
                        }
                    }
                }
            }
        }
        None
    }

    /// Convenience: string value of a resource expected to hold text
    /// (a `string` entry, or a `drawable`/`mipmap` file path).
    pub fn lookup_string(&self, res_id: u32) -> Option<String> {
        match self.lookup(res_id)?.value {
            TypedValue::Str(s) => Some(s),
            _ => None,
        }
    }
}

pub fn parse(bytes: &[u8]) -> ParseResult<Resources> {
    let r = Reader::new(bytes, 0);
    let header = r.chunk_header(0)?;
    if header.type_ != 0x0002 {
        return Err(format!(
            "not a resources.arsc (chunk type {:#x})",
            header.type_
        ));
    }
    if header.header_size < 12 {
        return Err(format!(
            "resources.arsc header_size {} too small",
            header.header_size
        ));
    }
    let mut pos = header.header_size as usize;
    let end = header.size as usize;
    let mut global_pool: Vec<String> = Vec::new();
    let mut packages = Vec::new();
    while pos < end {
        let chunk = r.chunk_header(pos)?;
        if chunk.size == 0 {
            return Err(format!("zero-size chunk at {pos}"));
        }
        match chunk.type_ {
            CHUNK_STRING_POOL if global_pool.is_empty() => {
                let (pool, _) = crate::string_pool::parse(bytes, pos)?;
                global_pool = pool.strings;
            }
            CHUNK_PACKAGE => {
                packages.push(parse_package(bytes, pos, &global_pool)?);
            }
            _ => {}
        }
        pos += chunk.size as usize;
    }
    Ok(Resources { packages })
}

fn parse_package(bytes: &[u8], off: usize, global_pool: &[String]) -> ParseResult<Package> {
    let r = Reader::new(bytes, off);
    let header = r.chunk_header(off)?;
    let id = r.u32_at(off + 8)?;
    // ResTable_package fixed fields after id + 128 UTF-16 chars name.
    let type_strings_off = if header.header_size >= 272 {
        r.u32_at(off + 268)?
    } else {
        0
    };
    let key_strings_off = if header.header_size >= 280 {
        r.u32_at(off + 276)?
    } else {
        0
    };

    let mut pools: Vec<(usize, Vec<String>)> = Vec::new(); // (chunk offset, strings)
    let mut types = Vec::new();
    let mut pos = off + header.header_size as usize;
    let pkg_end = off + header.size as usize;
    while pos < pkg_end {
        let chunk = r.chunk_header(pos)?;
        if chunk.size == 0 {
            return Err(format!("zero-size chunk in package at {pos}"));
        }
        match chunk.type_ {
            CHUNK_STRING_POOL => {
                let (pool, _) = crate::string_pool::parse(bytes, pos)?;
                pools.push((pos, pool.strings));
            }
            CHUNK_TYPE => {
                types.push(parse_type_chunk(bytes, pos, &chunk, global_pool)?);
            }
            CHUNK_TYPE_SPEC => {}
            _ => {}
        }
        pos += chunk.size as usize;
    }

    let pick_pool = |want_off: u32, fallback_idx: usize| -> Vec<String> {
        if want_off != 0 {
            if let Some((_, strings)) = pools.iter().find(|(o, _)| *o == off + want_off as usize) {
                return strings.clone();
            }
        }
        pools
            .get(fallback_idx)
            .map(|(_, s)| s.clone())
            .unwrap_or_default()
    };
    Ok(Package {
        id,
        type_strings: pick_pool(type_strings_off, 0),
        key_strings: pick_pool(key_strings_off, 1),
        types,
    })
}

fn parse_type_chunk(
    bytes: &[u8],
    off: usize,
    header: &crate::reader::ChunkHeader,
    global_pool: &[String],
) -> ParseResult<TypeChunk> {
    let r = Reader::new(bytes, off);
    let id = r.slice_at(off + 8, 1)?[0];
    let flags = r.slice_at(off + 9, 1)?[0];
    let entry_count = r.u32_at(off + 12)?;
    let entries_start = r.u32_at(off + 16)? as usize;
    let config_size = r.u32_at(off + 20).unwrap_or(0);
    let is_default_config = if config_size >= 4 {
        let cfg = r
            .slice_at(off + 24, (config_size - 4) as usize)
            .unwrap_or(&[]);
        cfg.iter().all(|b| *b == 0)
    } else {
        true
    };

    let offsets_off = off + header.header_size as usize;
    let mut entries = HashMap::new();
    if flags & 0x02 != 0 {
        // FLAG_SPARSE (verified byte-for-byte against aapt2 output on
        // an SDK overlay APK): the offset array holds u16 offsets in
        // 4-byte units from entries_start (0xffff = absent), and each
        // entry is a compact 8 bytes: key u16, value size u8,
        // dataType u8, data u32.
        for i in 0..entry_count {
            let rel_units = r.u16_at(offsets_off + 2 * i as usize)?;
            if rel_units == 0xffff {
                continue;
            }
            let eoff = off + entries_start + 4 * rel_units as usize;
            let key_idx = r.u16_at(eoff)? as u32;
            let data_type = r.slice_at(eoff + 3, 1)?[0];
            let data = r.u32_at(eoff + 4)?;
            entries.insert(
                i,
                Entry {
                    key_idx,
                    value: decode_value(data_type, data, global_pool),
                },
            );
        }
        return Ok(TypeChunk {
            id,
            is_default_config,
            entries,
        });
    }
    for i in 0..entry_count {
        let rel = r.u32_at(offsets_off + 4 * i as usize)?;
        if rel == NO_ENTRY {
            continue;
        }
        let eoff = off + entries_start + rel as usize;
        let eflags = r.u16_at(eoff + 2)?;
        let key_idx = r.u32_at(eoff + 4)?;
        let value = if eflags & 0x0001 != 0 {
            // Complex (bag) entry: keep the declared count, values unused in Fase 1.
            let count = r.u32_at(eoff + 12).unwrap_or(0);
            TypedValue::Other {
                data_type: 0xff,
                data: count,
            }
        } else {
            let data_type = r.slice_at(eoff + 11, 1)?[0];
            let data = r.u32_at(eoff + 12)?;
            decode_value(data_type, data, global_pool)
        };
        entries.insert(i, Entry { key_idx, value });
    }
    Ok(TypeChunk {
        id,
        is_default_config,
        entries,
    })
}
