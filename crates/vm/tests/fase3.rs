//! Fase 3 tests: Android view system (measure/layout/draw/touch) in the
//! Java framework, rendered into a CPU framebuffer via Canvas natives.

use std::path::PathBuf;

fn load(rel: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(rel);
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn testapp3_measure_layout_click() {
    let fw = load("framework/framework.dex");
    let app = load("examples/fase3/app3.dex");
    let out = vm::run_main_capture_multi(&[&fw, &app], "LTestApp3;").expect("TestApp3 should run");
    // 360x640 root measured size; button top (TextView height (int)(14*1.4)=19);
    // button height 19; TextView measured width (8 chars * 14 * 0.6 = 67.2 -> 67);
    // one click counted; done-1 summary.
    assert_eq!(out, "360x640\n19\n19\n67\n1\ndone-1\n");
}

#[test]
fn testapp3_draw_pixels() {
    let fw = load("framework/framework.dex");
    let app = load("examples/fase3/app3.dex");
    let mut machine = vm::Vm::new_with_dexes(
        vec![
            dex::DexFile::parse(&fw).unwrap(),
            dex::DexFile::parse(&app).unwrap(),
        ],
        Vec::new(),
    );
    machine.run_main("LTestApp3;").expect("TestApp3 main");

    let root = machine
        .get_static_field("LTestApp3;", "rootView", "Landroid/view/View;")
        .expect("rootView static");
    assert!(
        matches!(root, vm::Value::Ref(r) if r != 0),
        "root view retained"
    );

    machine.begin_frame(360, 640, 0xFF000000);
    let canvas = machine.create_canvas_obj().expect("canvas");
    machine
        .call_virtual(
            root,
            "draw",
            "(Landroid/graphics/Canvas;)V",
            &[root, canvas],
        )
        .expect("draw hierarchy");
    let fb = machine.take_framebuffer().expect("framebuffer");

    // Root white background fills the whole laid-out area.
    assert_eq!(fb.get_pixel(300, 600), 0xFFFFFFFF);
    // Button gray background just below the TextView (top=19).
    assert_eq!(fb.get_pixel(5, 21), 0xFFCCCCCC);
    // Text glyphs (black) inside the TextView region (0..67 x 0..19) on white.
    let mut dark = 0usize;
    for y in 0..19i32 {
        for x in 0..67i32 {
            if fb.get_pixel(x, y) != 0xFFFFFFFF {
                dark += 1;
            }
        }
    }
    assert!(dark > 0, "expected text pixels in TextView region");
}
