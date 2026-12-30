//! Fase 7 integration test: two parallel API 33 device instances executing
//! headless CI scripts concurrently with completely isolated state.

use std::path::PathBuf;

fn root_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(rel)
}

#[test]
fn two_parallel_devices_run_isolated_headless_scripts() {
    let apk_path = root_path("examples/apk-sample/sample.apk");
    let fw_bytes = std::fs::read(root_path("framework/framework.dex")).expect("framework.dex");

    let base = std::env::temp_dir().join(format!("nyawit-fase7-parallel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let dev_a = base.join("pixel-7-api33");
    let dev_b = base.join("tablet-api33");
    let shot_a = base.join("a.png");
    let shot_b = base.join("b.png");

    let script_a = format!(
        "# device A (phone)\nboot 360 640\ninstall {}\nlaunch com.example.nyawithello\nframe 2\ntap 180 320\nscreenshot {}\nshutdown\n",
        apk_path.display(),
        shot_a.display()
    );
    let script_b = format!(
        "# device B (tablet, launcher only)\nboot 800 1280\nframe 2\nrecents\nscreenshot {}\nshutdown\n",
        shot_b.display()
    );

    let fw_a = fw_bytes.clone();
    let fw_b = fw_bytes;
    let dir_a = dev_a.clone();
    let dir_b = dev_b.clone();

    let h_a = std::thread::spawn(move || {
        let cmds = engine::script::parse_script(&script_a).expect("parse A");
        engine::script::run_script(&dir_a, Some(&fw_a), 360, 640, &cmds).expect("run A")
    });
    let h_b = std::thread::spawn(move || {
        let cmds = engine::script::parse_script(&script_b).expect("parse B");
        engine::script::run_script(&dir_b, Some(&fw_b), 800, 1280, &cmds).expect("run B")
    });

    let rep_a = h_a.join().expect("thread A");
    let rep_b = h_b.join().expect("thread B");

    assert_eq!(
        rep_a.launched_activities,
        ["com.example.nyawithello.MainActivity"]
    );
    assert!(rep_b.launched_activities.is_empty());

    // Device A has the APK installed; Device B stays completely clean.
    assert_eq!(engine::list_installed_apps(&dev_a).unwrap().len(), 1);
    assert_eq!(engine::list_installed_apps(&dev_b).unwrap().len(), 0);

    assert!(std::fs::metadata(&shot_a).unwrap().len() > 0);
    assert!(std::fs::metadata(&shot_b).unwrap().len() > 0);

    let _ = std::fs::remove_dir_all(&base);
}
