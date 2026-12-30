//! NyawitDroid JDWP debugger server and breakpoint table (Fase 6).
//!
//! Speaks the standard `JDWP-Handshake` + big-endian command/reply protocol
//! used by Android Studio / `jdb` so developers can attach, enumerate classes
//! and threads, and set/clear line breakpoints.

pub mod protocol;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};

use protocol::{
    read_jdwp_string, write_jdwp_string, Packet, PacketKind, CS_EVENT_REQUEST, CS_METHOD,
    CS_REFERENCE_TYPE, CS_THREAD_REFERENCE, CS_VIRTUAL_MACHINE, ERR_INVALID_REQUEST, ERR_NONE,
    ERR_NOT_IMPLEMENTED, HANDSHAKE,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassInfo {
    pub type_id: u64,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadInfo {
    pub thread_id: u64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Breakpoint {
    pub request_id: u32,
    pub class_id: u64,
    pub method_id: u64,
    pub code_index: u64,
}

#[derive(Debug, Default)]
pub struct DebugState {
    next_request_id: u32,
    pub suspended: bool,
    pub classes: Vec<ClassInfo>,
    pub threads: Vec<ThreadInfo>,
    pub breakpoints: HashMap<u32, Breakpoint>,
}

impl DebugState {
    pub fn new() -> Self {
        Self {
            next_request_id: 1,
            suspended: false,
            classes: Vec::new(),
            threads: vec![ThreadInfo {
                thread_id: 1,
                name: "main".into(),
            }],
            breakpoints: HashMap::new(),
        }
    }

    pub fn add_breakpoint(&mut self, class_id: u64, method_id: u64, code_index: u64) -> u32 {
        let id = self.next_request_id;
        self.next_request_id += 1;
        self.breakpoints.insert(
            id,
            Breakpoint {
                request_id: id,
                class_id,
                method_id,
                code_index,
            },
        );
        id
    }

    pub fn clear_breakpoint(&mut self, request_id: u32) -> bool {
        self.breakpoints.remove(&request_id).is_some()
    }

    pub fn hit_test(&self, class_id: u64, method_id: u64, code_index: u64) -> Option<u32> {
        self.breakpoints
            .values()
            .find(|bp| {
                bp.class_id == class_id && bp.method_id == method_id && bp.code_index == code_index
            })
            .map(|bp| bp.request_id)
    }

    pub fn handle_packet(&mut self, pkt: &Packet) -> Packet {
        let PacketKind::Command {
            command_set,
            command,
        } = pkt.kind
        else {
            return Packet::reply(pkt.id, ERR_INVALID_REQUEST, Vec::new());
        };
        match (command_set, command) {
            // VirtualMachine.Version
            (CS_VIRTUAL_MACHINE, 1) => {
                let mut out = Vec::new();
                write_jdwp_string(&mut out, "NyawitDroid JDWP 1.0");
                out.extend_from_slice(&1u32.to_be_bytes()); // jdwpMajor
                out.extend_from_slice(&8u32.to_be_bytes()); // jdwpMinor
                write_jdwp_string(&mut out, "1.8.0");
                write_jdwp_string(&mut out, "NyawitDroid");
                Packet::reply(pkt.id, ERR_NONE, out)
            }
            // VirtualMachine.ClassesBySignature
            (CS_VIRTUAL_MACHINE, 2) => {
                let mut off = 0usize;
                let sig = read_jdwp_string(&pkt.data, &mut off).unwrap_or_default();
                let matches: Vec<&ClassInfo> =
                    self.classes.iter().filter(|c| c.signature == sig).collect();
                let mut out = Vec::new();
                out.extend_from_slice(&(matches.len() as u32).to_be_bytes());
                for c in matches {
                    out.push(1); // JDWP TypeTag.CLASS
                    out.extend_from_slice(&c.type_id.to_be_bytes());
                    out.extend_from_slice(&7u32.to_be_bytes()); // VERIFIED|PREPARED|INITIALIZED
                }
                Packet::reply(pkt.id, ERR_NONE, out)
            }
            // VirtualMachine.AllClasses
            (CS_VIRTUAL_MACHINE, 3) => {
                let mut out = Vec::new();
                out.extend_from_slice(&(self.classes.len() as u32).to_be_bytes());
                for c in &self.classes {
                    out.push(1);
                    out.extend_from_slice(&c.type_id.to_be_bytes());
                    write_jdwp_string(&mut out, &c.signature);
                    out.extend_from_slice(&7u32.to_be_bytes());
                }
                Packet::reply(pkt.id, ERR_NONE, out)
            }
            // VirtualMachine.AllThreads
            (CS_VIRTUAL_MACHINE, 4) => {
                let mut out = Vec::new();
                out.extend_from_slice(&(self.threads.len() as u32).to_be_bytes());
                for t in &self.threads {
                    out.extend_from_slice(&t.thread_id.to_be_bytes());
                }
                Packet::reply(pkt.id, ERR_NONE, out)
            }
            // VirtualMachine.Dispose
            (CS_VIRTUAL_MACHINE, 6) => Packet::reply(pkt.id, ERR_NONE, Vec::new()),
            // VirtualMachine.IDSizes
            (CS_VIRTUAL_MACHINE, 7) => {
                let mut out = Vec::new();
                for _ in 0..5 {
                    out.extend_from_slice(&8u32.to_be_bytes());
                }
                Packet::reply(pkt.id, ERR_NONE, out)
            }
            // VirtualMachine.Suspend
            (CS_VIRTUAL_MACHINE, 8) => {
                self.suspended = true;
                Packet::reply(pkt.id, ERR_NONE, Vec::new())
            }
            // VirtualMachine.Resume
            (CS_VIRTUAL_MACHINE, 9) => {
                self.suspended = false;
                Packet::reply(pkt.id, ERR_NONE, Vec::new())
            }
            // VirtualMachine.CapabilitiesNew
            (CS_VIRTUAL_MACHINE, 17) => Packet::reply(pkt.id, ERR_NONE, vec![0u8; 32]),
            // ReferenceType.Signature
            (CS_REFERENCE_TYPE, 1) => {
                if pkt.data.len() < 8 {
                    return Packet::reply(pkt.id, ERR_INVALID_REQUEST, Vec::new());
                }
                let type_id = u64::from_be_bytes(pkt.data[0..8].try_into().unwrap());
                let sig = self
                    .classes
                    .iter()
                    .find(|c| c.type_id == type_id)
                    .map(|c| c.signature.as_str())
                    .unwrap_or("");
                let mut out = Vec::new();
                write_jdwp_string(&mut out, sig);
                Packet::reply(pkt.id, ERR_NONE, out)
            }
            // Method.LineTable (minimal empty mapping)
            (CS_METHOD, 1) => {
                let mut out = Vec::new();
                out.extend_from_slice(&0i64.to_be_bytes()); // start
                out.extend_from_slice(&0i64.to_be_bytes()); // end
                out.extend_from_slice(&0u32.to_be_bytes()); // lines
                Packet::reply(pkt.id, ERR_NONE, out)
            }
            // ThreadReference.Name
            (CS_THREAD_REFERENCE, 1) => {
                if pkt.data.len() < 8 {
                    return Packet::reply(pkt.id, ERR_INVALID_REQUEST, Vec::new());
                }
                let tid = u64::from_be_bytes(pkt.data[0..8].try_into().unwrap());
                let name = self
                    .threads
                    .iter()
                    .find(|t| t.thread_id == tid)
                    .map(|t| t.name.as_str())
                    .unwrap_or("unknown");
                let mut out = Vec::new();
                write_jdwp_string(&mut out, name);
                Packet::reply(pkt.id, ERR_NONE, out)
            }
            // EventRequest.Set (captures BREAKPOINT location modifiers)
            (CS_EVENT_REQUEST, 1) => {
                let id = if pkt.data.len() >= 1 + 1 + 4 + 1 + 1 + 8 + 8 + 8 {
                    // eventKind=2(BREAKPOINT), suspendPolicy, modifiers count, modKind=7(LocationOnly)
                    let mut off = 6usize;
                    let mod_kind = pkt.data[off];
                    off += 1;
                    if mod_kind == 7 {
                        let class_id =
                            u64::from_be_bytes(pkt.data[off + 1..off + 9].try_into().unwrap());
                        let method_id =
                            u64::from_be_bytes(pkt.data[off + 9..off + 17].try_into().unwrap());
                        let code_index =
                            u64::from_be_bytes(pkt.data[off + 17..off + 25].try_into().unwrap());
                        self.add_breakpoint(class_id, method_id, code_index)
                    } else {
                        self.add_breakpoint(0, 0, 0)
                    }
                } else {
                    self.add_breakpoint(0, 0, 0)
                };
                Packet::reply(pkt.id, ERR_NONE, id.to_be_bytes().to_vec())
            }
            // EventRequest.Clear
            (CS_EVENT_REQUEST, 2) => {
                if pkt.data.len() >= 5 {
                    let req_id = u32::from_be_bytes(pkt.data[1..5].try_into().unwrap());
                    self.clear_breakpoint(req_id);
                }
                Packet::reply(pkt.id, ERR_NONE, Vec::new())
            }
            _ => Packet::reply(pkt.id, ERR_NOT_IMPLEMENTED, Vec::new()),
        }
    }
}

pub fn handle_connection(mut stream: TcpStream, state: &mut DebugState) -> io::Result<()> {
    let mut hs = [0u8; 14];
    stream.read_exact(&mut hs)?;
    if &hs != HANDSHAKE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid JDWP handshake",
        ));
    }
    stream.write_all(HANDSHAKE)?;
    stream.flush()?;

    loop {
        let pkt = match Packet::read(&mut stream) {
            Ok(p) => p,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        let is_dispose = matches!(
            pkt.kind,
            PacketKind::Command {
                command_set: CS_VIRTUAL_MACHINE,
                command: 6
            }
        );
        let reply = state.handle_packet(&pkt);
        reply.write(&mut stream)?;
        if is_dispose {
            return Ok(());
        }
    }
}

pub fn serve_once(bind: &str, state: &mut DebugState) -> io::Result<()> {
    let listener = TcpListener::bind(bind)?;
    let (stream, _) = listener.accept()?;
    handle_connection(stream, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jdwp_handshake_version_classes_and_breakpoint_roundtrip() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut state = DebugState::new();
            state.classes.push(ClassInfo {
                type_id: 100,
                signature: "Lcom/example/MainActivity;".into(),
            });
            handle_connection(stream, &mut state).unwrap();
            state
        });

        let mut client = TcpStream::connect(addr).unwrap();
        client.write_all(HANDSHAKE).unwrap();
        let mut hs = [0u8; 14];
        client.read_exact(&mut hs).unwrap();
        assert_eq!(&hs, HANDSHAKE);

        // Version
        Packet {
            id: 1,
            kind: PacketKind::Command {
                command_set: CS_VIRTUAL_MACHINE,
                command: 1,
            },
            data: Vec::new(),
        }
        .write(&mut client)
        .unwrap();
        let r1 = Packet::read(&mut client).unwrap();
        assert_eq!(
            r1.kind,
            PacketKind::Reply {
                error_code: ERR_NONE
            }
        );
        let mut off = 0;
        assert!(read_jdwp_string(&r1.data, &mut off)
            .unwrap()
            .contains("NyawitDroid"));

        // EventRequest.Set BREAKPOINT
        let mut bp_data = Vec::new();
        bp_data.push(2); // BREAKPOINT
        bp_data.push(2); // SUSPEND_ALL
        bp_data.extend_from_slice(&1u32.to_be_bytes()); // 1 modifier
        bp_data.push(7); // LocationOnly
        bp_data.push(1); // TypeTag CLASS
        bp_data.extend_from_slice(&100u64.to_be_bytes()); // class_id
        bp_data.extend_from_slice(&7u64.to_be_bytes()); // method_id
        bp_data.extend_from_slice(&12u64.to_be_bytes()); // code_index
        Packet {
            id: 2,
            kind: PacketKind::Command {
                command_set: CS_EVENT_REQUEST,
                command: 1,
            },
            data: bp_data,
        }
        .write(&mut client)
        .unwrap();
        let r2 = Packet::read(&mut client).unwrap();
        let req_id = u32::from_be_bytes(r2.data[0..4].try_into().unwrap());
        assert!(req_id >= 1);

        // Dispose
        Packet {
            id: 3,
            kind: PacketKind::Command {
                command_set: CS_VIRTUAL_MACHINE,
                command: 6,
            },
            data: Vec::new(),
        }
        .write(&mut client)
        .unwrap();
        let _ = Packet::read(&mut client).unwrap();

        let state = server.join().unwrap();
        assert_eq!(state.hit_test(100, 7, 12), Some(req_id));
    }
}
