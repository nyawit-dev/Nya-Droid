//! Home-screen layout: one dense, reasonable icon grid shared by drawing
//! and hit-testing, plus the merged built-in + installed app list.
//!
//! This module is the single source of truth for home geometry so the
//! renderer and the tap handler can never drift apart (the old code kept
//! a 3-column grid, a separate built-in grid, and a third hit-test copy,
//! and built-in icons vanished as soon as any APK was installed).
//!
//! Rules encoded here:
//! - Portrait phones get 4-5 columns, tablets/landscape 6-7: dense like a
//!   real launcher, never a sparse 3-column field.
//! - Built-in apps are always present; installed APKs are appended after
//!   them. Installing an app can never remove a built-in icon.
//! - The grid area sits between the glance widget and the search pill +
//!   dock, and only fully visible rows are drawn or tappable.

use super::skin::{mix_argb, with_alpha, AndroidSkin};
use super::Framebuffer;

/// Whether a home-screen entry ships with the system or was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeItemKind {
    Builtin,
    Installed,
}

/// One home-screen entry. `source_index` is the index into the caller's
/// built-in table or installed-app list, so taps map back unambiguously.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeItem {
    pub label: String,
    pub kind: HomeItemKind,
    pub source_index: usize,
}

/// Merge built-in and installed labels into the home-screen order.
///
/// Built-ins always come first and are never dropped, however many APKs
/// are installed. Installed entries follow in install order; exact
/// duplicate installed labels (same label installed twice) collapse to
/// the first occurrence, but an installed app that merely shares a label
/// with a built-in is kept — it is a different app.
pub fn merge_home_items(builtin: &[&str], installed: &[&str]) -> Vec<HomeItem> {
    let mut items: Vec<HomeItem> = builtin
        .iter()
        .enumerate()
        .map(|(i, label)| HomeItem {
            label: (*label).to_string(),
            kind: HomeItemKind::Builtin,
            source_index: i,
        })
        .collect();
    for (i, label) in installed.iter().enumerate() {
        let duplicate = items
            .iter()
            .any(|it| it.kind == HomeItemKind::Installed && it.label == *label);
        if !duplicate {
            items.push(HomeItem {
                label: (*label).to_string(),
                kind: HomeItemKind::Installed,
                source_index: i,
            });
        }
    }
    items
}

/// Axis-aligned rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HomeRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl HomeRect {
    pub fn center_x(&self) -> f32 {
        self.x + self.w * 0.5
    }

    pub fn center_y(&self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// Column count for a screen of `width` logical pixels.
///
/// Breakpoints mirror real launchers: small phones 4, normal phones 5,
/// large/tablet portrait 6, tablet/landscape 7.
pub fn home_columns(width: f32) -> u32 {
    if width < 380.0 {
        4
    } else if width < 560.0 {
        5
    } else if width < 760.0 {
        6
    } else {
        7
    }
}

/// Geometry of the whole home screen for one screen size.
///
/// Compute once per frame size, then draw and hit-test from the same
/// value. `grid_top` is below the status bar + glance widget;
/// `search` and `dock` are pinned to the bottom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HomeLayout {
    pub width: f32,
    pub height: f32,
    pub columns: u32,
    pub cell_w: f32,
    pub row_h: f32,
    pub icon_radius: f32,
    pub grid_top: f32,
    /// Rows that fully fit above the search pill.
    pub visible_rows: u32,
    pub search: HomeRect,
    pub dock: HomeRect,
    pub dock_slots: u32,
}

/// Height reserved for the status bar inside the guest screen.
pub const HOME_STATUS_BAR_H: f32 = 28.0;
/// Height of the glance widget block under the status bar.
pub const HOME_WIDGET_H: f32 = 64.0;
/// Dock height including its label row.
pub const HOME_DOCK_H: f32 = 72.0;
/// Search pill height.
pub const HOME_SEARCH_H: f32 = 40.0;
/// Side margin for search pill and dock.
pub const HOME_MARGIN: f32 = 14.0;

