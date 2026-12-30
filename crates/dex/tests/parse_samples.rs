//! Parser tests against real javac+d8-generated DEX fixtures
//! (sources in `examples/hello`, rebuild via `examples/build-samples.*`),
//! plus malformed-input robustness (must error, never panic).

use std::path::PathBuf;

fn fixture(rel: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(rel);
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn parses_hello_dex() {
    let bytes = fixture("examples/hello/hello.dex");
    let dex = dex::DexFile::parse(&bytes).expect("hello.dex should parse");
    assert_eq!(dex.version, 35);
    assert!(dex.strings.iter().any(|s| s == "Hello from NyawitDroid!"));
    assert!(dex.types.iter().any(|t| t == "LHello;"));
    assert!(dex.types.iter().any(|t| t == "Ljava/io/PrintStream;"));

    let class = dex.find_class("LHello;").expect("LHello; class def");
    assert_eq!(class.superclass.as_deref(), Some("Ljava/lang/Object;"));
    let data = class.class_data.as_ref().expect("class data");
    let main = data
        .all_methods()
        .find(|m| {
            dex.method_at(m.method_idx).is_ok_and(|mref| {
                mref.name == "main" && mref.signature() == "([Ljava/lang/String;)V"
            })
        })
        .expect("main method");
    let code = main.code.as_ref().expect("main has code");
    assert_eq!(code.registers_size, 2);
    assert_eq!(code.ins_size, 1);
    assert_eq!(code.insns.len(), 8);
    assert_eq!(code.tries.len(), 0);
}

#[test]
fn printer_uses_correct_opcode_names() {
    // `add-int/lit8` (0xd8), `add-int/2addr` (0xb0), `if-gt` (0x36),
    // `if-ne` (0x33) — verified against dexdump during Fase 0.
    let bytes = fixture("examples/calc/calc.dex");
    let dex = dex::DexFile::parse(&bytes).expect("calc.dex should parse");
    let dump = dex.dump();
    assert!(dump.contains("add-int/lit8"), "dump:\n{dump}");
    assert!(dump.contains("add-int/2addr"), "dump:\n{dump}");
    assert!(dump.contains("if-gt"), "dump:\n{dump}");
    assert!(dump.contains("if-ne"), "dump:\n{dump}");
    assert!(dump.contains("sget-object"), "dump:\n{dump}");
    assert!(dump.contains("invoke-virtual"), "dump:\n{dump}");
}

#[test]
fn opcode_table_spot_checks() {
    // Verified against dexdump in Fase 0/1/2 (see PROVENANCE).
    assert_eq!(dex::opcode::name(0x28), Some("goto"));
    assert_eq!(dex::opcode::name(0x32), Some("if-eq"));
    assert_eq!(dex::opcode::name(0x31), Some("cmp-long"));
    assert_eq!(dex::opcode::name(0x25), Some("filled-new-array/range"));
    assert_eq!(dex::opcode::name(0x26), Some("fill-array-data"));
    assert_eq!(dex::opcode::name(0x27), Some("throw"));
    assert_eq!(dex::opcode::name(0x7b), Some("neg-int"));
    assert_eq!(dex::opcode::name(0x7d), Some("neg-long"));
    assert_eq!(dex::opcode::name(0x8f), Some("int-to-short"));
    assert_eq!(dex::opcode::name(0x21), Some("array-length"));
    assert_eq!(dex::opcode::width(0x21), 1); // array-length is 12x
    assert_eq!(dex::opcode::width(0x18), 5); // const-wide is 51l
}

#[test]
fn rejects_bad_magic_and_checksum() {
    let bytes = fixture("examples/hello/hello.dex");

    let mut bad_magic = bytes.clone();
    bad_magic[0] = b'X';
    assert!(dex::DexFile::parse(&bad_magic).is_err());

    let mut bad_checksum = bytes.clone();
    bad_checksum[100] ^= 0xff;
    assert!(matches!(
        dex::DexFile::parse(&bad_checksum),
        Err(dex::DexError::InvalidChecksum { .. })
    ));
}

#[test]
fn malformed_inputs_never_panic() {
    let bytes = fixture("examples/hello/hello.dex");

    // Every truncation length.
    for len in (0..bytes.len()).step_by(7) {
        let _ = dex::DexFile::parse(&bytes[..len]);
    }
    // Deterministic single-byte corruptions across the whole file.
    for i in (0..bytes.len()).step_by(13) {
        let mut mutated = bytes.clone();
        mutated[i] ^= 0xff;
        if let Ok(dex) = dex::DexFile::parse(&mutated) {
            // Even when a mutation slips past the checksum, dumping
            // must not panic.
            let _ = dex.dump();
        }
    }
    // Pure garbage.
    let garbage: Vec<u8> = (0..512u32)
        .map(|i| (i.wrapping_mul(37) % 251) as u8)
        .collect();
    assert!(dex::DexFile::parse(&garbage).is_err());
}
