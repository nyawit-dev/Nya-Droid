//! JDWP wire protocol framing and helpers (clean-room from public JDWP spec).

use std::io::{self, Read, Write};

pub const HANDSHAKE: &[u8; 14] = b"JDWP-Handshake";
pub const HEADER_LEN: usize = 11;
pub const FLAG_REPLY: u8 = 0x80;

pub const ERR_NONE: u16 = 0;
pub const ERR_INVALID_REQUEST: u16 = 10;
pub const ERR_NOT_IMPLEMENTED: u16 = 99;

// Command sets (public JDWP specification).
pub const CS_VIRTUAL_MACHINE: u8 = 1;
pub const CS_REFERENCE_TYPE: u8 = 2;
pub const CS_METHOD: u8 = 6;
pub const CS_THREAD_REFERENCE: u8 = 11;
pub const CS_EVENT_REQUEST: u8 = 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PacketKind {
    Command { command_set: u8, command: u8 },
    Reply { error_code: u16 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub id: u32,
    pub kind: PacketKind,
    pub data: Vec<u8>,
}

impl Packet {
    pub fn reply(id: u32, error_code: u16, data: Vec<u8>) -> Self {
        Self {
            id,
            kind: PacketKind::Reply { error_code },
            data,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let len = (HEADER_LEN + self.data.len()) as u32;
        let mut out = Vec::with_capacity(len as usize);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&self.id.to_be_bytes());
        match self.kind {
            PacketKind::Command {
                command_set,
                command,
            } => {
                out.push(0);
                out.push(command_set);
                out.push(command);
            }
            PacketKind::Reply { error_code } => {
                out.push(FLAG_REPLY);
                out.extend_from_slice(&error_code.to_be_bytes());
            }
        }
        out.extend_from_slice(&self.data);
        out
    }

    pub fn read<R: Read>(r: &mut R) -> io::Result<Self> {
        let mut hdr = [0u8; HEADER_LEN];
        r.read_exact(&mut hdr)?;
        let len = u32::from_be_bytes(hdr[0..4].try_into().unwrap()) as usize;
        if len < HEADER_LEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "JDWP packet length < 11",
            ));
        }
        let id = u32::from_be_bytes(hdr[4..8].try_into().unwrap());
        let flags = hdr[8];
        let kind = if flags & FLAG_REPLY != 0 {
            PacketKind::Reply {
                error_code: u16::from_be_bytes(hdr[9..11].try_into().unwrap()),
            }
        } else {
            PacketKind::Command {
                command_set: hdr[9],
                command: hdr[10],
            }
        };
        let payload_len = len - HEADER_LEN;
        let mut data = vec![0u8; payload_len];
        if payload_len > 0 {
            r.read_exact(&mut data)?;
        }
        Ok(Self { id, kind, data })
    }

    pub fn write<W: Write>(&self, w: &mut W) -> io::Result<()> {
        w.write_all(&self.encode())?;
        w.flush()
    }
}

pub fn write_jdwp_string(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u32).to_be_bytes());
    buf.extend_from_slice(s.as_bytes());
}

pub fn read_jdwp_string(data: &[u8], off: &mut usize) -> Option<String> {
    let end_len = off.checked_add(4)?;
    let len = u32::from_be_bytes(data.get(*off..end_len)?.try_into().ok()?) as usize;
    *off = end_len;
    let end_str = off.checked_add(len)?;
    let s = std::str::from_utf8(data.get(*off..end_str)?).ok()?;
    *off = end_str;
    Some(s.to_string())
}
