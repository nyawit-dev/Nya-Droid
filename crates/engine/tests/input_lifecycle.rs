//! Input-stream and lifecycle integration tests against the sample
//! APK. These run against whatever framework.dex is checked in: with
//! an older dex the engine must degrade gracefully (legacy MotionEvent
//! factory, onBackPressed fallback, system services unavailable),
//! with a rebuilt dex the app receives the full streams.

use std::path::PathBuf;

use engine::input::LifecycleState;

fn load(rel: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(rel);
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn session_with_sample() -> engine::DeviceSession<Vec<u8>> {
    let apk_bytes = load("examples/apk-sample/sample.apk");
    let fw = load("framework/framework.dex");
    let archive = apk::ApkArchive::parse(&apk_bytes).expect("sample parses");
    let installed = vec![engine::InstalledApp {
        info: archive.info.clone(),
        apk_bytes,
    }];
    engine::DeviceSession::new(
        Some(dex::DexFile::parse(&fw).unwrap()),
        installed,
        360,
        640,
        Vec::<u8>::new(),
    )
}

/// Launch the sample APK from its home-grid icon. The AOSP entries
/// come first in the merged grid, then tap the installed app's cell
/// center from the shared `HomeLayout` geometry (paging there first
/// if the screen is too small to show it on page one).
fn launch_sample_from_home(session: &mut engine::DeviceSession<Vec<u8>>) {
    let layout = gfx::home::HomeLayout::compute(360.0, 640.0);
    let index = engine::home::HOME_APP_INDICES.len();
    let page = index / layout.visible_capacity();
    for _ in 0..page {
        session
            .swipe(300.0, 320.0, 100.0, 320.0)
            .expect("page swipe");
    }
    let (cx, cy) = layout
        .cell_center(index % layout.visible_capacity())
        .expect("installed cell visible");
    session.tap(cx, cy).expect("tap installed icon");
}

#[test]
fn lifecycle_home_relaunch_back() {
    let mut session = session_with_sample();
    assert_eq!(session.lifecycle_state(), LifecycleState::None);

    launch_sample_from_home(&mut session);
    assert!(session.app_foreground());
    assert_eq!(session.lifecycle_state(), LifecycleState::Resumed);

    // Home backgrounds the activity (onPause -> onStop), it is not
    // destroyed, and relaunching brings the same instance forward
    // (onRestart -> onStart -> onResume).
    session.press_home();
    assert!(session.is_launcher());
    assert_eq!(session.lifecycle_state(), LifecycleState::Stopped);
    launch_sample_from_home(&mut session);
    assert_eq!(session.lifecycle_state(), LifecycleState::Resumed);
    assert!(session.app_foreground());

    // Recents also backgrounds; lock/unlock cycles the lifecycle.
    session.show_recents();
    assert_eq!(session.lifecycle_state(), LifecycleState::Stopped);
    session.tap(180.0, 320.0).expect("tap recent card");
    assert_eq!(session.lifecycle_state(), LifecycleState::Resumed);
    session.toggle_power_lock();
    assert_eq!(session.lifecycle_state(), LifecycleState::Stopped);
    session.toggle_power_lock();
    assert_eq!(session.lifecycle_state(), LifecycleState::Resumed);

    // Back finishes the activity (pause/stop/destroy) -> launcher.
    session.press_back().expect("back");
    assert!(session.is_launcher());
    assert_eq!(session.lifecycle_state(), LifecycleState::None);
    assert_eq!(session.activity_class(), None);
}

#[test]
fn touch_and_key_streams_reach_foreground_app() {
    let mut session = session_with_sample();
    // Shell surface in front: stream API declines, shell keeps it.
    assert!(!session.touch_down(100.0, 300.0).unwrap());
    assert!(!session.key_down(29, 'a' as i32).unwrap());

    launch_sample_from_home(&mut session);
    assert!(session.app_foreground());

    // Full live stream: down/move/up, then a cancelled stream.
    session.touch_down(100.0, 300.0).unwrap();
    assert!(session.is_touch_active());
    session.touch_move(120.0, 260.0).unwrap();
    session.touch_move(140.0, 220.0).unwrap();
    session.touch_up(150.0, 200.0).unwrap();
    assert!(!session.is_touch_active());
    session.touch_down(100.0, 300.0).unwrap();
    session.touch_cancel().unwrap();
    assert!(!session.is_touch_active());
    // Orphan up is dropped, not delivered.
    assert!(!session.touch_up(100.0, 300.0).unwrap());

    // Completed swipe inside the app is delivered as a stream
    // instead of being dropped by the shell.
    session.swipe(180.0, 450.0, 180.0, 250.0).unwrap();
    assert!(session.app_foreground());
    // Tap and long-press inside the app also stream through.
    session.tap(180.0, 320.0).unwrap();
    session.long_press(180.0, 320.0);
    session.scroll(3.0);

    // Keyboard input goes to the app as KeyEvents.
    session.text_input('a');
    session.backspace();
    session.submit_enter();
    session.key_down(66, '\n' as i32).unwrap();
    session.key_up(66).unwrap();
    assert!(session.app_foreground());
}

#[test]
fn live_adb_commands_drive_session() {
    let mut sess = engine::DeviceSession::new(None, vec![], 412, 915, Vec::<u8>::new());
    let before_dark = sess.is_dark_mode();
    assert!(sess.apply_live_adb_command(&format!("dark {}", !before_dark)));
    assert_eq!(sess.is_dark_mode(), !before_dark);

    // Tap empty wallpaper area -> ripple spawns; tap key/power/home -> live session updates.
    assert!(sess.apply_live_adb_command("tap 390 620"));
    assert!(!sess.anim.ripples.is_empty());
    assert!(sess.apply_live_adb_command("tap 120 200")); // hits Clock icon on Home
    assert!(!sess.is_launcher());
    assert!(sess.apply_live_adb_command("key power"));
    assert!(sess.apply_live_adb_command("key power"));
    assert!(sess.apply_live_adb_command("key home"));
    assert!(sess.is_launcher());
    assert!(!sess.apply_live_adb_command("unknown_cmd 1 2"));
}

#[test]
fn system_services_sync_never_breaks_shell() {
    let mut session = session_with_sample();
    launch_sample_from_home(&mut session);
    // GPS/network/clipboard changes push toward the app (or degrade
    // silently on an older framework dex) without failing the shell.
    session.cycle_gps_preset();
    session.cycle_network();
    session.cycle_network();
    session.paste_clipboard("halo nyawit");
    assert_eq!(session.copy_clipboard(), "halo nyawit");
    session.draw_frame().expect("frame after service sync");
    assert!(session.app_foreground());
}
