//! Home-screen entries: the genuine AOSP system apps, which are what
//! a stock launcher shows on Home and in the drawer. The same registry
//! also holds internal shortcut routes (Clock tabs, Settings pages,
//! shade, recents) — those are surfaces inside a parent app, not apps,
//! so they never appear as icons. Every entry opens or does something
//! real; there are no decorative fake apps. Geometry, merging with
//! installed APKs, drawing, and hit-testing all come from
//! [`gfx::home`] so the renderer and the tap handler share one layout.

use gfx::home::{HomeItem, HomeItemKind, HomeLayout};

/// One built-in home entry. `kind` selects the vector glyph drawn by
/// `render_apps::draw_app_glyph` (unknown kinds fall back to the
/// label's initial); `target_id` is routed by
/// `DeviceSession::open_target_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinHomeApp {
    pub label: &'static str,
    pub color: u32,
    pub kind: u8,
    pub target_id: &'static str,
}

const fn app(label: &'static str, color: u32, kind: u8, target_id: &'static str) -> BuiltinHomeApp {
    BuiltinHomeApp {
        label,
        color,
        kind,
        target_id,
    }
}

/// Built-in registry: the AOSP apps first, then the non-app entries
/// (Notes, About) whose surfaces are reached from elsewhere, then
/// shortcut routes grouped by the surface they open. Home and the app
/// drawer list only [`HOME_APP_INDICES`], exactly like a stock AOSP
/// launcher; installed APKs are appended after them by [`home_items`].
pub const BUILTIN_HOME_APPS: [BuiltinHomeApp; 30] = [
    // System apps.
    app("Clock", 0xFF0EA5E9, 3, "sys:clock"),
    app("Calculator", 0xFF14B8A6, 4, "sys:calc"),
    app("Notes", 0xFFEAB308, 8, "sys:notes"),
    app("Gallery", 0xFF0284C7, 7, "sys:gallery"),
    app("Phone", 0xFF22C55E, 11, "sys:phone"),
    app("Messages", 0xFF3B82F6, 9, "sys:messages"),
    app("Browser", 0xFF10B981, 10, "sys:browser"),
    app("Camera", 0xFF1E293B, 6, "sys:camera"),
    app("Files", 0xFFF59E0B, 5, "sys:files"),
    app("Settings", 0xFF475569, 0, "sys:settings"),
    app("About", 0xFF0D9488, 1, "sys:about"),
    // Live glance data (weather + GPS from the sensors).
    app("Weather", 0xFF38BDF8, 99, "sys:weather"),
    // Clock tabs.
    app("Alarms", 0xFF6366F1, 3, "sys:alarms"),
    app("Timer", 0xFF8B5CF6, 3, "sys:timer"),
    app("Stopwatch", 0xFFA855F7, 3, "sys:stopwatch"),
    // Settings pages.
    app("Display", 0xFF06B6D4, 99, "sys:display"),
    app("Sound", 0xFFF97316, 99, "sys:sound"),
    app("Battery", 0xFF84CC16, 99, "sys:battery"),
    app("Network", 0xFF2563EB, 10, "sys:network"),
    app("Developer", 0xFF64748B, 1, "sys:developer"),
    // Shell surfaces and appearance actions.
    app("Wallpaper", 0xFFEC4899, 7, "sys:wallpaper"),
    app("Theme", 0xFF334155, 99, "sys:theme"),
    app("Notifications", 0xFFEF4444, 9, "sys:notifications"),
    app("Controls", 0xFF0F766E, 0, "sys:controls"),
    app("Recents", 0xFF7C3AED, 99, "sys:recents"),
    // App-adjacent shortcuts.
    app("All Apps", 0xFF4F46E5, 99, "sys:all-apps"),
    app("Call Log", 0xFF16A34A, 11, "sys:call-log"),
    app("Downloads", 0xFFD97706, 5, "sys:downloads"),
    app("Screenshots", 0xFF0891B2, 6, "sys:screenshots"),
    app("History", 0xFF059669, 10, "sys:history"),
];

/// Registry indices of the genuine AOSP apps shown on Home and in the
/// app drawer, in display order: Clock, Calculator, Gallery, Phone,
/// Messages, Browser, Camera, Files, Settings. Everything else in the
/// registry (Notes, About, Weather, Clock tabs, Settings pages, shell
/// shortcuts) is a route to a surface inside one of these apps or the
/// system shade — stock Android never lists those as apps, so neither
/// do we. (AOSP Calendar/Contacts have no screen in this engine yet,
/// so they are not invented here.)
pub const HOME_APP_INDICES: [usize; 9] = [0, 1, 3, 4, 5, 6, 7, 8, 9];

