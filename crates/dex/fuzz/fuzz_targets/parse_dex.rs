//! cargo-fuzz target: the DEX parser must never panic on arbitrary input.
//! Run with a nightly toolchain: `cargo +nightly fuzz run parse_dex`
//! from this directory. (Fase 0 also covers this with deterministic
//! mutation tests in `crates/dex/tests/parse_samples.rs`.)

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(dex) = dex::DexFile::parse(data) {
        let _ = dex.dump();
    }
});
