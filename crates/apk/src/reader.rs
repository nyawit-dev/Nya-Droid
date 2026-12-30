//! Bounds-checked little-endian reader shared by the AXML and arsc parsers.
//! All failures are plain messages; no input can panic the parsers.

pub(crate) type ParseResult<T> = Result<T, String>;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ChunkHeader {
    pub type_: u16,
    pub header_size: u32,
    pub size: u32,
}

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8], pos: usize) -> Self {
        Self { bytes, pos }
    }
    pub fn pos(&self) -> usize {
        self.pos
    }
    pub fn set_pos(&mut self, pos: usize) -> ParseResult<()> {
        if pos > self.bytes.len() {
            return Err(format!(
                "offset {pos} beyond input of {} bytes",
                self.bytes.len()
            ));
        }
        self.pos = pos;
        Ok(())
    }
    pub fn u8(&mut self) -> ParseResult<u8> {
        let b = *self
            .bytes
            .get(self.pos)
            .ok_or_else(|| format!("truncated at offset {}", self.pos))?;
        self.pos += 1;
        Ok(b)
    }
    pub fn u16(&mut self) -> ParseResult<u16> {
        let s = self
            .bytes
            .get(self.pos..self.pos + 2)
            .ok_or_else(|| format!("truncated at offset {}", self.pos))?;
        self.pos += 2;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    pub fn u32(&mut self) -> ParseResult<u32> {
        let s = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| format!("truncated at offset {}", self.pos))?;
        self.pos += 4;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    pub fn bytes(&mut self, n: usize) -> ParseResult<&'a [u8]> {
        let s = self
            .bytes
            .get(self.pos..self.pos + n)
            .ok_or_else(|| format!("truncated at offset {} (need {n})", self.pos))?;
        self.pos += n;
        Ok(s)
    }
    pub fn slice_at(&self, off: usize, n: usize) -> ParseResult<&'a [u8]> {
        self.bytes.get(off..off + n).ok_or_else(|| {
            format!(
                "range {off}..{} out of bounds (len {})",
                off + n,
                self.bytes.len()
            )
        })
    }
    pub fn u16_at(&self, off: usize) -> ParseResult<u16> {
        let s = self.slice_at(off, 2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    pub fn u32_at(&self, off: usize) -> ParseResult<u32> {
        let s = self.slice_at(off, 4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    pub fn chunk_header(&self, off: usize) -> ParseResult<ChunkHeader> {
        let type_ = self.u16_at(off)?;
        let header_size = self.u16_at(off + 2)? as u32;
        let size = self.u32_at(off + 4)?;
        if size < header_size {
            return Err(format!(
                "chunk at {off} has size {size} < header {header_size}"
            ));
        }
        if off + size as usize > self.bytes.len() {
            return Err(format!(
                "chunk at {off} (size {size}) exceeds input {}",
                self.bytes.len()
            ));
        }
        Ok(ChunkHeader {
            type_,
            header_size,
            size,
        })
    }
}
