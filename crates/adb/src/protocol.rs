use std::io::{Read, Write};

pub const A_CNXN: u32 = 0x4e584e43;
pub const A_AUTH: u32 = 0x48545541;
pub const A_OPEN: u32 = 0x4e45504f;
pub const A_OKAY: u32 = 0x59414b4f;
pub const A_CLSE: u32 = 0x45534c43;
pub const A_WRTE: u32 = 0x45545257;

pub const VERSION: u32 = 0x0100_0001;
pub const MAXDATA: u32 = 256 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct Header {
    pub cmd: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub data_len: u32,
    pub data_crc: u32,
    pub magic: u32,
}

impl Header {
    pub fn new(cmd: u32, arg0: u32, arg1: u32, payload: &[u8]) -> Self {
        let magic = cmd ^ 0xffff_ffff;
        Self {
            cmd,
            arg0,
            arg1,
            data_len: payload.len() as u32,
            data_crc: crc32(payload),
            magic,
        }
    }

    pub fn encode(&self) -> [u8; 24] {
        let mut out = [0u8; 24];
        out[0..4].copy_from_slice(&self.cmd.to_le_bytes());
        out[4..8].copy_from_slice(&self.arg0.to_le_bytes());
        out[8..12].copy_from_slice(&self.arg1.to_le_bytes());
        out[12..16].copy_from_slice(&self.data_len.to_le_bytes());
        out[16..20].copy_from_slice(&self.data_crc.to_le_bytes());
        out[20..24].copy_from_slice(&self.magic.to_le_bytes());
        out
    }

    pub fn decode(buf: &[u8; 24]) -> Self {
        Self {
            cmd: u32::from_le_bytes(buf[0..4].try_into().unwrap()),
            arg0: u32::from_le_bytes(buf[4..8].try_into().unwrap()),
            arg1: u32::from_le_bytes(buf[8..12].try_into().unwrap()),
            data_len: u32::from_le_bytes(buf[12..16].try_into().unwrap()),
            data_crc: u32::from_le_bytes(buf[16..20].try_into().unwrap()),
            magic: u32::from_le_bytes(buf[20..24].try_into().unwrap()),
        }
    }

    pub fn valid_magic(&self) -> bool {
        self.magic == (self.cmd ^ 0xffff_ffff)
    }
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc ^ 0xffff_ffff
}

pub fn cmd_name(cmd: u32) -> String {
    let bytes = cmd.to_le_bytes();
    if bytes.iter().all(|b| b.is_ascii_alphanumeric()) {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        format!("0x{cmd:08x}")
    }
}

pub fn read_packet<R: Read>(r: &mut R) -> std::io::Result<(Header, Vec<u8>)> {
    let mut hdr_buf = [0u8; 24];
    r.read_exact(&mut hdr_buf)?;
    let hdr = Header::decode(&hdr_buf);
    let mut payload = vec![0u8; hdr.data_len as usize];
    if hdr.data_len > 0 {
        r.read_exact(&mut payload)?;
    }
    Ok((hdr, payload))
}

pub fn write_packet<W: Write>(
    w: &mut W,
    cmd: u32,
    arg0: u32,
    arg1: u32,
    payload: &[u8],
) -> std::io::Result<()> {
    let hdr = Header::new(cmd, arg0, arg1, payload);
    w.write_all(&hdr.encode())?;
    if !payload.is_empty() {
        w.write_all(payload)?;
    }
    w.flush()
}
