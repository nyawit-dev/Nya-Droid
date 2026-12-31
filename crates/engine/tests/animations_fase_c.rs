//! Visual & behavioral verification of Fase C animations:
//! Icon-to-Window Morph launch, Activity Push/Pop, Predictive Back live
//! rounded-window preview, Theme crossfade, and Developer Options scales.

use std::path::PathBuf;

fn out_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(name)
}

#[test]
fn compositor_animations_render_and_respect_reduce_motion() {
    let mut sess = engine::DeviceSession::new(None, vec![], 412, 915, Vec::<u8>::new());
    sess.set_render_scale(1.0);
    sess.sensors.slow_animations = true; // 4x slow-mo so mid-transition frames are crisp.

    // Draw initial Home screen (populates framebuffer for snapshot_from).
    sess.draw_frame().expect("initial home");

    // 1. Icon-to-Window Morph launch from bottom-left Settings icon area.
    let _ = sess.tap(60.0, 440.0);
    sess.open_settings();
    assert!(sess.anim.is_animating(), "app_enter should be active");
    assert!(sess.anim.snapshot_from.is_some(), "snapshot_from captured");
    std::thread::sleep(std::time::Duration::from_millis(240));
    let morph_fb = sess.draw_frame().expect("morph mid-frame").clone();
    let _ = morph_fb.write_png(&out_path("anim-app-morph.png"));

    // 2. Predictive Back live rounded-window preview.
    sess.sensors.slow_animations = false;
    sess.anim.app_enter = None;
    sess.anim.snapshot_from = None;
    sess.set_back_peek(0.75, true);
    let back_fb = sess.draw_frame().expect("predictive back frame").clone();
    // Outer top-left corner must be dark backdrop because the window shrank & rounded.
    assert_eq!(back_fb.get_pixel(0, 0), 0xFF0A_0D14);
    let _ = back_fb.write_png(&out_path("anim-predictive-back.png"));
    sess.set_back_peek(0.0, true);

    // 3. Settings -> Developer Options Activity Push transition + settled screen.
    sess.sensors.slow_animations = true;
    // Tap Developer options row (index 4).
    let dev_y = gfx::chrome::STATUS_BAR_H + 56.0 + 4.0 * 56.0 + 28.0;
    let _ = sess.tap(200.0, dev_y);
    assert!(sess.anim.activity_slide.is_some(), "activity push should be active");
    std::thread::sleep(std::time::Duration::from_millis(260));
    let push_fb = sess.draw_frame().expect("activity push mid-frame").clone();
    let _ = push_fb.write_png(&out_path("anim-activity-push.png"));

    // Settled Developer Options screen showing all animation scales.
    sess.anim.activity_slide = None;
    sess.anim.snapshot_from = None;
    sess.anim.ripples.clear();
    let dev_fb = sess.draw_frame().expect("developer options settled").clone();
    let _ = dev_fb.write_png(&out_path("anim-developer-options.png"));

    // 4. Reduce motion suppresses snapshot transitions immediately.
    sess.sensors.reduce_motion = true;
    sess.anim.snapshot_from = None;
    sess.toggle_dark_mode();
    assert!(sess.anim.theme_fade.is_none());
    assert!(sess.anim.snapshot_from.is_none());

    // 5. Cold boot animation renders pulsing NyawitDroid emblem overlay.
    sess.sensors.reduce_motion = false;
    sess.sensors.slow_animations = false;
    sess.start_boot_animation();
    assert!(sess.anim.boot_anim.is_some());
    std::thread::sleep(std::time::Duration::from_millis(120));
    let boot_fb = sess.draw_frame().expect("boot animation frame").clone();
    let _ = boot_fb.write_png(&out_path("anim-boot.png"));
}
