#![allow(missing_docs)]

pub mod abi;
pub mod elf;
pub mod execute;
pub mod jni;
pub mod loader;
pub mod shim;

pub use abi::{select_abi, Abi};
pub use elf::{ElfError, ElfFile};
pub use execute::{ExecutionError, MappedSegment, NativeExecutor, Prot};
pub use jni::{
    resolve_jni_native, JNIEnv, JNIFunctionTable, JRef, LiveJniContext, LocalRef, NativeBinding,
    NativeRegistry, RefKind, RegisteredNative, JNI_VERSION_1_6,
};
pub use loader::LoadedImage;
pub use shim::{drain_android_logs, resolve_host_shim};

#[cfg(test)]
mod tests {
    use super::elf::ElfFile;
    use super::loader::LoadedImage;
    use super::shim::classify_symbols;

    fn minimal_elf64() -> Vec<u8> {
        let mut b = vec![0u8; 64];
        b[0..4].copy_from_slice(b"\x7fELF");
        b[4] = 2; // 64-bit
        b[5] = 1; // little endian
        b[6] = 1; // version
        b[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        b[18..20].copy_from_slice(&62u16.to_le_bytes()); // x86_64
        b[20..24].copy_from_slice(&1u32.to_le_bytes());
        b[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
        b[54..56].copy_from_slice(&56u16.to_le_bytes());
        b[56..58].copy_from_slice(&0u16.to_le_bytes());
        b[58..60].copy_from_slice(&64u16.to_le_bytes());
        b[60..62].copy_from_slice(&0u16.to_le_bytes());
        b
    }

    #[test]
    fn parse_minimal_elf64_header() {
        let elf = ElfFile::parse(&minimal_elf64()).expect("parse");
        assert_eq!(elf.etype, 3);
        assert_eq!(elf.machine, 62);
        assert!(elf.phdrs.is_empty());
        assert!(elf.shdrs.is_empty());
    }

    #[test]
    fn classify_known_and_missing() {
        let (ok, missing) =
            classify_symbols(["malloc", "strlen", "some_vendor_symbol"].into_iter());
        assert!(ok.contains(&"malloc".to_string()));
        assert!(ok.contains(&"strlen".to_string()));
        assert!(missing.contains(&"some_vendor_symbol".to_string()));
    }

    #[test]
    fn load_and_relocate_empty() {
        let mut img = LoadedImage::load(&minimal_elf64(), 0x1000).expect("load");
        let report = img.apply_relocations(|_| None).expect("reloc");
        assert_eq!(report.applied, 0);
        assert!(report.unresolved.is_empty());
    }

    #[test]
    fn select_host_abi() {
        let abis = vec!["x86_64".to_string(), "arm64-v8a".to_string()];
        let sel = super::abi::select_abi(&abis).unwrap();
        let host = super::abi::Abi::host_preferred();
        assert_eq!(sel, host);
    }

    #[test]
    fn load_named_libs_minimal() {
        let bytes = minimal_elf64();
        let libs = vec![("libdemo.so".to_string(), bytes)];
        let loaded = super::loader::load_named_libs(&libs, 0x7000_0000).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].0, "libdemo.so");
        assert_eq!(loaded[0].2.applied, 0);
    }

    #[test]
    fn shim_table_has_common_symbols() {
        let table = super::shim::builtin_shims();
        assert!(table.contains_key("malloc"));
        assert!(table.contains_key("pthread_create"));
        assert!(table.contains_key("dlopen"));
        assert!(table.contains_key("__android_log_print"));
    }
}