impl HomeLayout {
    pub fn compute(width: f32, height: f32) -> Self {
        let width = width.max(120.0);
        let height = height.max(240.0);
        let columns = home_columns(width);
        let cell_w = width / columns as f32;
        // Icon scales with the cell but stays in a sane launcher range.
        let icon_radius = (cell_w * 0.32).clamp(20.0, 30.0);
        // Icon + label + breathing room; tighter than the old 118px cell.
        let row_h = icon_radius * 2.0 + 34.0;

        let dock = HomeRect {
            x: HOME_MARGIN,
            y: height - HOME_DOCK_H - 12.0,
            w: width - HOME_MARGIN * 2.0,
            h: HOME_DOCK_H - 8.0,
        };
        let search = HomeRect {
            x: HOME_MARGIN,
            y: dock.y - HOME_SEARCH_H - 10.0,
            w: width - HOME_MARGIN * 2.0,
            h: HOME_SEARCH_H,
        };
        let grid_top = HOME_STATUS_BAR_H + HOME_WIDGET_H;
        let grid_bottom = search.y - 8.0;
        let visible_rows = (((grid_bottom - grid_top) / row_h).floor() as i32).max(0) as u32;

        Self {
            width,
            height,
            columns,
            cell_w,
            row_h,
            icon_radius,
            grid_top,
            visible_rows,
            search,
            dock,
            dock_slots: 4,
        }
    }

    /// How many grid items are visible (the rest belong in the drawer).
    pub fn visible_capacity(&self) -> usize {
        (self.columns * self.visible_rows) as usize
    }

    /// Center of the icon for grid `index`, or `None` when it falls
    /// outside the visible rows.
    pub fn cell_center(&self, index: usize) -> Option<(f32, f32)> {
        if index >= self.visible_capacity() {
            return None;
        }
        let col = (index as u32 % self.columns) as f32;
        let row = (index as u32 / self.columns) as f32;
        Some((
            col * self.cell_w + self.cell_w * 0.5,
            self.grid_top + row * self.row_h + self.icon_radius + 4.0,
        ))
    }

    /// Label baseline under the icon for grid `index`.
    pub fn label_baseline(&self, index: usize) -> Option<f32> {
        self.cell_center(index)
            .map(|(_, cy)| cy + self.icon_radius + 16.0)
    }

    /// Grid index at point (`x`, `y`), using exactly the drawn geometry.
    /// Points in the widget, search pill, dock, or below the last
    /// visible row return `None`.
    pub fn hit_test(&self, x: f32, y: f32, item_count: usize) -> Option<usize> {
        if x < 0.0 || x >= self.width || y < self.grid_top {
            return None;
        }
        let col = (x / self.cell_w) as u32;
        let row = ((y - self.grid_top) / self.row_h) as u32;
        if col >= self.columns || row >= self.visible_rows {
            return None;
        }
        let index = (row * self.columns + col) as usize;
        (index < item_count).then_some(index)
    }

    /// Center of dock slot `slot` (icon center, label sits below it).
    pub fn dock_slot_center(&self, slot: u32) -> Option<(f32, f32)> {
        if slot >= self.dock_slots {
            return None;
        }
        let slot_w = self.dock.w / self.dock_slots as f32;
        Some((
            self.dock.x + (slot as f32 + 0.5) * slot_w,
            self.dock.y + 26.0,
        ))
    }

    /// Dock slot at point (`x`, `y`), if any.
    pub fn dock_hit(&self, x: f32, y: f32) -> Option<u32> {
        if !self.dock.contains(x, y) {
            return None;
        }
        let slot_w = self.dock.w / self.dock_slots as f32;
        let slot = ((x - self.dock.x) / slot_w) as u32;
        (slot < self.dock_slots).then_some(slot)
    }
}

/// Label color that stays readable on the wallpaper for each theme.
pub fn home_label_color(dark: bool) -> u32 {
    if dark {
        0xFFFF_FFFF
    } else {
        0xFF0F_172A
    }
}

/// Soft shadow color drawn one pixel under labels (opposite of the text).
pub fn home_label_shadow(dark: bool) -> u32 {
    if dark {
        0x6600_0000
    } else {
        0x66FF_FFFF
    }
}

