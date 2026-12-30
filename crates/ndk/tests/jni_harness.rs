//! JNI harness `.so` integration test (Fase 5, Linux x86_64 only).
//!
//! Builds/uses a pre-built `libjni_harness.so`, loads it into the
//! `NativeExecutor`, maps its segments, and calls `JNI_OnLoad` through a
//! minimal JavaVM stub.  Verifies the end-to-end native execution path.
//!
//! The `.so` must be built before running:
//!   ./examples/fase5/jni-harness/build.sh target/debug
//!   cargo test -p ndk --test jni_harness

#![cfg(target_os = "linux")]

use ndk::execute::NativeExecutor;
use ndk::loader::load_named_libs;

const JNI_VERSION_1_6: i32 = 0x00010006;

fn harness_so_path() -> std::path::PathBuf {
    // CI builds to target/debug/libjni_harness.so
    let candidates = [
        std::path::PathBuf::from("target/debug/libjni_harness.so"),
        std::path::PathBuf::from("../target/debug/libjni_harness.so"),
        std::path::PathBuf::from("../../target/debug/libjni_harness.so"),
        std::env::var_os("NYAWIT_JNI_HARNESS_SO")
            .map(std::path::PathBuf::from)
            .unwrap_or_default(),
    ];
    for c in &candidates {
        if c.is_file() {
            return c.clone();
        }
    }
    // On Linux, build the harness on the fly so the test is self-contained
    // (no manual build step required).  Prefers cc, falls back to clang.
    if cfg!(target_os = "linux") {
        let out = std::path::PathBuf::from("target/debug/libjni_harness.so");
        let dir = std::path::PathBuf::from("../../examples/fase5/jni-harness");
        let src = dir.join("jni_harness.c");
        if src.is_file() {
            for cc in ["cc", "clang"] {
                let built = std::process::Command::new(cc)
                    .args(["-std=c99", "-shared", "-fPIC", "-O2", "-Wall", "-I"])
                    .arg(&dir)
                    .args(["-o"])
                    .arg(&out)
                    .arg(&src)
                    .status();
                if let Ok(s) = built {
                    if s.success() && out.is_file() {
                        return out;
                    }
                }
            }
        }
    }
    panic!(
        "libjni_harness.so not found and could not be built; build it first:\n  ./examples/fase5/jni-harness/build.sh target/debug"
    );
}

#[test]
fn jni_on_load_from_so() {
    let path = harness_so_path();
    let bytes = std::fs::read(&path).expect("read harness .so");
    let lib_name = path.file_name().unwrap().to_string_lossy().to_string();

    let loaded = load_named_libs(&[(lib_name.clone(), bytes)], 0x7000_0000)
        .unwrap_or_else(|e| panic!("load_named_libs failed: {e}"));

    let (name, image, report) = loaded.into_iter().next().unwrap();
    assert_eq!(name, lib_name);
    // No unresolved symbols expected for this simple harness.
    assert!(
        report.unresolved.is_empty(),
        "unresolved symbols: {:?}",
        report.unresolved
    );

    let mut exec = NativeExecutor::new();
    exec.add_image(name, image);
    exec.map_segments().expect("map_segments");
    assert!(exec.is_mapped());

    // JNI_OnLoad should be exported and callable.
    let result = exec
        .call_jni_on_load(&lib_name, 0x1234, 0)
        .unwrap_or_else(|e| panic!("call_jni_on_load failed: {e}"));
    assert_eq!(
        result, JNI_VERSION_1_6,
        "JNI_OnLoad should return JNI_VERSION_1_6"
    );
}

#[test]
fn raw_call_address_executes_harness_add() {
    // Proves the mmap + executable mapping + ABI call path end-to-end on
    // Linux x86_64: call harness_add(20, 22) and expect 42.
    let path = harness_so_path();
    let bytes = std::fs::read(&path).expect("read harness .so");
    let lib_name = path.file_name().unwrap().to_string_lossy().to_string();

    let loaded = load_named_libs(&[(lib_name.clone(), bytes)], 0x7000_0000)
        .unwrap_or_else(|e| panic!("load_named_libs failed: {e}"));
    let (name, image, _report) = loaded.into_iter().next().unwrap();

    let mut exec = NativeExecutor::new();
    exec.add_image(name, image);
    exec.map_segments().expect("map_segments");
    assert!(exec.is_mapped());

    let addr = exec
        .resolve("harness_add")
        .expect("harness_add should be exported");
    let ret = exec
        .call_address(addr, &[20u64, 22u64])
        .expect("call harness_add(20,22)");
    assert_eq!(ret, 42, "harness_add(20, 22) should return 42, got {}", ret);
}
