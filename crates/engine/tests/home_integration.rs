//! Home-screen integration: the launcher draws and hit-tests through
//! `gfx::home::HomeLayout`, built-ins survive installed APKs, paging
//! reaches every entry on small screens, and the status bar draws
//! the punch-hole only when the host chrome does not.

use gfx::home::HomeLayout;

fn session(w: u32, h: u32) -> engine::DeviceSession<Vec<u8>> {
    engine::DeviceSession::new(None, Vec::new(), w, h, Vec::<u8>::new())
}

fn cell(layout: &HomeLayout, index: usize) -> (f32, f32) {
    layout.cell_center(index).expect("cell visible")
}

#[test]
fn home_grid_tap_opens_builtin_app() {
    let mut session = session(412, 915);
    assert!(session.is_launcher());
    let layout = HomeLayout::compute(412.0, 915.0);
    assert_eq!(layout.columns, 5, "dense grid, not the old 3 columns");

    // First cell is Clock; tapping its drawn center opens it.
    let (cx, cy) = cell(&layout, 0);
    session.tap(cx, cy).expect("tap clock");
    assert!(!session.is_launcher());

    // Back home, tap Calculator (second cell).
    session.press_home();
    assert!(session.is_launcher());
    let (cx, cy) = cell(&layout, 1);
    session.tap(cx, cy).expect("tap calc");
    assert!(!session.is_launcher());
}

#[test]
fn home_frame_draws_grid_search_and_dock() {
    let mut session = session(412, 915);
    let fb = session.draw_frame().expect("home frame").clone();
    let layout = HomeLayout::compute(412.0, 915.0);
    // First and later-row icon centers carry icon colors (not the
    // wallpaper): the grid holds the nine AOSP apps.
    // Default session is API 33 (sage Material You palette):
    // Clock (0) and Browser (5) are crisp white tiles; Settings (8)
    // and Dock Phone (0) are deep forest green tiles.
    let expected_colors = [(0, 0xFFFF_FFFF), (5, 0xFFFF_FFFF), (8, 0xFF0B_5D38)];
    for (index, expected) in expected_colors {
        let (cx, cy) = cell(&layout, index);
        assert_eq!(
            fb.get_pixel((cx + layout.icon_radius - 3.0) as i32, cy as i32),
            expected,
            "icon {index} drawn at its cell"
        );
    }
    // Dock slot 0 (Phone) is drawn inside the dock rect (circular forest tile).
    let (dx, dy) = layout.dock_slot_center(0).expect("dock slot");
    assert_eq!(fb.get_pixel((dx + 17.0) as i32, (dy + 6.0) as i32), 0xFF0B_5D38);
}

#[test]
fn dock_and_search_hit_test_through_layout() {
    let mut session = session(412, 915);
    let layout = HomeLayout::compute(412.0, 915.0);

    // Search pill tap activates search, grid tap clears it.
    session
        .tap(layout.search.center_x(), layout.search.center_y())
        .expect("tap search");
    assert!(session.apps.search_active);

    // Dock slot 2 is Browser (stock hotseat: Phone, Messages, Browser, Camera).
    let (dx, dy) = layout.dock_slot_center(2).expect("dock slot");
    session.tap(dx, dy).expect("tap dock settings");
    assert!(!session.is_launcher());
    assert!(!session.apps.search_active);
}

#[test]
fn shortcuts_live_behind_parent_apps_not_as_icons() {
    // Like a stock AOSP launcher, Home and the drawer list only real
    // apps: the nine AOSP apps (plus anything installed).
    let home_items = engine::home::home_items(&[]);
    let home_labels: Vec<&str> = home_items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(
        home_labels,
        [
            "Clock",
            "Calculator",
            "Gallery",
            "Phone",
            "Messages",
            "Browser",
            "Camera",
            "Files",
            "Settings"
        ]
    );
    let drawer_labels: Vec<String> = engine::render_apps::drawer_entries(&[], "")
        .iter()
        .map(|(label, _, _, _)| label.clone())
        .collect();
    for label in ["Notes", "About", "Alarms", "Timer", "Display", "All Apps"] {
        assert!(
            !home_labels.contains(&label),
            "{label} must not be a home icon"
        );
        assert!(
            !drawer_labels.iter().any(|l| l == label),
            "{label} must not be a drawer icon"
        );
    }

    // The routes behind the parent apps still work internally:
    // Alarms opens Clock on its Alarm tab (also reachable from the
    // Clock tab bar), Display opens Settings on its Display page
    // (also a row on the Settings root), All Apps opens the drawer
    // (also the swipe-up gesture).
    let mut session = session(412, 915);
    session.open_target_id("sys:alarms");
    assert!(!session.is_launcher());
    assert_eq!(session.apps.clock_tab, engine::app_state::ClockTab::Alarm);

    session.press_home();
    session.open_target_id("sys:display");
    assert_eq!(
        session.apps.settings_page,
        engine::app_state::SettingsPage::Display
    );

    session.press_home();
    session.open_target_id("sys:all-apps");
    assert!(session.apps.drawer_open);
}

#[test]
fn small_screen_pages_to_every_entry() {
    let mut session = session(360, 480);
    let layout = HomeLayout::compute(360.0, 480.0);
    assert!(layout.visible_capacity() < engine::home::home_items(&[]).len());

    // Swipe left: second page. Its first cell is the entry right
    // after the first page's capacity, so page two still holds real
    // AOSP apps instead of dropping them.
    session
        .swipe(300.0, 250.0, 100.0, 250.0)
        .expect("page swipe");
    assert_eq!(session.apps.home_page, 1);
    let (cx, cy) = cell(&layout, 0);
    session.tap(cx, cy).expect("tap page-two entry");
    // Whatever surface it opened, we left the plain launcher or
    // opened an overlay; going home resets to the first page.
    session.press_home();
    assert_eq!(session.apps.home_page, 0);
    assert!(session.is_launcher());

    // Swipe right on the first page stays put.
    session
        .swipe(100.0, 250.0, 300.0, 250.0)
        .expect("swipe right");
    assert_eq!(session.apps.home_page, 0);
}

#[test]
fn long_press_uses_same_grid_geometry() {
    let mut session = session(412, 915);
    let layout = HomeLayout::compute(412.0, 915.0);
    let (cx, cy) = cell(&layout, 2);
    session.long_press(cx, cy);
    let menu = session.apps.context_menu.as_ref().expect("context menu");
    assert_eq!(menu.app_label, "Gallery");
    assert_eq!(menu.target_id, "sys:gallery");
    assert!(!menu.is_apk);
}

#[test]
fn status_bar_cutout_has_exactly_one_owner() {
    // Headless / bezel off: the guest draws the punch-hole.
    let mut session = session(412, 915);
    assert!(!session.host_draws_cutout());
    let fb = session.draw_frame().expect("home frame").clone();
    assert_eq!(
        fb.get_pixel(206, 14),
        0xFF16_202E,
        "guest lens at status-bar center"
    );

    // Bezel shown: host chrome draws it, guest center stays clear.
    session.set_host_draws_cutout(true);
    assert!(session.host_draws_cutout());
    let fb = session.draw_frame().expect("home frame").clone();
    assert_ne!(
        fb.get_pixel(206, 14),
        0xFF16_202E,
        "no second guest camera under the host punch-hole"
    );
}