/// Truncate `label` with an ellipsis so it fits `max_width` at `size_px`.
pub fn truncate_label(fb: &Framebuffer, label: &str, size_px: f32, max_width: f32) -> String {
    if fb.measure_text(label, size_px) <= max_width {
        return label.to_string();
    }
    let mut out = String::new();
    for ch in label.chars() {
        let candidate = format!("{out}{ch}…");
        if fb.measure_text(&candidate, size_px) > max_width {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        "…".to_string()
    } else {
        out.push('…');
        out
    }
}

/// Draw the visible grid: for each item, `draw_icon` paints the icon
/// inside the circle at (`cx`, `cy`, `radius`); the label is drawn here
/// so truncation, color, and shadow are consistent for built-in and
/// installed apps alike. Returns how many items were drawn.
pub fn draw_home_grid<F>(
    fb: &mut Framebuffer,
    layout: &HomeLayout,
    items: &[HomeItem],
    dark: bool,
    mut draw_icon: F,
) -> usize
where
    F: FnMut(&mut Framebuffer, &HomeItem, f32, f32, f32),
{
    let label_color = home_label_color(dark);
    let shadow = home_label_shadow(dark);
    let mut drawn = 0;
    for (index, item) in items.iter().enumerate() {
        let Some((cx, cy)) = layout.cell_center(index) else {
            break;
        };
        // Soft contact shadow, then the caller's icon on top.
        fb.fill_circle(cx, cy + 2.0, layout.icon_radius, 0x2E00_0000);
        draw_icon(fb, item, cx, cy, layout.icon_radius);
        let baseline = cy + layout.icon_radius + 16.0;
        let shown = truncate_label(fb, &item.label, 11.0, layout.cell_w - 8.0);
        let tw = fb.measure_text(&shown, 11.0);
        fb.draw_text(&shown, cx - tw * 0.5, baseline + 1.0, 11.0, shadow);
        fb.draw_text(&shown, cx - tw * 0.5, baseline, 11.0, label_color);
        drawn += 1;
    }
    drawn
}

/// Draw the search pill and dock backing in the era skin's language.
///
/// The search pill is a tonal container: `skin.accent_soft` darkened
/// on dark wallpapers, lightened on light ones, with the era corner
/// radius (`skin.tile_radius`, clamped to a pill) and an accent
/// magnifier. The dock gets a glass backing only when
/// `skin.dock_glass` (Android 12+); on Android 11 the dock icons
/// float directly on the wallpaper with no container. Icons/labels
/// for dock slots are the caller's, positioned via
/// [`HomeLayout::dock_slot_center`].
pub fn draw_search_and_dock(
    fb: &mut Framebuffer,
    layout: &HomeLayout,
    dark: bool,
    query: &str,
    skin: &AndroidSkin,
) {
    if skin.api == 33 || skin.api == 36 {
        // Clean pure-white search pill with magnifier + mic + lens icons
        // and bare wallpaper dock matching Reference Image 2.
        let s = layout.search;
        let r = s.h * 0.5;
        let ink = 0xFF14_231B;
        let muted = 0xFF4B_5F53;
        fb.fill_round_rect_alpha(s.x, s.y + 2.0, s.w, s.h, r, 0x2600_0000);
        fb.fill_round_rect_alpha(s.x, s.y, s.w, s.h, r, 0xF5FF_FFFF);
        let (mx, my) = (s.x + 20.0, s.center_y());
        fb.stroke_circle(mx - 1.0, my - 1.0, 4.8, 1.5, ink);
        fb.draw_line(mx + 2.6, my + 2.6, mx + 6.2, my + 6.2, 1.5, ink);
        let text = if query.is_empty() {
            "Cari di perangkat..."
        } else {
            query
        };
        let color = if query.is_empty() { muted } else { ink };
        fb.draw_text(text, s.x + 36.0, s.center_y() + 4.2, 12.0, color);
        // Mic icon (right)
        let mic_x = s.x + s.w - 40.0;
        let mic_y = s.center_y();
        fb.stroke_round_rect(mic_x - 2.6, mic_y - 6.0, 5.2, 8.2, 2.5, 1.3, ink);
        fb.draw_line(mic_x, mic_y + 4.2, mic_x, mic_y + 6.8, 1.3, ink);
        fb.draw_line(mic_x - 2.8, mic_y + 6.8, mic_x + 2.8, mic_y + 6.8, 1.2, ink);
        // Lens/camera icon (far right)
        let cam_x = s.x + s.w - 19.0;
        fb.stroke_round_rect(cam_x - 5.8, mic_y - 4.2, 11.6, 8.4, 2.0, 1.3, ink);
        fb.stroke_circle(cam_x, mic_y, 2.0, 1.2, ink);
        return;
    }
    let fg = home_label_color(dark);
    let muted = if dark { 0xB3FF_FFFF } else { 0x990F_172A };
    // Tonal container derived from the era accent_soft, kept readable
    // against the label color in both themes.
    let pill_fill = if dark {
        with_alpha(mix_argb(skin.accent_soft, 0xFF00_0000, 0.62), 0xE6)
    } else {
        with_alpha(mix_argb(skin.accent_soft, 0xFFFF_FFFF, 0.30), 0xF2)
    };
    let pill_border = with_alpha(skin.accent, if dark { 0x66 } else { 0x4D });
    let magnifier = if dark {
        mix_argb(skin.accent, 0xFFFF_FFFF, 0.35)
    } else {
        skin.accent
    };

    let s = layout.search;
    let pill_radius = skin.tile_radius.clamp(10.0, s.h * 0.5);
    if !skin.dock_glass {
        // Android 11 search bar floats with a soft drop shadow.
        fb.fill_round_rect_alpha(s.x, s.y + 3.0, s.w, s.h, pill_radius, 0x3300_0000);
    }
    fb.fill_round_rect_alpha(s.x, s.y, s.w, s.h, pill_radius, pill_fill);
    fb.stroke_round_rect(s.x, s.y, s.w, s.h, pill_radius, 0.9, pill_border);
    // Magnifier glyph in the era accent.
    let (mx, my) = (s.x + 22.0, s.center_y());
    fb.stroke_circle(mx, my, 6.0, 1.8, magnifier);
    fb.draw_line(mx + 4.5, my + 4.5, mx + 9.0, my + 9.0, 1.8, magnifier);
    let text = if query.is_empty() {
        "Search apps"
    } else {
        query
    };
    let color = if query.is_empty() { muted } else { fg };
    fb.draw_text(text, s.x + 40.0, s.center_y() + 4.5, 12.5, color);

    if !skin.dock_glass {
        // Android 11: no dock container at all.
        return;
    }
    let d = layout.dock;
    let dock_radius = (skin.tile_radius + 4.0).clamp(16.0, 28.0);
    let dock_glass = if dark {
        with_alpha(mix_argb(skin.accent_soft, 0xFF00_0000, 0.72), 0x66)
    } else {
        with_alpha(mix_argb(skin.accent_soft, 0xFFFF_FFFF, 0.55), 0xB3)
    };
    let dock_border = if dark { 0x44FF_FFFF } else { 0x400F_172A };
    fb.fill_round_rect_alpha(d.x, d.y, d.w, d.h, dock_radius, dock_glass);
    fb.stroke_round_rect(d.x, d.y, d.w, d.h, dock_radius, 0.9, dock_border);
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILTIN: [&str; 7] = [
        "Clock", "Calc", "Notes", "Gallery", "Phone", "Messages", "Browser",
    ];

    #[test]
    fn columns_are_dense_not_three() {
        assert_eq!(home_columns(360.0), 4);
        assert_eq!(home_columns(412.0), 5);
        assert_eq!(home_columns(428.0), 5);
        assert_eq!(home_columns(800.0), 7);
        assert_eq!(home_columns(915.0), 7); // landscape phone
        assert!(home_columns(412.0) > 3);
    }

    #[test]
    fn builtins_survive_installed_apks() {
        let items = merge_home_items(&BUILTIN, &["My Game", "Chat"]);
        assert_eq!(items.len(), 9);
        for (i, label) in BUILTIN.iter().enumerate() {
            assert_eq!(items[i].label, *label);
            assert_eq!(items[i].kind, HomeItemKind::Builtin);
            assert_eq!(items[i].source_index, i);
        }
        assert_eq!(items[7].kind, HomeItemKind::Installed);
        assert_eq!(items[7].source_index, 0);
        assert_eq!(items[8].label, "Chat");
    }

    #[test]
    fn merge_without_installed_is_builtins_only() {
        let items = merge_home_items(&BUILTIN, &[]);
        assert_eq!(items.len(), BUILTIN.len());
        assert!(items.iter().all(|i| i.kind == HomeItemKind::Builtin));
    }

    #[test]
    fn duplicate_installed_collapses_but_builtin_namesake_stays() {
        let items = merge_home_items(&BUILTIN, &["Clock", "Game", "Game"]);
        // Built-in Clock + installed Clock + one Game.
        assert_eq!(items.len(), BUILTIN.len() + 2);
        assert_eq!(items[BUILTIN.len()].label, "Clock");
        assert_eq!(items[BUILTIN.len()].kind, HomeItemKind::Installed);
    }

    #[test]
    fn phone_grid_is_full_and_fits_above_dock() {
        // Pixel 7 logical size.
        let layout = HomeLayout::compute(412.0, 915.0);
        assert_eq!(layout.columns, 5);
        assert!(layout.visible_rows >= 6, "rows={}", layout.visible_rows);
        assert!(layout.visible_capacity() >= 30);
        // Last visible cell + label stays above the search pill.
        let last = layout.visible_capacity() - 1;
        let (_, cy) = layout.cell_center(last).unwrap();
        assert!(cy + layout.icon_radius + 20.0 <= layout.search.y);
        // Dock/search pinned inside the screen.
        assert!(layout.dock.y + layout.dock.h <= 915.0);
        assert!(layout.search.y + layout.search.h <= layout.dock.y);
    }

    #[test]
    fn small_phone_still_dense() {
        let layout = HomeLayout::compute(360.0, 640.0);
        assert_eq!(layout.columns, 4);
        assert!(layout.visible_rows >= 4);
        assert!(layout.visible_capacity() >= 16);
    }

    #[test]
    fn hit_test_matches_drawn_cells() {
        let layout = HomeLayout::compute(412.0, 915.0);
        let items = merge_home_items(&BUILTIN, &["Game"]);
        for (index, _) in items.iter().enumerate() {
            let (cx, cy) = layout.cell_center(index).unwrap();
            assert_eq!(layout.hit_test(cx, cy, items.len()), Some(index));
        }
        // Widget area, search pill, and dock are not grid cells.
        assert_eq!(layout.hit_test(200.0, 40.0, items.len()), None);
        assert_eq!(
            layout.hit_test(
                layout.search.center_x(),
                layout.search.center_y(),
                items.len()
            ),
            None
        );
        assert_eq!(
            layout.hit_test(layout.dock.center_x(), layout.dock.center_y(), items.len()),
            None
        );
        // Beyond the item count is empty space, not a phantom app.
        let (cx, cy) = layout.cell_center(20).unwrap();
        assert_eq!(layout.hit_test(cx, cy, items.len()), None);
    }

    #[test]
    fn dock_slots_hit_test() {
        let layout = HomeLayout::compute(412.0, 915.0);
        for slot in 0..4 {
            let (cx, cy) = layout.dock_slot_center(slot).unwrap();
            assert_eq!(layout.dock_hit(cx, cy), Some(slot));
        }
        assert_eq!(layout.dock_slot_center(4), None);
        assert_eq!(layout.dock_hit(200.0, 100.0), None);
    }

    #[test]
    fn draw_grid_paints_every_visible_item() {
        let layout = HomeLayout::compute(412.0, 915.0);
        let mut labels: Vec<&str> = BUILTIN.to_vec();
        labels.extend(["Game", "Chat", "Bank"]);
        let items = merge_home_items(&labels[..7], &labels[7..]);
        let mut fb = Framebuffer::new(412, 915, 0xFF10_1826);
        let drawn = draw_home_grid(&mut fb, &layout, &items, true, |fb, _item, cx, cy, r| {
            fb.fill_circle(cx, cy, r, 0xFF63_66F1);
        });
        assert_eq!(drawn, items.len());
        // First and last icon centers carry the icon color.
        let (x0, y0) = layout.cell_center(0).unwrap();
        assert_eq!(fb.get_pixel(x0 as i32, y0 as i32), 0xFF63_66F1);
        let (x1, y1) = layout.cell_center(items.len() - 1).unwrap();
        assert_eq!(fb.get_pixel(x1 as i32, y1 as i32), 0xFF63_66F1);
    }

    #[test]
    fn label_colors_contrast_with_wallpapers() {
        // Dark theme: white text; light theme: near-black text.
        assert_eq!(home_label_color(true), 0xFFFF_FFFF);
        assert_eq!(home_label_color(false), 0xFF0F_172A);
    }

    #[test]
    fn dock_glass_only_from_android_12() {
        let layout = HomeLayout::compute(412.0, 915.0);
        let render = |api: u32| {
            let mut fb = Framebuffer::new(412, 915, 0xFF10_1826);
            draw_search_and_dock(&mut fb, &layout, true, "", &AndroidSkin::for_api(api));
            fb
        };
        let dock_center = (layout.dock.center_x() as i32, layout.dock.center_y() as i32);
        // Android 11: dock area stays bare wallpaper.
        let fb11 = render(30);
        assert_eq!(fb11.get_pixel(dock_center.0, dock_center.1), 0xFF10_1826);
        // Android 12+: glass backing paints the dock area.
        let fb12 = render(31);
        assert_ne!(fb12.get_pixel(dock_center.0, dock_center.1), 0xFF10_1826);
        // Search pill is painted in both eras, with different colors.
        let search_center = (
            layout.search.center_x() as i32,
            layout.search.center_y() as i32,
        );
        assert_ne!(
            fb11.get_pixel(search_center.0, search_center.1),
            0xFF10_1826
        );
        assert_ne!(
            fb11.get_pixel(search_center.0, search_center.1),
            fb12.get_pixel(search_center.0, search_center.1)
        );
    }

    #[test]
    fn truncate_long_labels() {
        let fb = Framebuffer::new(412, 100, 0xFF00_0000);
        let shown = truncate_label(&fb, "A Very Long Application Name", 11.0, 74.0);
        assert!(shown.ends_with('…'));
        assert!(fb.measure_text(&shown, 11.0) <= 74.0);
        assert_eq!(truncate_label(&fb, "Clock", 11.0, 74.0), "Clock");
    }
}
