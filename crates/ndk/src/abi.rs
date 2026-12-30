use crate::elf::ElfError;

/// Host ABI selection (ADR-9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Abi {
    Arm64V8a,
    X86_64,
}

impl Abi {
    pub fn android_name(self) -> &'static str {
        match self {
            Abi::Arm64V8a => "arm64-v8a",
            Abi::X86_64 => "x86_64",
        }
    }

    /// Preferred ABI for the current host.
    pub fn host_preferred() -> Self {
        if cfg!(target_arch = "aarch64") {
            Abi::Arm64V8a
        } else {
            Abi::X86_64
        }
    }

    pub fn from_android_name(name: &str) -> Option<Self> {
        match name {
            "arm64-v8a" => Some(Abi::Arm64V8a),
            "x86_64" => Some(Abi::X86_64),
            _ => None,
        }
    }
}

pub fn select_abi(available: &[String]) -> Result<Abi, ElfError> {
    let host = Abi::host_preferred();
    if available.iter().any(|a| a == host.android_name()) {
        return Ok(host);
    }
    // fallback: any supported
    for a in available {
        if let Some(abi) = Abi::from_android_name(a) {
            return Ok(abi);
        }
    }
    Err(ElfError::Message(format!(
        "no supported ABI for this host (host prefers {}, apk has {:?})",
        host.android_name(),
        available
    )))
}
