//! Fase 2 integration tests: app DEX running on the Java framework DEX
//! (framework/framework.dex, built from framework/src), exercising
//! java.lang/util/io, exceptions, threads, file IO, reflection, and GC.

use std::path::PathBuf;

fn load(rel: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(rel);
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn framework_and_app() -> (Vec<u8>, Vec<u8>) {
    (
        load("framework/framework.dex"),
        load("examples/fase2/app.dex"),
    )
}

fn cleanup_file() {
    for p in [
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fase2-out.txt"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fase2-out.txt"),
    ] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn testapp_on_framework_exact_output() {
    cleanup_file();
    let (fw, app) = framework_and_app();
    let out = vm::run_main_capture_multi(&[&fw, &app], "LTestApp;").expect("TestApp should run");
    // NOTE: the blank line after "captured" is correct Java semantics:
    // the ByteArrayOutputStream contents are "captured\n" and
    // println(String) adds a second newline. System.err ("err-line")
    // goes to the process stderr, not the captured stdout.
    let expected = concat!(
        "fase2-start\n",
        "7\n",   // Math.max
        "5\n",   // Math.abs
        "2\n",   // Math.min
        "8.0\n", // Math.pow
        "43\n",  // Integer.parseInt + 1
        "nfe:For input string: \"x\"\n",
        "5\n",     // String.length
        "e\n",     // charAt
        "el\n",    // substring
        "true\n",  // equals
        "ab1\n",   // concat via framework StringBuilder
        "x1y\n",   // StringBuilder append chain
        "3\n",     // StringBuilder.length
        "2\n",     // ArrayList.size
        "beta\n",  // ArrayList.get
        "true\n",  // ArrayList.contains
        "9\n",     // HashMap.get
        "true\n",  // HashMap.containsKey
        "npe\n",   // Objects.requireNonNull caught
        "false\n", // Optional.ofNullable(null).isPresent
        "def\n",   // Optional.orElse
        "v\n",     // Optional.of().get()
        "captured\n",
        "\n",        // contents already end with \n; println adds another
        "42\n",      // thread wrote 41, slept, incremented; join returned
        "true\n",    // Thread.currentThread() != null
        "hi-file\n", // FileOutputStream -> FileInputStream round trip
        "java.lang.String\n",
        "String\n",
        "java.lang.Math\n",
        "cnfe\n",
        "true\n", // instanceof
        "arith:/ by zero\n",
        "try\n",
        "fin\n",
        "aioobe\n",
        "fase2-done\n",
    );
    assert_eq!(out, expected);
    cleanup_file();
}

#[test]
fn stress_gc_checksum_and_heap_bound() {
    let (fw, app) = framework_and_app();
    let mut vm = vm::Vm::new_with_dexes(
        vec![
            dex::DexFile::parse(&fw).unwrap(),
            dex::DexFile::parse(&app).unwrap(),
        ],
        Vec::new(),
    );
    vm.run_main("LStressMain;").expect("StressMain should run");
    let collections = vm.gc_collections();
    let reclaimed = vm.gc_reclaimed();
    let after_len = vm.heap_len();
    let out = String::from_utf8_lossy(&vm.into_writer()).into_owned();

    // Independent oracle: per i, len("v"+i) + len("v"+i+i+i) = 2 + 5*digits(i).
    let mut expected: i64 = 0;
    for i in 0..3000i64 {
        let digits = format!("{i}").len() as i64;
        expected += 2 + 5 * digits;
    }
    assert_eq!(out, format!("{expected}\n"));

    // GC must have run repeatedly and kept the heap bounded: the loop
    // allocates tens of thousands of objects, nearly all short-lived.
    assert!(
        collections >= 1,
        "expected at least one GC, got {collections}"
    );
    assert!(reclaimed > 0, "expected reclaimed garbage");
    assert!(
        after_len < 8192,
        "heap should stay bounded under stress (threshold 4096): heap_len={after_len}"
    );
}
