//! Android `ResStringPool` chunk parser (shared by AXML and arsc).
//! Handles both UTF-16LE and UTF-8 encodings. Written from the published
//! format description; see `docs/PROVENANCE.md`.

use crate::reader::{ChunkHeader, ParseResult, Reader};

const UTF8_FLAG: u32 = 0x100;
pub(crate) const NO_INDEX: u32 = u32::MAX;

#[derive(Debug, Clone, Default)]
pub struct StringPool {
    pub strings: Vec<String>,
}

impl StringPool {
    pub fn get(&self, idx: u32) -> Option<&str> {
        if idx == NO_INDEX {
            return None;
        }
        self.strings.get(idx as usize).map(String::as_str)
    }
}

fn decode_utf16_units(units: &[u16]) -> String {
    let mut s = String::new();
    let mut i = 0usize;
    while i < units.len() {
        let u = units[i] as u32;
        if (0xd800..0xdc00).contains(&u)
            && i + 1 < units.len()
            && (0xdc00..0xe000).contains(&(units[i + 1] as u32))
        {
            let cp = 0x1_0000 + (((u - 0xd800) << 10) | (units[i + 1] as u32 - 0xdc00));
            s.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
            i += 2;
        } else {
            s.push(char::from_u32(u).unwrap_or('\u{fffd}'));
            i += 1;
        }
    }
    s
}

fn read_len8(r: &mut Reader<'_>) -> ParseResult<u32> {
    let first = r.u8()? as u32;
    if first & 0x80 != 0 {
        let second = r.u8()? as u32;
        Ok(((first & 0x7f) << 8) | second)
    } else {
        Ok(first)
    }
}

/// Parse a string-pool chunk at `off`. Returns the pool and chunk size.
pub(crate) fn parse(bytes: &[u8], off: usize) -> ParseResult<(StringPool, ChunkHeader)> {
    let mut r = Reader::new(bytes, off);
    let header = r.chunk_header(off)?;
    if header.type_ != 0x0001 {
        return Err(format!(
            "expected string pool chunk at {off}, found type {:#x}",
            header.type_
        ));
    }
    if header.header_size < 28 {
        return Err(format!(
            "string pool at {off} has header_size {}",
            header.header_size
        ));
    }
    r.set_pos(off + 8)?;
    let string_count = r.u32()?;
    let _style_count = r.u32()?;
    let flags = r.u32()?;
    let strings_start = r.u32()?;
    let _styles_start = r.u32()?;

    let offsets_off = off + header.header_size as usize;
    let mut strings = Vec::with_capacity(string_count as usize);
    let chunk_end = off + header.size as usize;
    for i in 0..string_count as usize {
        let rel = r.u32_at(offsets_off + 4 * i)?;
        let mut sr = Reader::new(bytes, off + strings_start as usize + rel as usize);
        if sr.pos() >= chunk_end {
            return Err(format!("string {i} offset outside pool chunk at {off}"));
        }
        let s = if flags & UTF8_FLAG != 0 {
            let _utf16_len = read_len8(&mut sr)?;
            let byte_len = read_len8(&mut sr)? as usize;
            let raw = sr.bytes(byte_len)?;
            String::from_utf8(raw.to_vec())
                .map_err(|e| format!("invalid UTF-8 in string pool at {off}: {e}"))?
        } else {
            let first = sr.u16()?;
            let len = if first & 0x8000 != 0 {
                (((first & 0x7fff) as u32) << 16) | sr.u16()? as u32
            } else {
                first as u32
            } as usize;
            let mut units = Vec::with_capacity(len);
            for _ in 0..len {
                units.push(sr.u16()?);
            }
            decode_utf16_units(&units)
        };
        strings.push(s);
    }
    Ok((StringPool { strings }, header))
}
