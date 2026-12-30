//! Fase 3 engine tests: headless boot of the sample APK (activity
//! launch + frame render + system bars + screenshot) and the
//! launcher session (grid draw, tap-to-launch, home/back/recents).

use std::path::PathBuf;

fn load(rel: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(rel);
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn boot_headless_sample_apk() {
    let apk_bytes = load("examples/apk-sample/sample.apk");
    let fw = load("framework/framework.dex");
    let screenshot = std::env::temp_dir().join("nyawit-boot-test.png");
    let opts = engine::BootOptions {
        width: 360,
        height: 640,
        frame_count: 2,
        tap: Some((180.0, 320.0)),
        screenshot: Some(screenshot.clone()),
    };
    let report = engine::boot_headless(&apk_bytes, Some(&fw), &opts).expect("boot headless");
    assert_eq!(report.activity, "com.example.nyawithello.MainActivity");
    assert_eq!(report.frames, 2);
    assert_eq!(report.recents, ["com.example.nyawithello.MainActivity"]);

    let fb = report.framebuffer.expect("framebuffer");
    assert_eq!((fb.width, fb.height), (360, 640));
    // System bars drawn by the engine (status bar top, nav bar bottom).
    assert_eq!(fb.get_pixel(5, 5), 0xFF202020);
    assert_eq!(fb.get_pixel(5, 635), 0xFF202020);
    assert!(fb.count_pixels_not(0xFF000000) > 0);

    assert!(screenshot.exists(), "screenshot written");
    assert!(std::fs::metadata(&screenshot)
        .map(|m| m.len() > 0)
        .unwrap_or(false));
    let _ = std::fs::remove_file(&screenshot);
}

#[test]
fn launcher_tap_launch_home_back() {
    let apk_bytes = load("examples/apk-sample/sample.apk");
    let fw = load("framework/framework.dex");
    let archive = apk::ApkArchive::parse(&apk_bytes).expect("sample parses");
    let installed = vec![engine::InstalledApp {
        info: archive.info.clone(),
        apk_bytes,
    }];
    let mut session = engine::DeviceSession::new(
        Some(dex::DexFile::parse(&fw).unwrap()),
        installed,
        360,
        640,
        Vec::<u8>::new(),
    );
    assert!(session.is_launcher());

    // Launcher frame renders something beyond its background.
    let fb = session.draw_frame().expect("launcher frame").clone();
    assert!(fb.count_pixels_not(0xFF101018) > 0);

    // Tap the first (only) icon cell: center of cell (0,0).
    session.tap(60.0, 96.0).expect("tap icon");
    assert_eq!(
        session.activity_class(),
        Some("Lcom/example/nyawithello/MainActivity;")
    );
    assert!(!session.is_launcher());
    assert_eq!(session.recents(), ["com.example.nyawithello.MainActivity"]);

    session.draw_frame().expect("activity frame");

    session.press_home();
    assert!(session.is_launcher());

    // Relaunch, then Back (Activity.onBackPressed -> finish) returns to launcher.
    session.tap(60.0, 96.0).expect("tap icon again");
    assert!(!session.is_launcher());
    session.press_back().expect("back");
    assert!(session.is_launcher());
}

#[test]
fn install_and_list_apps() {
    let apk_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/apk-sample/sample.apk");
    let dir = std::env::temp_dir().join("nyawit-instance-test");
    let _ = std::fs::remove_dir_all(&dir);
    let info = engine::install_apk(&dir, &apk_path).expect("install");
    assert_eq!(info.package, "com.example.nyawithello");
    let apps = engine::list_installed_apps(&dir).expect("list");
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].info.package, "com.example.nyawithello");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn load_native_libs_none_for_sample_apk() {
    let apk = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/apk-sample/sample.apk"),
    )
    .expect("read sample apk");
    let libs = engine::load_apk_native_libs(&apk).expect("load libs");
    assert!(libs.is_empty());
}

#[test]
fn activity_and_canvas_survive_gc_sweeps() {
    let apk_bytes = load("examples/apk-sample/sample.apk");
    let fw = load("framework/framework.dex");
    let mut session = engine::DeviceSession::new(
        Some(dex::DexFile::parse(&fw).unwrap()),
        Vec::new(),
        360,
        640,
        Vec::<u8>::new(),
    );
    session.vm().gc_threshold = 16;
    session.launch_apk(apk_bytes).expect("launch");
    for _ in 0..40 {
        session.draw_frame().expect("draw under GC pressure");
    }
    assert!(session.vm().gc_collections() > 0);
}

#[test]
fn hidpi_2x_m3e_home_screen_and_settings() {
    let fw = load("framework/framework.dex");
    let mut session = engine::DeviceSession::new(
        Some(dex::DexFile::parse(&fw).unwrap()),
        Vec::new(),
        360,
        640,
        Vec::<u8>::new(),
    );
    session.set_render_scale(2.0);
    let fb = session.draw_frame().expect("draw dark 2x home");
    assert_eq!((fb.width, fb.height), (720, 1280));
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target");
    fb.write_png(&out_dir.join("demo-m3e-dark.png")).unwrap();

    // Open built-in Settings via Dock slot 0
    session.open_settings();
    let fb_set = session.draw_frame().expect("draw 2x settings");
    assert_eq!((fb_set.width, fb_set.height), (720, 1280));
    fb_set
        .write_png(&out_dir.join("demo-m3e-settings.png"))
        .unwrap();

    // Toggle to Light Mode on Home Screen
    session.toggle_dark_mode();
    session.press_home();
    let fb_light = session.draw_frame().expect("draw light 2x home");
    fb_light
        .write_png(&out_dir.join("demo-m3e-light.png"))
        .unwrap();
}
