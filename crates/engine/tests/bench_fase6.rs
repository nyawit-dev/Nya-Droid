//! Fase 6 benchmark smoke: verifies cold headless boot completes well under
//! the 2-second target KPI from plan §0 / Fase 6.

use std::path::PathBuf;
use std::time::Instant;

fn load(rel: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(rel);
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn headless_boot_under_two_seconds() {
    let apk_bytes = load("examples/apk-sample/sample.apk");
    let fw = load("framework/framework.dex");
    let opts = engine::BootOptions {
        width: 360,
        height: 640,
        frame_count: 5,
        tap: None,
        screenshot: None,
    };

    let start = Instant::now();
    let report = engine::boot_headless(&apk_bytes, Some(&fw), &opts).expect("boot headless");
    let elapsed = start.elapsed();

    eprintln!(
        "[bench] boot+{}frames={:.2}ms avg_frame={:.2}ms",
        report.frames,
        elapsed.as_secs_f64() * 1000.0,
        report.avg_frame_ms
    );
    assert!(
        elapsed.as_secs_f64() < 2.0,
        "boot KPI exceeded 2s: {:.2}s",
        elapsed.as_secs_f64()
    );
}