/// Dock (hotseat) slots as indices into [`BUILTIN_HOME_APPS`], the
/// stock AOSP set: Phone, Messages, Browser, Camera.
pub const DOCK_HOME_INDICES: [usize; 4] = [4, 5, 6, 7];

/// Home order: the AOSP apps first — keyed by registry index so taps
/// map straight back into [`BUILTIN_HOME_APPS`] — then installed APKs
/// in install order. Installing an APK never removes a built-in icon,
/// and duplicate installed labels collapse to the first occurrence.
pub fn home_items(installed_labels: &[String]) -> Vec<HomeItem> {
    let mut items: Vec<HomeItem> = HOME_APP_INDICES
        .iter()
        .map(|&i| HomeItem {
            label: BUILTIN_HOME_APPS[i].label.to_string(),
            kind: HomeItemKind::Builtin,
            source_index: i,
        })
        .collect();
    for (i, label) in installed_labels.iter().enumerate() {
        let duplicate = items
            .iter()
            .any(|it| it.kind == HomeItemKind::Installed && &it.label == label);
        if !duplicate {
            items.push(HomeItem {
                label: label.clone(),
                kind: HomeItemKind::Installed,
                source_index: i,
            });
        }
    }
    items
}

/// Number of home pages needed for `item_count` items at this layout
/// (at least one, even when everything fits on the first page).
pub fn home_page_count(layout: &HomeLayout, item_count: usize) -> usize {
    let capacity = layout.visible_capacity().max(1);
    item_count.div_ceil(capacity).max(1)
}

/// Clamp `page` into range and return `(page, first_item_index)`.
pub fn clamp_home_page(layout: &HomeLayout, item_count: usize, page: usize) -> (usize, usize) {
    let page = page.min(home_page_count(layout, item_count) - 1);
    (page, page * layout.visible_capacity().max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfx::home::HomeItemKind;

    #[test]
    fn builtin_entries_are_unique_and_routable() {
        let mut labels: Vec<&str> = BUILTIN_HOME_APPS.iter().map(|a| a.label).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), BUILTIN_HOME_APPS.len());
        let mut targets: Vec<&str> = BUILTIN_HOME_APPS.iter().map(|a| a.target_id).collect();
        targets.sort_unstable();
        targets.dedup();
        assert_eq!(targets.len(), BUILTIN_HOME_APPS.len());
        assert!(BUILTIN_HOME_APPS
            .iter()
            .all(|a| a.target_id.starts_with("sys:")));
    }

    #[test]
    fn dock_indices_point_at_dock_apps() {
        let labels: Vec<&str> = DOCK_HOME_INDICES
            .iter()
            .map(|&i| BUILTIN_HOME_APPS[i].label)
            .collect();
        assert_eq!(labels, ["Phone", "Messages", "Browser", "Camera"]);
    }

    #[test]
    fn home_shows_only_aosp_apps_and_builtins_survive_installs() {
        // Pixel 7 logical size: five columns.
        let layout = HomeLayout::compute(412.0, 915.0);
        assert_eq!(layout.columns, 5);
        let items = home_items(&["Nyawit Music".to_string(), "Game".to_string()]);
        assert_eq!(items.len(), HOME_APP_INDICES.len() + 2);
        // Every AOSP app is still there, in display order keyed by its
        // registry index, before the installed APKs.
        for (pos, &idx) in HOME_APP_INDICES.iter().enumerate() {
            assert_eq!(items[pos].label, BUILTIN_HOME_APPS[idx].label);
            assert_eq!(items[pos].kind, HomeItemKind::Builtin);
            assert_eq!(items[pos].source_index, idx);
        }
        assert_eq!(
            items[HOME_APP_INDICES.len()].kind,
            HomeItemKind::Installed
        );
        // Non-app routes and non-AOSP entries never appear as icons:
        // they are surfaces inside a parent app, not apps.
        for label in ["Notes", "About", "Weather", "Alarms", "All Apps"] {
            assert!(
                !items.iter().any(|i| i.label == label),
                "{label} must not be a home icon"
            );
        }
        assert_eq!(home_page_count(&layout, items.len()), 1);
    }

    #[test]
    fn small_screens_page_instead_of_dropping_items() {
        let layout = HomeLayout::compute(360.0, 480.0);
        let items = home_items(&["Game".to_string()]);
        assert!(home_page_count(&layout, items.len()) >= 2);
        // Out-of-range pages clamp to the last page, whose slice still
        // contains the installed app.
        let (page, offset) = clamp_home_page(&layout, items.len(), 99);
        assert_eq!(page, home_page_count(&layout, items.len()) - 1);
        assert!(items[offset..]
            .iter()
            .any(|i| i.kind == HomeItemKind::Installed));
        let (page, offset) = clamp_home_page(&layout, items.len(), 0);
        assert_eq!((page, offset), (0, 0));
    }
}
