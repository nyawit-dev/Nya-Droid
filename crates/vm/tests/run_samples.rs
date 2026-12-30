//! Interpreter tests: run real javac+d8-generated DEX fixtures in the
//! NyawitDroid VM and compare stdout byte-for-byte.

use std::path::PathBuf;

fn fixture(rel: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(rel);
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn hello_world_prints_from_own_interpreter() {
    let bytes = fixture("examples/hello/hello.dex");
    let out = vm::run_main_capture(&bytes, "LHello;").expect("hello should run");
    assert_eq!(out, "Hello from NyawitDroid!\n");
}

#[test]
fn calc_loop_arithmetic_and_branches() {
    // sum = 1+2+3+4+5; exercises const/4, if-gt, add-int/2addr,
    // add-int/lit8, goto, const/16, if-ne, println(I), println(String).
    let bytes = fixture("examples/calc/calc.dex");
    let out = vm::run_main_capture(&bytes, "LCalc;").expect("calc should run");
    assert_eq!(out, "15\nok\n");
}

#[test]
fn missing_entry_point_is_an_error_not_a_panic() {
    let bytes = fixture("examples/hello/hello.dex");
    assert!(vm::run_main_capture(&bytes, "LNope;").is_err());
    assert!(vm::run_main_capture(&bytes[..40], "LHello;").is_err());
}
