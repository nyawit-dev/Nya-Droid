//! JNI harness `.so` integration test (Phase 5, Linux only).
//!
//! Builds `libjni_harness.so` from `examples/fase5/jni-harness/jni_harness.c`
//! with `-Wall -Wextra -Werror -nostdlib -fno-stack-protector` (the
//! harness calls no libc functions, and a freestanding build keeps host
//! runtime symbols the custom loader cannot resolve out of the `.so`),
//! loads it into the `NativeExecutor`, maps
//! its segments, and calls `JNI_OnLoad` through a minimal JavaVM stub.
//! Verifies the end-to-end native execution path.
//!
//! The build is self-contained: paths are resolved from
//! `CARGO_MANIFEST_DIR` (never the process working directory), the `.so`
//! is written to a per-process temporary directory, and it is built once
//! per test binary so parallel tests cannot race on the same output file.
//! Set `NYAWIT_JNI_HARNESS_SO` to test a specific prebuilt `.so` instead.
//! A prebuilt `target/debug/libjni_harness.so` (for example from
//! `./examples/fase5/jni-harness/build.sh target/debug`) is only used as
//! a fallback when the harness source or a C compiler is unavailable; a
//! compiler failure is reported, never masked by a stale prebuilt copy.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ndk::execute::NativeExecutor;
use ndk::loader::load_named_libs;

const JNI_VERSION_1_6: i32 = 0x00010006;

fn harness_so_path() -> PathBuf {
    static HARNESS_SO: OnceLock<PathBuf> = OnceLock::new();
    HARNESS_SO.get_or_init(build_or_find_harness_so).clone()
}

fn build_or_find_harness_so() -> PathBuf {
    if let Some(path) = std::env::var_os("NYAWIT_JNI_HARNESS_SO") {
        let path = PathBuf::from(path);
        assert!(
            path.is_file(),
            "NYAWIT_JNI_HARNESS_SO={} is not a file",
            path.display()
        );
        return path;
    }

    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let harness_dir = manifest_dir.join("../../examples/fase5/jni-harness");
    let source = harness_dir.join("jni_harness.c");
    let prebuilt = manifest_dir.join("../../target/debug/libjni_harness.so");

    if source.is_file() {
        match build_harness(&source, &harness_dir) {
            Ok(path) => return path,
            Err(failure) if failure.compiler_ran => {
                panic!(
                    "building {} failed:\n{}",
                    source.display(),
                    failure.diagnostics
                );
            }
            Err(failure) => {
                if prebuilt.is_file() {
                    return prebuilt;
                }
                panic!(
                    "no C compiler available to build {} and no prebuilt copy at {}:\n{}",
                    source.display(),
                    prebuilt.display(),
                    failure.diagnostics
                );
            }
        }
    }

    if prebuilt.is_file() {
        return prebuilt;
    }
    panic!(
        "harness source not found at {} and no prebuilt copy at {};\nbuild it first:\n  ./examples/fase5/jni-harness/build.sh target/debug",
        source.display(),
        prebuilt.display()
    );
}

struct BuildFailure {
    /// True when a compiler ran and rejected the source; false when no
    /// compiler could be started at all.
    compiler_ran: bool,
    diagnostics: String,
}

fn build_harness(source: &Path, harness_dir: &Path) -> Result<PathBuf, BuildFailure> {
    let out_dir =
        std::env::temp_dir().join(format!("nya-droid-jni-harness-{}", std::process::id()));
    std::fs::create_dir_all(&out_dir).map_err(|err| BuildFailure {
        compiler_ran: false,
        diagnostics: format!("create {}: {err}", out_dir.display()),
    })?;
    let out = out_dir.join("libjni_harness.so");

    let mut compiler_ran = false;
    let mut diagnostics = String::new();
    for cc in ["cc", "clang", "gcc"] {
        let output = std::process::Command::new(cc)
            .args([
                "-std=c99",
                "-shared",
                "-fPIC",
                "-O2",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-nostdlib",
                "-fno-stack-protector",
                "-I",
            ])
            .arg(harness_dir)
            .arg("-o")
            .arg(&out)
            .arg(source)
            .output();
        match output {
            Ok(output) if output.status.success() && out.is_file() => return Ok(out),
            Ok(output) => {
                compiler_ran = true;
                diagnostics.push_str(&format!(
                    "{cc} exited with {}:\n{}\n",
                    output.status,
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            Err(err) => {
                diagnostics.push_str(&format!("{cc}: {err}\n"));
            }
        }
    }
    Err(BuildFailure {
        compiler_ran,
        diagnostics,
    })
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
