//! Render the home screen and Quick Settings for every SDK era skin
//! to PNGs, so the per-Android-version looks can be compared side by
//! side.
//!
//! Usage: `cargo run -p engine --example sdk_skins -- [output_dir]`
//! Default output dir: `~/workspace/nya-droid-shots`.
//! Writes `sdk{api}-home.png` and `sdk{api}-qs.png` for API
//! 30, 31, 33, 34 and 35 (Pixel 7 logical size, 412x915, no
//! framework dex, no installed apps).

use std::path::PathBuf;
use std::time::Duration;

use engine::DeviceSession;

fn main() {
    let out_dir: PathBuf = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join("workspace/nya-droid-shots"))
                .unwrap_or_else(|| PathBuf::from("nya-droid-shots"))
        });
    std::fs::create_dir_all(&out_dir).expect("create output dir");

    for api in [30, 31, 33, 34, 35] {
        let mut session = DeviceSession::new(None, Vec::new(), 412, 915, Vec::<u8>::new());
        session.set_device_info("Pixel 7", api);

        let home_path = out_dir.join(format!("sdk{api}-home.png"));
        session
            .draw_frame()
            .expect("draw home frame")
            .write_png(&home_path)
            .expect("write home png");
        println!("{}", home_path.display());

        session.toggle_quick_settings();
        // Let the shade slide-in animation settle so the QS panel is
        // fully on screen in the shot.
        std::thread::sleep(Duration::from_millis(300));
        let qs_path = out_dir.join(format!("sdk{api}-qs.png"));
        session
            .draw_frame()
            .expect("draw QS frame")
            .write_png(&qs_path)
            .expect("write QS png");
        println!("{}", qs_path.display());
    }
}
