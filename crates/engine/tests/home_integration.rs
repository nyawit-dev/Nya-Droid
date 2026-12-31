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

    // Back home, tap Calc (second cell).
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
    // First and a later-row icon center carry icon colors (not the
    // wallpaper): the grid is populated well beyond the old 7 icons.
    for index in [0, 12, 24, 29] {
        let (cx, cy) = cell(&layout, index);
        let expected = engine::home::BUILTIN_HOME_APPS[index].color;
        // Sample inside the icon disc, clear of the glyph strokes.
        assert_eq!(
            fb.get_pixel((cx + layout.icon_radius - 3.0) as i32, cy as i32),
            expected,
            "icon {index} drawn at its cell"
        );
    }
    // Dock slot 0 (Camera) is drawn inside the dock rect.
    let (dx, dy) = layout.dock_slot_center(0).expect("dock slot");
    assert_eq!(
        fb.get_pixel((dx + 17.0) as i32, dy as i32),
        engine::home::BUILTIN_HOME_APPS[engine::home::DOCK_HOME_INDICES[0]].color
    );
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

    // Dock slot 2 is Settings.
    let (dx, dy) = layout.dock_slot_center(2).expect("dock slot");
    session.tap(dx, dy).expect("tap dock settings");
    assert!(!session.is_launcher());
    assert!(!session.apps.search_active);
}

#[test]
fn shortcut_entries_open_real_surfaces() {
    let mut session = session(412, 915);
    let layout = HomeLayout::compute(412.0, 915.0);
    let index_of = |label: &str| {
        engine::home::BUILTIN_HOME_APPS
            .iter()
            .position(|a| a.label == label)
            .expect("builtin label")
    };

    // Alarms opens the Clock app on its Alarm tab.
    let (cx, cy) = cell(&layout, index_of("Alarms"));
    session.tap(cx, cy).expect("tap alarms");
    assert!(!session.is_launcher());
    assert_eq!(session.apps.clock_tab, engine::app_state::ClockTab::Alarm);

    // Display opens Settings on its Display page.
    session.press_home();
    let (cx, cy) = cell(&layout, index_of("Display"));
    session.tap(cx, cy).expect("tap display");
    assert_eq!(
        session.apps.settings_page,
        engine::app_state::SettingsPage::Display
    );

    // All Apps opens the drawer.
    session.press_home();
    let (cx, cy) = cell(&layout, index_of("All Apps"));
    session.tap(cx, cy).expect("tap all apps");
    assert!(session.apps.drawer_open);
}

#[test]
fn small_screen_pages_to_every_entry() {
    let mut session = session(360, 640);
    let layout = HomeLayout::compute(360.0, 640.0);
    assert!(layout.visible_capacity() < engine::home::BUILTIN_HOME_APPS.len());

    // Swipe left: second page. Its first cell is the entry right
    // after the first page's capacity (History is last overall, so
    // page two still holds real entries).
    session
        .swipe(300.0, 320.0, 100.0, 320.0)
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
        .swipe(100.0, 320.0, 300.0, 320.0)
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
    assert_eq!(menu.app_label, "Notes");
    assert_eq!(menu.target_id, "sys:notes");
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
