//! Simulator window chrome: ONE slim layer around the guest screen.
//!
//! The audit found double chrome (a toolbar strip plus pill buttons plus
//! a second bezel ring), a thick flat bezel, text-pill toolbar buttons,
//! two punch-hole cameras (one drawn by the guest status bar, one by the
//! host), a coarse status bar, and light-theme menus with dark-theme text
//! hardcoded on a light panel. This module is the single source of truth
//! that fixes all of that:
//!
//! - [`ChromeLayout`]: one 36px toolbar strip, a proportional bezel
//!   (thickness scales with screen width, clamped 6-12px), screen and
//!   bezel rectangles, and exactly one punch-hole position.
//! - [`ChromePalette`]: dark and light palettes whose text/background
//!   pairs are contrast-tested (WCAG ratio >= 4.5) in both themes, so
//!   menus stay readable in the light theme.
//! - Icon-only toolbar buttons (no text pills), a single bezel ring with
//!   a hairline highlight, one punch-hole camera, a tidy status bar, and
//!   menu rows drawn from the palette — never hardcoded colors.
//!
//! Ownership rule for the camera cutout: the host chrome draws it once
//! via [`draw_punch_hole`]; the guest status bar must then be drawn with
//! `draw_cutout = false` (see [`draw_status_bar`]). Never both.

use super::home::HomeRect;
use super::skin::{with_alpha, AndroidSkin};
use super::Framebuffer;

/// Rectangle alias shared with the home layout.
pub type ChromeRect = HomeRect;

// ---------------------------------------------------------------------------
// Theme palette (contrast-tested)
// ---------------------------------------------------------------------------

/// Host window theme. Independent of the guest's dark mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChromeTheme {
    #[default]
    Dark,
    Light,
}

impl ChromeTheme {
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn palette(self) -> ChromePalette {
        match self {
            Self::Dark => ChromePalette {
                // JetBrains New UI / Android Studio neutral charcoal tokens
                desk_top: 0xFF1E_1F22,
                desk_bottom: 0xFF19_1A1D,
                toolbar: 0xFF2B_2D30,
                toolbar_border: 0xFF39_3B40,
                panel: 0xFF2B_2D30,
                panel_border: 0xFF39_3B40,
                text_primary: 0xFFDF_E1E5,
                text_secondary: 0xFFA6_ABB3,
                accent: 0xFF2E_65D6,
                accent_text: 0xFFFF_FFFF,
                button_hover: 0xFF35_373B,
                button_active: 0xFF2E_436E,
                bezel: 0xFF11_1318,
                bezel_highlight: 0x4DFF_FFFF,
                shadow: 0x5900_0000,
            },
            Self::Light => ChromePalette {
                // Exact Sage / Forest / Pure White palette from user reference images.
                desk_top: 0xFFFF_FFFF,
                desk_bottom: 0xFFFF_FFFF,
                toolbar: 0xFFFF_FFFF,
                toolbar_border: 0xFFD5_E2DA,
                panel: 0xFFFF_FFFF,
                panel_border: 0xFFC9_DBD0,
                text_primary: 0xFF14_231B,
                text_secondary: 0xFF4B_5F53,
                accent: 0xFF0B_5D38,
                accent_text: 0xFFFF_FFFF,
                button_hover: 0xFFE8_F1EB,
                button_active: 0xFF0B_5D38,
                bezel: 0xFF26_2E29,
                bezel_highlight: 0x1CFF_FFFF,
                shadow: 0x1E0F_1D15,
            },
        }
    }
}

/// Colors for one chrome theme. All values `0xAARRGGBB`; text colors are
/// opaque and contrast-tested against toolbar/panel/desk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChromePalette {
    pub desk_top: u32,
    pub desk_bottom: u32,
    pub toolbar: u32,
    pub toolbar_border: u32,
    pub panel: u32,
    pub panel_border: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
    pub accent: u32,
    pub accent_text: u32,
    pub button_hover: u32,
    pub button_active: u32,
    pub bezel: u32,
    pub bezel_highlight: u32,
    pub shadow: u32,
}

/// WCAG contrast ratio between two opaque `0xAARRGGBB` colors (1.0-21.0).
pub fn contrast_ratio(a: u32, b: u32) -> f32 {
    fn luminance(color: u32) -> f32 {
        let channel = |shift: u32| {
            let c = ((color >> shift) & 0xff) as f32 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

// ---------------------------------------------------------------------------
// Layout: one toolbar strip + proportional bezel + one punch-hole
// ---------------------------------------------------------------------------

/// Height of the single toolbar strip.
pub const TOOLBAR_H: f32 = 36.0;
/// Desk margin kept around the bezel inside the window.
pub const DESK_MARGIN: f32 = 12.0;
/// Width of the floating Android Emulator side control rail.
pub const SIDE_RAIL_W: f32 = 38.0;

/// Floating side-rail emulator hardware/navigation actions (Android Emulator style).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideAction {
    Power,
    VolumeUp,
    VolumeDown,
    Rotate,
    Screenshot,
    Back,
    Home,
    Recents,
}

impl SideAction {
    pub const ALL: [SideAction; 8] = [
        SideAction::Power,
        SideAction::VolumeUp,
        SideAction::VolumeDown,
        SideAction::Rotate,
        SideAction::Screenshot,
        SideAction::Back,
        SideAction::Home,
        SideAction::Recents,
    ];
}

/// Bezel thickness proportional to screen width: slim on phones,
/// slightly sturdier on tablets, never the old flat 16px slab.
pub fn bezel_thickness(screen_w: f32) -> f32 {
    (screen_w * 0.028).clamp(6.0, 12.0)
}

/// Screen corner radius proportional to screen width. Sized like a
/// modern phone slab (Pixel/iPhone class) rather than a small tablet
/// radius, so the framed device reads as a handset at a glance.
pub fn screen_corner_radius(screen_w: f32) -> f32 {
    (screen_w * 0.085).clamp(16.0, 40.0)
}

/// Punch-hole radius proportional to screen width — single source of truth
/// shared by host bezel chrome and guest status bar (bezel-off/headless) so
/// the camera cutout keeps identical proportions at every zoom & device size.
pub fn punch_hole_radius(screen_w: f32) -> f32 {
    (screen_w * 0.0195).clamp(4.5, 9.0)
}

/// Vertical center of the punch-hole camera inside a guest screen box
/// `(screen_y, screen_w)` displaying a `dev_w`-logical-pixel guest. Matches
/// the exact center line of the guest status bar at any zoom factor.
pub fn punch_hole_center_y(screen_y: f32, screen_w: f32, dev_w: f32) -> f32 {
    let scale = screen_w / dev_w.max(1.0);
    screen_y + STATUS_BAR_H * 0.5 * scale
}

/// Toolbar actions, drawn as icons (tooltips carry the words).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarAction {
    Home,
    Rotate,
    Zoom,
    Theme,
    Bezel,
    Screenshot,
}

impl ToolbarAction {
    pub const ALL: [ToolbarAction; 6] = [
        ToolbarAction::Home,
        ToolbarAction::Rotate,
        ToolbarAction::Zoom,
        ToolbarAction::Theme,
        ToolbarAction::Bezel,
        ToolbarAction::Screenshot,
    ];

    /// Tooltip / accessibility label (not drawn as a pill).
    pub fn label(self) -> &'static str {
        match self {
            ToolbarAction::Home => "Home",
            ToolbarAction::Rotate => "Rotate",
            ToolbarAction::Zoom => "Zoom",
            ToolbarAction::Theme => "Theme",
            ToolbarAction::Bezel => "Bezel",
            ToolbarAction::Screenshot => "Screenshot",
        }
    }
}

/// Full window geometry for one device size. Compute per resize; draw
/// and hit-test from the same value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChromeLayout {
    pub win_w: f32,
    pub win_h: f32,
    /// The single toolbar strip (full width, [`TOOLBAR_H`] tall).
    pub toolbar: ChromeRect,
    /// Outer bezel ring rectangle (equals `screen` when bezel is off).
    pub bezel: ChromeRect,
    /// Guest screen rectangle inside the bezel.
    pub screen: ChromeRect,
    pub bezel_thickness: f32,
    pub screen_radius: f32,
    pub bezel_radius: f32,
    /// The one and only punch-hole camera: center + radius, in window
    /// coordinates. `None` for landscape/tablet or bezel-off layouts
    /// where the guest owns the cutout.
    pub punch_hole: Option<(f32, f32, f32)>,
}

impl ChromeLayout {
    /// Fit a `dev_w`x`dev_h` guest screen into a `win_w`x`win_h` window
    /// under the toolbar, with or without the bezel ring.
    pub fn compute(win_w: f32, win_h: f32, dev_w: f32, dev_h: f32, show_bezel: bool) -> Self {
        let win_w = win_w.max(160.0);
        let win_h = win_h.max(TOOLBAR_H + 160.0);
        let dev_w = dev_w.max(1.0);
        let dev_h = dev_h.max(1.0);

        // First pass without bezel to size the screen, then reserve the
        // proportional bezel + desk margin around it.
        let avail_w = (win_w - DESK_MARGIN * 2.0).max(80.0);
        let avail_h = (win_h - TOOLBAR_H - DESK_MARGIN * 2.0).max(80.0);
        let aspect = dev_w / dev_h;
        let (mut screen_w, mut screen_h) = if avail_w / avail_h > aspect {
            (avail_h * aspect, avail_h)
        } else {
            (avail_w, avail_w / aspect)
        };
        let thickness = if show_bezel {
            bezel_thickness(screen_w)
        } else {
            0.0
        };
        if show_bezel {
            // Shrink the screen so bezel + screen fit the same box.
            let fit = ((avail_w - thickness * 2.0) / screen_w)
                .min((avail_h - thickness * 2.0) / screen_h)
                .clamp(0.1, 1.0);
            screen_w *= fit;
            screen_h *= fit;
        }

        let total_w = screen_w + thickness * 2.0;
        let total_h = screen_h + thickness * 2.0;
        let bezel_x = (win_w - total_w) * 0.5;
        let bezel_y = TOOLBAR_H + (win_h - TOOLBAR_H - total_h) * 0.5;
        let bezel = ChromeRect {
            x: bezel_x,
            y: bezel_y,
            w: total_w,
            h: total_h,
        };
        let screen = ChromeRect {
            x: bezel_x + thickness,
            y: bezel_y + thickness,
            w: screen_w,
            h: screen_h,
        };
        let screen_radius = if show_bezel {
            screen_corner_radius(screen_w)
        } else {
            0.0
        };
        // One punch-hole, host-owned, portrait only. Sized and vertically
        // aligned to the exact scaled center of the guest status bar.
        let punch_hole = if show_bezel && screen_h > screen_w {
            Some((
                screen.center_x(),
                punch_hole_center_y(screen.y, screen_w, dev_w),
                punch_hole_radius(screen_w),
            ))
        } else {
            None
        };

        Self {
            win_w,
            win_h,
            toolbar: ChromeRect {
                x: 0.0,
                y: 0.0,
                w: win_w,
                h: TOOLBAR_H,
            },
            bezel,
            screen,
            bezel_thickness: thickness,
            screen_radius,
            bezel_radius: screen_radius + thickness,
            punch_hole,
        }
    }

    /// Window size that shows the device at `zoom` with this chrome.
    pub fn window_size_for(dev_w: f32, dev_h: f32, zoom: f32, show_bezel: bool) -> (f32, f32) {
        let screen_w = (dev_w * zoom).max(160.0);
        let screen_h = (dev_h * zoom).max(200.0);
        let thickness = if show_bezel {
            bezel_thickness(screen_w)
        } else {
            0.0
        };
        (
            (screen_w + (thickness + DESK_MARGIN) * 2.0).max(400.0),
            TOOLBAR_H + screen_h + (thickness + DESK_MARGIN) * 2.0,
        )
    }

    /// Window size with extra desk margin reserved for the floating emulator
    /// side rail beside the device bezel.
    pub fn window_size_with_rail(dev_w: f32, dev_h: f32, zoom: f32, show_bezel: bool) -> (f32, f32) {
        let (w, h) = Self::window_size_for(dev_w, dev_h, zoom, show_bezel);
        // Double the extra width so centered bezel keeps symmetric room for the rail.
        (w + (SIDE_RAIL_W + 20.0) * 2.0, h)
    }

    /// Floating side-rail panel rectangle beside the bezel, or `None` when
    /// the window lacks room so the rail never overlaps the guest screen.
    pub fn side_rail_rect(&self) -> Option<ChromeRect> {
        let bezel_right = self.bezel.x + self.bezel.w;
        let room = self.win_w - bezel_right;
        if room < SIDE_RAIL_W + 14.0 {
            return None;
        }
        let btn_h = 30.0;
        let gap = 4.0;
        let pad = 6.0;
        let sep_extra = 8.0; // separator between hardware keys & nav keys
        let rail_h = pad * 2.0
            + SideAction::ALL.len() as f32 * btn_h
            + (SideAction::ALL.len() - 1) as f32 * gap
            + sep_extra;
        let rail_x = (bezel_right + 12.0).min(self.win_w - SIDE_RAIL_W - 8.0);
        let rail_y = (self.bezel.y + (self.bezel.h - rail_h) * 0.5)
            .max(TOOLBAR_H + 8.0)
            .min((self.win_h - rail_h - 8.0).max(TOOLBAR_H + 8.0));
        Some(ChromeRect {
            x: rail_x,
            y: rail_y,
            w: SIDE_RAIL_W,
            h: rail_h,
        })
    }

    /// Button rectangle for `action` inside the floating side rail.
    pub fn side_rail_button(&self, action: SideAction) -> Option<ChromeRect> {
        let rail = self.side_rail_rect()?;
        let idx = SideAction::ALL.iter().position(|a| *a == action)?;
        let sep_extra = if idx >= 5 { 8.0 } else { 0.0 };
        Some(ChromeRect {
            x: rail.x + 4.0,
            y: rail.y + 6.0 + idx as f32 * 34.0 + sep_extra,
            w: rail.w - 8.0,
            h: 30.0,
        })
    }

    /// Side-rail action at window point `(x, y)`, if any.
    pub fn side_rail_hit(&self, x: f32, y: f32) -> Option<SideAction> {
        SideAction::ALL.into_iter().find(|action| {
            self.side_rail_button(*action)
                .is_some_and(|r| r.contains(x, y))
        })
    }

    /// Icon-button rectangle for `action` in the toolbar (right-aligned
    /// cluster, 30x26 buttons with 2px gaps — icons, not text pills).
    pub fn toolbar_button(&self, action: ToolbarAction) -> ChromeRect {
        let index = ToolbarAction::ALL
            .iter()
            .position(|a| *a == action)
            .unwrap_or(0) as f32;
        let (bw, bh, gap) = (30.0, 26.0, 2.0);
        let cluster_w =
            ToolbarAction::ALL.len() as f32 * bw + (ToolbarAction::ALL.len() - 1) as f32 * gap;
        ChromeRect {
            x: self.win_w - 8.0 - cluster_w + index * (bw + gap),
            y: (TOOLBAR_H - bh) * 0.5,
            w: bw,
            h: bh,
        }
    }

    /// Toolbar action at point (`x`, `y`), if any.
    pub fn toolbar_hit(&self, x: f32, y: f32) -> Option<ToolbarAction> {
        ToolbarAction::ALL
            .into_iter()
            .find(|action| self.toolbar_button(*action).contains(x, y))
    }

    /// Map a window point into guest-screen coordinates (0..dev size),
    /// or `None` when the point is on the bezel/desk/toolbar.
    pub fn to_guest(&self, x: f32, y: f32, dev_w: f32, dev_h: f32) -> Option<(f32, f32)> {
        if !self.screen.contains(x, y) {
            return None;
        }
        Some((
            (x - self.screen.x) / self.screen.w * dev_w,
            (y - self.screen.y) / self.screen.h * dev_h,
        ))
    }
}

// ---------------------------------------------------------------------------
// Drawing: desk, toolbar, bezel, punch-hole, menu, status bar
// ---------------------------------------------------------------------------

/// Paint the desk gradient behind everything.
pub fn draw_desk(fb: &mut Framebuffer, theme: ChromeTheme) {
    let p = theme.palette();
    fb.fill_gradient_v(p.desk_top, p.desk_bottom);
}

/// Draw the single toolbar strip: plain title text on the left (no pill),
/// icon buttons on the right. `active` marks toggled-on actions
/// (e.g. Bezel, light Theme); `hover` is the button under the cursor.
pub fn draw_toolbar(
    fb: &mut Framebuffer,
    layout: &ChromeLayout,
    theme: ChromeTheme,
    title: &str,
    active: &[ToolbarAction],
    hover: Option<ToolbarAction>,
) {
    let p = theme.palette();
    let t = layout.toolbar;
    fb.fill_rect(t.x, t.y, t.x + t.w, t.y + t.h, p.toolbar);
    fb.fill_rect(t.x, t.y + t.h - 1.0, t.x + t.w, t.y + t.h, p.toolbar_border);

    // Title as plain text, truncated before the button cluster.
    let cluster_x = layout.toolbar_button(ToolbarAction::ALL[0]).x;
    let max_w = (cluster_x - 20.0).max(40.0);
    let shown = super::home::truncate_label(fb, title, 12.0, max_w);
    fb.draw_text(&shown, 12.0, TOOLBAR_H * 0.5 + 4.5, 12.0, p.text_primary);

    for action in ToolbarAction::ALL {
        let rect = layout.toolbar_button(action);
        let is_active = active.contains(&action);
        if is_active {
            fb.fill_round_rect(rect.x, rect.y, rect.w, rect.h, 7.0, p.button_active);
        } else if hover == Some(action) {
            fb.fill_round_rect(rect.x, rect.y, rect.w, rect.h, 7.0, p.button_hover);
        }
        let fg = if is_active {
            p.accent_text
        } else {
            p.text_primary
        };
        draw_toolbar_icon(fb, action, rect.center_x(), rect.center_y(), fg);
    }
}

/// Vector icon for one toolbar action, centered at (`cx`, `cy`),
/// roughly 16px across. Icons replace the old text pills.
pub fn draw_toolbar_icon(
    fb: &mut Framebuffer,
    action: ToolbarAction,
    cx: f32,
    cy: f32,
    color: u32,
) {
    let s = 1.7; // stroke width
    match action {
        ToolbarAction::Home => {
            // Roof + walls.
            fb.draw_line(cx - 7.0, cy + 1.0, cx, cy - 7.0, s, color);
            fb.draw_line(cx, cy - 7.0, cx + 7.0, cy + 1.0, s, color);
            fb.draw_line(cx - 5.0, cy - 1.0, cx - 5.0, cy + 7.0, s, color);
            fb.draw_line(cx + 5.0, cy - 1.0, cx + 5.0, cy + 7.0, s, color);
            fb.draw_line(cx - 5.0, cy + 7.0, cx + 5.0, cy + 7.0, s, color);
        }
        ToolbarAction::Rotate => {
            // Circular arrow: arc approximated by segments + arrowhead.
            let r = 6.5;
            let mut prev: Option<(f32, f32)> = None;
            for i in 0..=10 {
                let a = -0.4 + (i as f32 / 10.0) * 4.6;
                let pt = (cx + r * a.cos(), cy + r * a.sin());
                if let Some(p) = prev {
                    fb.draw_line(p.0, p.1, pt.0, pt.1, s, color);
                }
                prev = Some(pt);
            }
            let (ax, ay) = (cx + r * (-0.4f32).cos(), cy + r * (-0.4f32).sin());
            fb.draw_line(ax, ay, ax + 4.5, ay - 0.5, s, color);
            fb.draw_line(ax, ay, ax + 0.5, ay - 4.5, s, color);
        }
        ToolbarAction::Zoom => {
            fb.stroke_circle(cx - 1.5, cy - 1.5, 5.5, s, color);
            fb.draw_line(cx + 2.8, cy + 2.8, cx + 7.0, cy + 7.0, s, color);
        }
        ToolbarAction::Theme => {
            // Half-filled circle: light/dark.
            fb.stroke_circle(cx, cy, 6.5, s, color);
            fb.fill_circle(cx, cy, 3.2, color);
        }
        ToolbarAction::Bezel => {
            // Phone outline.
            fb.stroke_round_rect(cx - 4.5, cy - 8.0, 9.0, 16.0, 2.5, s, color);
            fb.fill_circle(cx, cy + 5.0, 1.0, color);
        }
        ToolbarAction::Screenshot => {
            // Camera: body + lens + bump.
            fb.stroke_round_rect(cx - 8.0, cy - 5.0, 16.0, 11.0, 2.5, s, color);
            fb.stroke_circle(cx, cy + 0.5, 3.4, s, color);
            fb.draw_line(cx - 3.0, cy - 5.0, cx - 1.5, cy - 7.5, s, color);
            fb.draw_line(cx - 1.5, cy - 7.5, cx + 2.5, cy - 7.5, s, color);
            fb.draw_line(cx + 2.5, cy - 7.5, cx + 4.0, cy - 5.0, s, color);
        }
    }
}

/// Draw the floating Android Emulator side control rail beside the bezel.
/// Automatically skipped when the window is too narrow to avoid overlap.
pub fn draw_side_rail(
    fb: &mut Framebuffer,
    layout: &ChromeLayout,
    theme: ChromeTheme,
    hover: Option<SideAction>,
) {
    let Some(rail) = layout.side_rail_rect() else {
        return;
    };
    let p = theme.palette();
    fb.fill_round_rect_alpha(rail.x + 1.0, rail.y + 3.0, rail.w, rail.h, 12.0, p.shadow);
    fb.fill_round_rect(rail.x, rail.y, rail.w, rail.h, 12.0, p.panel);
    fb.stroke_round_rect(rail.x, rail.y, rail.w, rail.h, 12.0, 1.0, p.panel_border);

    // Subtle divider between hardware buttons (Power..Screenshot) and nav keys (Back..Recents).
    if let Some(first_nav) = layout.side_rail_button(SideAction::Back) {
        let sep_y = first_nav.y - 6.0;
        fb.fill_rect(
            rail.x + 8.0,
            sep_y,
            rail.x + rail.w - 8.0,
            sep_y + 1.0,
            p.panel_border,
        );
    }

    for action in SideAction::ALL {
        let Some(rect) = layout.side_rail_button(action) else {
            continue;
        };
        if hover == Some(action) {
            fb.fill_round_rect(rect.x, rect.y, rect.w, rect.h, 7.0, p.button_hover);
        }
        draw_side_icon(fb, action, rect.center_x(), rect.center_y(), p.text_primary);
    }
}

fn draw_side_icon(fb: &mut Framebuffer, action: SideAction, cx: f32, cy: f32, color: u32) {
    let s = 1.6;
    match action {
        SideAction::Power => {
            fb.stroke_circle(cx, cy + 0.8, 5.6, s, color);
            fb.draw_line(cx, cy - 6.4, cx, cy - 0.5, s + 0.2, color);
        }
        SideAction::VolumeUp => {
            fb.fill_round_rect(cx - 6.5, cy - 2.4, 3.4, 4.8, 0.8, color);
            fb.draw_line(cx - 3.0, cy - 2.4, cx + 0.8, cy - 5.5, s, color);
            fb.draw_line(cx - 3.0, cy + 2.4, cx + 0.8, cy + 5.5, s, color);
            fb.draw_line(cx + 0.8, cy - 5.5, cx + 0.8, cy + 5.5, s, color);
            fb.draw_line(cx + 3.4, cy, cx + 7.6, cy, s, color);
            fb.draw_line(cx + 5.5, cy - 2.1, cx + 5.5, cy + 2.1, s, color);
        }
        SideAction::VolumeDown => {
            fb.fill_round_rect(cx - 6.5, cy - 2.4, 3.4, 4.8, 0.8, color);
            fb.draw_line(cx - 3.0, cy - 2.4, cx + 0.8, cy - 5.5, s, color);
            fb.draw_line(cx - 3.0, cy + 2.4, cx + 0.8, cy + 5.5, s, color);
            fb.draw_line(cx + 0.8, cy - 5.5, cx + 0.8, cy + 5.5, s, color);
            fb.draw_line(cx + 3.4, cy, cx + 7.6, cy, s, color);
        }
        SideAction::Rotate => draw_toolbar_icon(fb, ToolbarAction::Rotate, cx, cy, color),
        SideAction::Screenshot => draw_toolbar_icon(fb, ToolbarAction::Screenshot, cx, cy, color),
        SideAction::Back => {
            fb.draw_line(cx + 3.5, cy - 5.5, cx - 3.5, cy, s + 0.1, color);
            fb.draw_line(cx - 3.5, cy, cx + 3.5, cy + 5.5, s + 0.1, color);
        }
        SideAction::Home => {
            fb.stroke_circle(cx, cy, 5.2, s + 0.1, color);
        }
        SideAction::Recents => {
            fb.stroke_round_rect(cx - 4.8, cy - 4.8, 9.6, 9.6, 1.8, s + 0.1, color);
        }
    }
}

/// Draw the single bezel ring (call before blitting the guest screen).
/// One ring, one hairline highlight on top, slim side buttons — no
/// second inner ring (that was the double-chrome look).
pub fn draw_bezel(fb: &mut Framebuffer, layout: &ChromeLayout, theme: ChromeTheme) {
    if layout.bezel_thickness <= 0.0 {
        return;
    }
    let p = theme.palette();
    let b = layout.bezel;
    // Subtle downward-offset drop shadow matching Reference Image 2 (never a fat gray ring).
    for (i, &(expand, dy, alpha)) in [(2.0f32, 8.0f32, 24u8), (6.0, 12.0, 14), (12.0, 18.0, 7)].iter().enumerate() {
        let _ = i;
        let shadow = (p.shadow & 0x00FF_FFFF) | ((alpha as u32) << 24);
        fb.fill_round_rect_alpha(
            b.x - expand,
            b.y - expand * 0.4 + dy,
            b.w + expand * 2.0,
            b.h + expand * 1.4,
            layout.bezel_radius + expand,
            shadow,
        );
    }
    // Slim hardware buttons matching real Pixel layout:
    // Power button on right top, Volume rocker right below it on right.
    let btn = 0xFF56_605A;
    fb.fill_round_rect(b.x + b.w - 1.0, b.y + b.h * 0.21, 3.5, 36.0, 1.5, btn);
    fb.fill_round_rect(b.x + b.w - 1.0, b.y + b.h * 0.29, 3.5, 68.0, 1.5, btn);
    // Matte olive-charcoal outer bezel frame + subtle inner bevel rim.
    fb.fill_round_rect(b.x, b.y, b.w, b.h, layout.bezel_radius, p.bezel);
    fb.stroke_round_rect(
        b.x + 0.5,
        b.y + 0.5,
        b.w - 1.0,
        b.h - 1.0,
        layout.bezel_radius,
        1.0,
        p.bezel_highlight,
    );
}

/// Draw subtle macOS-style window traffic light dots.
pub fn draw_macos_dots(fb: &mut Framebuffer, x: f32, y: f32) {
    fb.fill_circle(x, y, 5.2, 0xFFFF_5F57);
    fb.fill_circle(x + 18.0, y, 5.2, 0xFFFE_BC2E);
    fb.fill_circle(x + 36.0, y, 5.2, 0xFF28_C840);
}

/// Draw a tiny outline device form-factor icon (Phone / Tablet / Fold / Watch).
pub fn draw_form_icon(fb: &mut Framebuffer, cx: f32, cy: f32, kind: u8, color: u32) {
    match kind {
        1 => {
            // Tablet
            fb.stroke_round_rect(cx - 6.5, cy - 5.0, 13.0, 10.0, 2.0, 1.3, color);
            fb.fill_circle(cx - 4.2, cy, 0.7, color);
        }
        2 => {
            // Foldable
            fb.stroke_round_rect(cx - 5.8, cy - 5.8, 11.6, 11.6, 2.0, 1.3, color);
            fb.draw_line(cx, cy - 5.0, cx, cy + 5.0, 1.0, color);
        }
        3 => {
            // Watch
            fb.stroke_circle(cx, cy, 4.4, 1.3, color);
            fb.draw_line(cx - 2.4, cy - 6.5, cx + 2.4, cy - 6.5, 1.4, color);
            fb.draw_line(cx - 2.4, cy + 6.5, cx + 2.4, cy + 6.5, 1.4, color);
        }
        _ => {
            // Phone
            fb.stroke_round_rect(cx - 4.0, cy - 6.5, 8.0, 13.0, 2.0, 1.3, color);
            fb.fill_circle(cx, cy - 4.3, 0.7, color);
        }
    }
}

/// Draw a crisp small magnifying glass search icon.
pub fn draw_mini_search(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_circle(cx - 1.2, cy - 1.2, 4.0, 1.3, color);
    fb.draw_line(cx + 1.8, cy + 1.8, cx + 4.8, cy + 4.8, 1.4, color);
}

/// Draw one white floating pill capsule with subtle sage border and shadow.
pub fn draw_floating_capsule(fb: &mut Framebuffer, rect: ChromeRect) {
    fb.fill_round_rect_alpha(
        rect.x,
        rect.y + 1.5,
        rect.w,
        rect.h,
        rect.h * 0.5,
        0x120F_1D15,
    );
    fb.fill_round_rect(rect.x, rect.y, rect.w, rect.h, rect.h * 0.5, 0xFFFF_FFFF);
    fb.stroke_round_rect(rect.x, rect.y, rect.w, rect.h, rect.h * 0.5, 1.0, 0xFFD0_DDD4);
}

/// Unified left sage sidebar entry (shared by Device Manager & Simulator window).
#[derive(Debug, Clone)]
pub struct SidebarDevice<'a> {
    pub name: &'a str,
    pub subtitle: &'a str,
    pub version: &'a str,
    pub form_kind: u8,
    pub selected: bool,
    pub active: bool,
}

/// Draw the unified `#EEF5F0` left sidebar matching the reference images.
pub fn draw_sage_sidebar(
    fb: &mut Framebuffer,
    sidebar_w: f32,
    win_h: f32,
    search_text: &str,
    devices: &[SidebarDevice<'_>],
) -> (ChromeRect, ChromeRect, ChromeRect) {
    let sb_bg = 0xFFEE_F5F0;
    let sb_border = 0xFFD5_E2DA;
    let ink = 0xFF14_231B;
    let muted = 0xFF5A_6E61;
    let sel_bg = 0xFFDC_E8DF;

    fb.fill_rect(0.0, 0.0, sidebar_w, win_h, sb_bg);
    fb.fill_rect(sidebar_w - 1.0, 0.0, sidebar_w, win_h, sb_border);

    // Top bar: macOS dots + `[ + | filter ]` pill + circular `[ ◧ ]`
    draw_macos_dots(fb, 20.0, 26.0);
    let add_group = ChromeRect {
        x: sidebar_w - 104.0,
        y: 11.0,
        w: 58.0,
        h: 30.0,
    };
    draw_floating_capsule(fb, add_group);
    // Plus icon
    let (px, py) = (add_group.x + 17.0, add_group.center_y());
    fb.draw_line(px - 4.5, py, px + 4.5, py, 1.4, ink);
    fb.draw_line(px, py - 4.5, px, py + 4.5, 1.4, ink);
    // Filter icon
    let (fx, fy) = (add_group.x + 42.0, add_group.center_y());
    fb.draw_line(fx - 5.0, fy - 3.0, fx + 5.0, fy - 3.0, 1.3, ink);
    fb.draw_line(fx - 3.2, fy, fx + 3.2, fy, 1.3, ink);
    fb.draw_line(fx - 1.6, fy + 3.0, fx + 1.6, fy + 3.0, 1.3, ink);

    let toggle_btn = ChromeRect {
        x: sidebar_w - 40.0,
        y: 11.0,
        w: 30.0,
        h: 30.0,
    };
    draw_floating_capsule(fb, toggle_btn);
    fb.stroke_round_rect(toggle_btn.x + 8.5, toggle_btn.y + 9.0, 13.0, 12.0, 2.5, 1.3, ink);
    fb.draw_line(toggle_btn.x + 13.0, toggle_btn.y + 9.0, toggle_btn.x + 13.0, toggle_btn.y + 21.0, 1.1, ink);

    // Search pill
    let search_rect = ChromeRect {
        x: 12.0,
        y: 54.0,
        w: sidebar_w - 24.0,
        h: 28.0,
    };
    fb.fill_round_rect(search_rect.x, search_rect.y, search_rect.w, search_rect.h, 14.0, 0xFFFF_FFFF);
    fb.stroke_round_rect(search_rect.x, search_rect.y, search_rect.w, search_rect.h, 14.0, 1.0, 0xFFC8_D7CD);
    draw_mini_search(fb, search_rect.x + 14.0, search_rect.center_y(), muted);
    let shown = if search_text.is_empty() {
        "Cari perangkat..."
    } else {
        search_text
    };
    fb.draw_text(shown, search_rect.x + 26.0, search_rect.center_y() + 3.8, 11.0, if search_text.is_empty() { muted } else { ink });

    // Section header
    fb.draw_text("Tersedia", 16.0, 106.0, 11.0, muted);

    // Device list rows
    for (i, d) in devices.iter().enumerate() {
        let ry = 116.0 + i as f32 * 44.0;
        let row = ChromeRect {
            x: 8.0,
            y: ry,
            w: sidebar_w - 16.0,
            h: 40.0,
        };
        if d.selected {
            fb.fill_round_rect(row.x, row.y, row.w, row.h, 10.0, sel_bg);
        }
        // Circular white icon badge
        let icx = row.x + 20.0;
        let icy = row.center_y();
        fb.fill_circle(icx, icy, 13.5, 0xFFFF_FFFF);
        fb.stroke_circle(icx, icy, 13.5, 0.9, 0xFFD0_DDD4);
        draw_form_icon(fb, icx, icy, d.form_kind, if d.active { 0xFF0B_5D38 } else { ink });

        let vw = fb.measure_text(d.version, 10.0);
        let max_w = (row.w - 50.0 - vw - 10.0).max(40.0);
        let name = super::home::truncate_label(fb, d.name, 11.5, max_w);
        fb.draw_text(&name, row.x + 40.0, row.y + 17.0, 11.5, ink);
        let sub = super::home::truncate_label(fb, d.subtitle, 9.8, max_w);
        fb.draw_text(&sub, row.x + 40.0, row.y + 30.0, 9.8, muted);
        fb.draw_text(d.version, row.x + row.w - 10.0 - vw, row.center_y() + 3.5, 10.0, muted);
    }

    (add_group, toggle_btn, search_rect)
}

/// Draw the Image-2 floating bottom capsule dock beneath the device bezel:
/// `[ ← | ○ | ⊞ | 📷 | ⊙ ]` plus separate circular `[ ↻ ]` rotate button.
pub fn draw_bottom_emulator_dock(
    fb: &mut Framebuffer,
    center_x: f32,
    bottom_y: f32,
) -> [ChromeRect; 6] {
    let ink = 0xFF14_231B;
    let sep = 0xFFD5_E2DA;
    let main_w = 186.0;
    let h = 38.0;
    let gap = 10.0;
    let total_w = main_w + gap + h;
    let x0 = center_x - total_w * 0.5;
    let main_pill = ChromeRect {
        x: x0,
        y: bottom_y,
        w: main_w,
        h,
    };
    draw_floating_capsule(fb, main_pill);

    // Subtle divider between nav (3 icons) and tools (2 icons)
    let div_x = x0 + 111.0;
    fb.fill_rect(div_x, bottom_y + 10.0, div_x + 1.0, bottom_y + h - 10.0, sep);

    let centers = [
        (x0 + 24.0, bottom_y + h * 0.5),
        (x0 + 58.0, bottom_y + h * 0.5),
        (x0 + 92.0, bottom_y + h * 0.5),
        (x0 + 132.0, bottom_y + h * 0.5),
        (x0 + 166.0, bottom_y + h * 0.5),
    ];
    // Back arrow
    let (bx, by) = centers[0];
    fb.draw_line(bx - 5.0, by, bx + 5.0, by, 1.4, ink);
    fb.draw_line(bx - 5.0, by, bx - 1.5, by - 3.5, 1.4, ink);
    fb.draw_line(bx - 5.0, by, bx - 1.5, by + 3.5, 1.4, ink);
    // Home circle
    fb.stroke_circle(centers[1].0, centers[1].1, 5.2, 1.5, ink);
    // Recents grid (2x2 dots/squares like Image 2)
    let (rx, ry) = centers[2];
    for dx in [-3.5f32, 0.0, 3.5] {
        for dy in [-3.5f32, 0.0, 3.5] {
            fb.fill_circle(rx + dx, ry + dy, 1.1, ink);
        }
    }
    // Screenshot frame icon
    let (sx, sy) = centers[3];
    fb.stroke_round_rect(sx - 6.0, sy - 4.5, 12.0, 9.0, 2.0, 1.4, ink);
    fb.stroke_circle(sx, sy, 2.2, 1.2, ink);
    // Power / Record circle
    let (px, py) = centers[4];
    fb.stroke_circle(px, py, 5.2, 1.4, ink);
    fb.fill_circle(px, py, 2.0, ink);

    // Separate circular Rotate button (clean phone-rotate icon matching Image 2)
    let rot_pill = ChromeRect {
        x: x0 + main_w + gap,
        y: bottom_y,
        w: h,
        h,
    };
    draw_floating_capsule(fb, rot_pill);
    let (rcx, rcy) = (rot_pill.center_x(), rot_pill.center_y());
    fb.stroke_round_rect(rcx - 3.8, rcy - 5.5, 7.6, 11.0, 1.8, 1.3, ink);
    // Tiny top-right and bottom-left rotation arcs
    fb.draw_line(rcx + 3.0, rcy - 6.8, rcx + 6.2, rcy - 4.0, 1.2, ink);
    fb.draw_line(rcx + 6.2, rcy - 4.0, rcx + 4.4, rcy - 1.8, 1.2, ink);
    fb.draw_line(rcx - 3.0, rcy + 6.8, rcx - 6.2, rcy + 4.0, 1.2, ink);
    fb.draw_line(rcx - 6.2, rcy + 4.0, rcx - 4.4, rcy + 1.8, 1.2, ink);

    [
        ChromeRect { x: x0 + 8.0, y: bottom_y, w: 32.0, h },
        ChromeRect { x: x0 + 42.0, y: bottom_y, w: 32.0, h },
        ChromeRect { x: x0 + 76.0, y: bottom_y, w: 32.0, h },
        ChromeRect { x: x0 + 116.0, y: bottom_y, w: 32.0, h },
        ChromeRect { x: x0 + 150.0, y: bottom_y, w: 32.0, h },
        rot_pill,
    ]
}

/// Width of the collapsible left sage sidebar in the Image-2 simulator shell.
pub const SIM_SIDEBAR_W: f32 = 210.0;
/// Height of the white header strip above the device canvas in the Image-2 shell.
pub const SIM_HEADER_H: f32 = 58.0;
/// Space reserved beneath the device bezel for the floating bottom capsule dock.
pub const SIM_DOCK_AREA_H: f32 = 72.0;

/// Actions inside the 4 top-right floating white capsules in the Image-2 shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimHeaderAction {
    Keyboard,
    Touch,
    ZoomOut,
    ZoomFit,
    ZoomActual,
    ZoomIn,
    Bezel,
    Features,
    Theme,
    Screenshot,
    Info,
}

/// Actions inside the bottom floating capsule dock + rotate circle in Image 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimDockAction {
    Back,
    Home,
    Recents,
    Screenshot,
    Power,
    Rotate,
}

/// Compute bezel/screen/punch-hole geometry centered inside the Image-2 white
/// canvas region (`sidebar_w..win_w`, `SIM_HEADER_H..win_h - SIM_DOCK_AREA_H`).
pub fn compute_sim_canvas_chrome(
    win_w: f32,
    win_h: f32,
    sidebar_w: f32,
    dev_w: f32,
    dev_h: f32,
    show_bezel: bool,
) -> ChromeLayout {
    let win_w = win_w.max(sidebar_w + 260.0);
    let win_h = win_h.max(SIM_HEADER_H + SIM_DOCK_AREA_H + 220.0);
    let dev_w = dev_w.max(1.0);
    let dev_h = dev_h.max(1.0);
    let pad_x = 40.0;
    let pad_y = 22.0;
    let canvas_w = (win_w - sidebar_w).max(200.0);
    let avail_w = (canvas_w - pad_x * 2.0).max(100.0);
    let avail_h = (win_h - SIM_HEADER_H - SIM_DOCK_AREA_H - pad_y * 2.0).max(120.0);
    let aspect = dev_w / dev_h;
    let (mut screen_w, mut screen_h) = if avail_w / avail_h > aspect {
        (avail_h * aspect, avail_h)
    } else {
        (avail_w, avail_w / aspect)
    };
    let thickness = if show_bezel {
        bezel_thickness(screen_w)
    } else {
        0.0
    };
    if show_bezel {
        let fit = ((avail_w - thickness * 2.0) / screen_w)
            .min((avail_h - thickness * 2.0) / screen_h)
            .clamp(0.1, 1.0);
        screen_w *= fit;
        screen_h *= fit;
    }
    let total_w = screen_w + thickness * 2.0;
    let total_h = screen_h + thickness * 2.0;
    let bezel_x = sidebar_w + (canvas_w - total_w) * 0.5;
    let bezel_y = SIM_HEADER_H + pad_y + (avail_h - total_h) * 0.5;
    let screen = ChromeRect {
        x: bezel_x + thickness,
        y: bezel_y + thickness,
        w: screen_w,
        h: screen_h,
    };
    let screen_radius = if show_bezel {
        screen_corner_radius(screen_w)
    } else {
        0.0
    };
    let punch_hole = if show_bezel && screen_h > screen_w {
        Some((
            screen.center_x(),
            punch_hole_center_y(screen.y, screen_w, dev_w),
            punch_hole_radius(screen_w),
        ))
    } else {
        None
    };
    ChromeLayout {
        win_w,
        win_h,
        toolbar: ChromeRect {
            x: sidebar_w,
            y: 0.0,
            w: canvas_w,
            h: SIM_HEADER_H,
        },
        bezel: ChromeRect {
            x: bezel_x,
            y: bezel_y,
            w: total_w,
            h: total_h,
        },
        screen,
        bezel_thickness: thickness,
        screen_radius,
        bezel_radius: screen_radius + thickness,
        punch_hole,
    }
}

/// Draw the 4 right-aligned floating white capsule pill groups matching Image 2:
/// `[ Keyboard | Touch ]`, `[ - | Fit | Full | + ]`, `[ Bezel | ... ]`, `[ Sliders | Shot | Info ]`.
#[allow(clippy::too_many_arguments)]
pub fn draw_sim_header_capsules(
    fb: &mut Framebuffer,
    canvas_x: f32,
    canvas_w: f32,
    show_bezel: bool,
    guest_light: bool,
    tools_open: bool,
    hover: Option<SimHeaderAction>,
) -> [(SimHeaderAction, ChromeRect); 11] {
    use SimHeaderAction::*;
    let ink = 0xFF14_231B;
    let active_bg = 0xFFE3_EEE7;
    let hover_bg = 0xFFF1_F6F3;
    let h = 32.0;
    let y = 13.0;
    let gap = 8.0;
    let g4_w = 96.0;
    let g3_w = 66.0;
    let g2_w = 126.0;
    let g1_w = 66.0;
    let right = canvas_x + canvas_w - 18.0;
    let g4 = ChromeRect { x: right - g4_w, y, w: g4_w, h };
    let g3 = ChromeRect { x: g4.x - gap - g3_w, y, w: g3_w, h };
    let g2 = ChromeRect { x: g3.x - gap - g2_w, y, w: g2_w, h };
    let g1 = ChromeRect { x: g2.x - gap - g1_w, y, w: g1_w, h };
    for g in [g1, g2, g3, g4] {
        draw_floating_capsule(fb, g);
    }

    let items: [(SimHeaderAction, ChromeRect, bool); 11] = [
        (Keyboard, ChromeRect { x: g1.x + 3.0, y: y + 3.0, w: 29.0, h: 26.0 }, false),
        (Touch, ChromeRect { x: g1.x + 34.0, y: y + 3.0, w: 29.0, h: 26.0 }, false),
        (ZoomOut, ChromeRect { x: g2.x + 3.0, y: y + 3.0, w: 29.0, h: 26.0 }, false),
        (ZoomFit, ChromeRect { x: g2.x + 33.0, y: y + 3.0, w: 29.0, h: 26.0 }, true),
        (ZoomActual, ChromeRect { x: g2.x + 63.0, y: y + 3.0, w: 29.0, h: 26.0 }, false),
        (ZoomIn, ChromeRect { x: g2.x + 93.0, y: y + 3.0, w: 29.0, h: 26.0 }, false),
        (Bezel, ChromeRect { x: g3.x + 3.0, y: y + 3.0, w: 29.0, h: 26.0 }, show_bezel),
        (Features, ChromeRect { x: g3.x + 34.0, y: y + 3.0, w: 29.0, h: 26.0 }, tools_open),
        (Theme, ChromeRect { x: g4.x + 3.0, y: y + 3.0, w: 29.0, h: 26.0 }, guest_light),
        (Screenshot, ChromeRect { x: g4.x + 33.0, y: y + 3.0, w: 29.0, h: 26.0 }, false),
        (Info, ChromeRect { x: g4.x + 63.0, y: y + 3.0, w: 29.0, h: 26.0 }, false),
    ];

    for (act, r, is_on) in items {
        if is_on {
            fb.fill_round_rect(r.x, r.y, r.w, r.h, 13.0, active_bg);
        } else if hover == Some(act) {
            fb.fill_round_rect(r.x, r.y, r.w, r.h, 13.0, hover_bg);
        }
        let (cx, cy) = (r.center_x(), r.center_y());
        match act {
            Keyboard => {
                fb.stroke_round_rect(cx - 6.0, cy - 4.0, 12.0, 8.0, 1.5, 1.2, ink);
                for dx in [-3.4f32, 0.0, 3.4] {
                    fb.fill_circle(cx + dx, cy - 1.2, 0.65, ink);
                }
                fb.draw_line(cx - 3.0, cy + 1.8, cx + 3.0, cy + 1.8, 1.1, ink);
            }
            Touch => {
                // Pointer arrow + tap ripple arc
                fb.draw_line(cx - 2.5, cy - 4.5, cx - 2.5, cy + 4.2, 1.3, ink);
                fb.draw_line(cx - 2.5, cy - 4.5, cx + 3.6, cy + 1.2, 1.3, ink);
                fb.draw_line(cx - 2.5, cy + 4.2, cx - 0.2, cy + 2.0, 1.3, ink);
                fb.draw_line(cx - 0.2, cy + 2.0, cx + 3.6, cy + 1.2, 1.2, ink);
                fb.stroke_circle(cx - 2.5, cy - 4.5, 2.2, 0.9, ink);
            }
            ZoomOut | ZoomIn => {
                fb.stroke_circle(cx - 1.0, cy - 1.0, 4.0, 1.2, ink);
                fb.draw_line(cx + 2.0, cy + 2.0, cx + 4.8, cy + 4.8, 1.3, ink);
                fb.draw_line(cx - 2.8, cy - 1.0, cx + 0.8, cy - 1.0, 1.2, ink);
                if act == ZoomIn {
                    fb.draw_line(cx - 1.0, cy - 2.8, cx - 1.0, cy + 0.8, 1.2, ink);
                }
            }
            ZoomFit | ZoomActual => {
                fb.stroke_round_rect(cx - 5.2, cy - 4.5, 10.4, 9.0, 1.8, 1.2, ink);
                if act == ZoomFit {
                    fb.stroke_round_rect(cx - 2.5, cy - 2.0, 5.0, 4.0, 0.8, 1.0, ink);
                } else {
                    fb.draw_line(cx - 2.2, cy, cx + 2.2, cy, 1.1, ink);
                    fb.draw_line(cx, cy - 2.2, cx, cy + 2.2, 1.1, ink);
                }
            }
            Bezel => {
                fb.draw_line(cx - 5.0, cy + 5.0, cx - 1.0, cy + 1.0, 1.2, ink);
                fb.draw_line(cx + 5.0, cy - 5.0, cx + 1.0, cy - 1.0, 1.2, ink);
                fb.stroke_round_rect(cx - 2.0, cy - 2.0, 4.0, 4.0, 0.8, 1.1, ink);
            }
            Features => {
                for dx in [-4.0f32, 0.0, 4.0] {
                    fb.fill_circle(cx + dx, cy, 1.15, ink);
                }
            }
            Theme => {
                for dy in [-3.2f32, 0.0, 3.2] {
                    fb.draw_line(cx - 5.2, cy + dy, cx + 5.2, cy + dy, 1.1, ink);
                }
                fb.fill_circle(cx - 2.0, cy - 3.2, 1.5, ink);
                fb.fill_circle(cx + 2.4, cy, 1.5, ink);
                fb.fill_circle(cx - 0.8, cy + 3.2, 1.5, ink);
            }
            Screenshot => {
                fb.stroke_round_rect(cx - 5.0, cy - 5.5, 10.0, 11.0, 1.8, 1.2, ink);
                fb.draw_line(cx - 2.8, cy - 1.8, cx + 2.8, cy - 1.8, 1.0, ink);
                fb.draw_line(cx - 2.8, cy + 1.0, cx + 2.8, cy + 1.0, 1.0, ink);
            }
            Info => {
                fb.stroke_circle(cx, cy, 5.2, 1.2, ink);
                fb.fill_circle(cx, cy - 2.4, 0.85, ink);
                fb.draw_line(cx, cy - 0.5, cx, cy + 3.0, 1.3, ink);
            }
        }
    }

    items.map(|(a, r, _)| (a, r))
}

/// Width of the collapsible right `Inspektor Developer` panel matching Reference Image 1.
pub const DEV_INSPECTOR_W: f32 = 300.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    Logcat,
    Controls,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogLevelFilter {
    #[default]
    All,
    Info,
    Debug,
    Warn,
    Error,
}

impl LogLevelFilter {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Info,
            Self::Info => Self::Debug,
            Self::Debug => Self::Warn,
            Self::Warn => Self::Error,
            Self::Error => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Semua Level",
            Self::Info => "Info (I)",
            Self::Debug => "Debug (D)",
            Self::Warn => "Warning (W)",
            Self::Error => "Error (E)",
        }
    }

    pub fn matches(self, level: char) -> bool {
        match self {
            Self::All => true,
            Self::Info => level == 'I',
            Self::Debug => level == 'D',
            Self::Warn => level == 'W',
            Self::Error => level == 'E',
        }
    }
}

/// Interactive hit-rects for the `Inspektor Developer` panel header & logcat controls.
#[derive(Debug, Clone, Copy)]
pub struct InspectorHits {
    pub close: ChromeRect,
    pub tabs: [ChromeRect; 3],
    pub filter_pill: ChromeRect,
    pub clear_logs: ChromeRect,
}

/// One color-coded logcat row in the `Inspektor Developer` panel.
#[derive(Debug, Clone)]
pub struct InspectorLog<'a> {
    pub level: char, // 'I', 'D', 'W', 'E'
    pub tag: &'a str,
    pub time: &'a str,
    pub message: &'a str,
}

/// Interactive control values inside the `Kontrol` tab of `Inspektor Developer`.
#[derive(Debug, Clone, Copy)]
pub struct InspectorControlValues<'a> {
    pub theme_label: &'a str,
    pub battery_label: &'a str,
    pub network_label: &'a str,
    pub gps_label: &'a str,
    pub anim_label: &'a str,
    pub always_on_top: bool,
    pub recording: bool,
}

/// Draw clickable pill buttons inside the `Kontrol` tab of `Inspektor Developer`.
/// Returns 11 rects:
/// `[Theme, BatMinus, BatPlus, Network, Gps, Anim, Rotate, CleanBar, PinTop, PushNotif, Snapshot]`.
pub fn draw_inspector_controls_interactive(
    fb: &mut Framebuffer,
    panel_x: f32,
    vals: &InspectorControlValues<'_>,
) -> [ChromeRect; 11] {
    let bg = 0xFFEE_F5F0;
    let border = 0xFFD5_E2DA;
    let ink = 0xFF14_231B;
    let muted = 0xFF5A_6E61;
    let forest = 0xFF0B_5D38;
    let card_x = panel_x + 16.0;
    let card_w = DEV_INSPECTOR_W - 32.0;
    let card_y = 98.0;
    fb.fill_rect(panel_x + 1.0, 94.0, panel_x + DEV_INSPECTOR_W, 470.0, bg);
    fb.fill_round_rect(card_x, card_y, card_w, 354.0, 12.0, 0xFFFF_FFFF);
    fb.stroke_round_rect(card_x, card_y, card_w, 354.0, 12.0, 0.9, border);

    let pill = |fb: &mut Framebuffer, x: f32, y: f32, w: f32, lbl: &str, fill: u32, fg: u32, draw_bd: bool| {
        let r = ChromeRect { x, y, w, h: 25.0 };
        fb.fill_round_rect(r.x, r.y, r.w, r.h, 12.5, fill);
        if draw_bd {
            fb.stroke_round_rect(r.x, r.y, r.w, r.h, 12.5, 0.9, border);
        }
        let tw = fb.measure_text(lbl, 9.8);
        fb.draw_text(lbl, r.center_x() - tw * 0.5, r.center_y() + 3.4, 9.8, fg);
        r
    };

    let row_y = |i: usize| card_y + 14.0 + i as f32 * 38.0;
    let bx = card_x + 106.0;
    let bw = card_w - 118.0;

    fb.draw_text("Tema Guest", card_x + 12.0, row_y(0) + 16.0, 10.2, muted);
    let r_theme = pill(fb, bx, row_y(0), bw, vals.theme_label, 0xFFE8_F1EB, ink, true);

    fb.draw_text("Baterai", card_x + 12.0, row_y(1) + 16.0, 10.2, muted);
    let r_bat_m = pill(fb, bx, row_y(1), 28.0, "-", 0xFFE8_F1EB, ink, true);
    let btw = fb.measure_text(vals.battery_label, 10.0);
    fb.draw_text(vals.battery_label, bx + 32.0 + ((bw - 64.0) - btw) * 0.5, row_y(1) + 16.0, 10.0, ink);
    let r_bat_p = pill(fb, bx + bw - 28.0, row_y(1), 28.0, "+", 0xFFE8_F1EB, ink, true);

    fb.draw_text("Jaringan", card_x + 12.0, row_y(2) + 16.0, 10.2, muted);
    let r_net = pill(fb, bx, row_y(2), bw, vals.network_label, 0xFFE8_F1EB, ink, true);

    fb.draw_text("Lokasi GPS", card_x + 12.0, row_y(3) + 16.0, 10.2, muted);
    let r_gps = pill(fb, bx, row_y(3), bw, vals.gps_label, 0xFFE8_F1EB, ink, true);

    fb.draw_text("Animasi", card_x + 12.0, row_y(4) + 16.0, 10.2, muted);
    let r_anim = pill(fb, bx, row_y(4), bw, vals.anim_label, 0xFFE8_F1EB, ink, true);

    fb.fill_rect(card_x + 12.0, row_y(5) - 6.0, card_x + card_w - 12.0, row_y(5) - 5.0, 0xFFEB_F1ED);

    let hw = (card_w - 32.0) * 0.5;
    let r_clean = pill(fb, card_x + 12.0, row_y(5) + 4.0, hw, "Status 09:41", 0xFFE8_F1EB, ink, true);
    let r_pin = pill(
        fb,
        card_x + 20.0 + hw,
        row_y(5) + 4.0,
        hw,
        if vals.always_on_top { "Pinned" } else { "Pin di Atas" },
        if vals.always_on_top { forest } else { 0xFFE8_F1EB },
        if vals.always_on_top { 0xFFFF_FFFF } else { ink },
        !vals.always_on_top,
    );

    let r_notif = pill(fb, card_x + 12.0, row_y(6) + 6.0, hw, "Kirim Notif", 0xFFE8_F1EB, ink, true);
    let r_snap = pill(fb, card_x + 20.0 + hw, row_y(6) + 6.0, hw, "Snapshot", 0xFFE8_F1EB, ink, true);

    let r_rot = pill(
        fb,
        card_x + 12.0,
        row_y(7) + 10.0,
        card_w - 24.0,
        if vals.recording { "Rotasi Layar (Rekam Aktif)" } else { "Rotasi Layar" },
        forest,
        0xFFFF_FFFF,
        false,
    );

    [r_theme, r_bat_m, r_bat_p, r_net, r_gps, r_anim, r_rot, r_clean, r_pin, r_notif, r_snap]
}

/// Return the filter pill rect (`panel_x + 16, 94, 92, 22`) for `Logcat` level cycling.
pub fn inspector_filter_rect(panel_x: f32) -> ChromeRect {
    ChromeRect {
        x: panel_x + 16.0,
        y: 94.0,
        w: 92.0,
        h: 22.0,
    }
}

/// Draw the `Inspektor Developer` panel with an explicit Logcat level filter label.
#[allow(clippy::too_many_arguments)]
pub fn draw_dev_inspector_ex(
    fb: &mut Framebuffer,
    panel_x: f32,
    win_h: f32,
    tab: InspectorTab,
    filter: LogLevelFilter,
    logs: &[InspectorLog<'_>],
    device_name: &str,
    api_level: u32,
    resolution: &str,
) -> InspectorHits {
    let filtered: Vec<InspectorLog<'_>> = logs
        .iter()
        .filter(|l| filter.matches(l.level))
        .cloned()
        .collect();
    let (close, tabs, clear_logs) = draw_dev_inspector(
        fb,
        panel_x,
        win_h,
        tab,
        &filtered,
        device_name,
        api_level,
        resolution,
    );
    let filter_pill = inspector_filter_rect(panel_x);
    if tab == InspectorTab::Logcat {
        let border = 0xFFD5_E2DA;
        let ink = 0xFF14_231B;
        fb.fill_round_rect(filter_pill.x, filter_pill.y, filter_pill.w, filter_pill.h, 11.0, 0xFFFF_FFFF);
        fb.stroke_round_rect(filter_pill.x, filter_pill.y, filter_pill.w, filter_pill.h, 11.0, 0.9, border);
        let lbl = filter.label();
        let tw = fb.measure_text(lbl, 9.6);
        fb.draw_text(lbl, filter_pill.center_x() - tw * 0.5, filter_pill.center_y() + 3.4, 9.6, ink);
    }
    InspectorHits {
        close,
        tabs,
        filter_pill,
        clear_logs,
    }
}

/// Draw the right `#EEF5F0` `Inspektor Developer` panel matching the user's reference image:
/// header + close circle, segmented `Logcat | Kontrol | Info` tabs, and active tab body.
#[allow(clippy::too_many_arguments)]
pub fn draw_dev_inspector(
    fb: &mut Framebuffer,
    panel_x: f32,
    win_h: f32,
    tab: InspectorTab,
    logs: &[InspectorLog<'_>],
    device_name: &str,
    api_level: u32,
    resolution: &str,
) -> (ChromeRect, [ChromeRect; 3], ChromeRect) {
    let bg = 0xFFEE_F5F0;
    let border = 0xFFD5_E2DA;
    let ink = 0xFF14_231B;
    let muted = 0xFF5A_6E61;
    let forest = 0xFF0B_5D38;
    let soft = 0xFFE2_ECE5;

    fb.fill_rect(panel_x, 0.0, panel_x + DEV_INSPECTOR_W, win_h, bg);
    fb.fill_rect(panel_x, 0.0, panel_x + 1.0, win_h, border);

    // Header: `Inspektor Developer` + circular `×`
    fb.draw_text("Inspektor Developer", panel_x + 18.0, 32.0, 15.0, ink);
    let close_r = ChromeRect {
        x: panel_x + DEV_INSPECTOR_W - 40.0,
        y: 14.0,
        w: 26.0,
        h: 26.0,
    };
    fb.fill_circle(close_r.center_x(), close_r.center_y(), 13.0, 0xFFFF_FFFF);
    fb.stroke_circle(close_r.center_x(), close_r.center_y(), 13.0, 0.9, border);
    let (cx, cy) = (close_r.center_x(), close_r.center_y());
    fb.draw_line(cx - 3.8, cy - 3.8, cx + 3.8, cy + 3.8, 1.3, ink);
    fb.draw_line(cx + 3.8, cy - 3.8, cx - 3.8, cy + 3.8, 1.3, ink);

    // Segmented tabs: `Logcat | Kontrol | Info`
    let bar = ChromeRect {
        x: panel_x + 16.0,
        y: 52.0,
        w: DEV_INSPECTOR_W - 32.0,
        h: 32.0,
    };
    fb.fill_round_rect(bar.x, bar.y, bar.w, bar.h, 16.0, soft);
    let tw = (bar.w - 6.0) / 3.0;
    let tab_rects = [
        ChromeRect { x: bar.x + 3.0, y: bar.y + 3.0, w: tw, h: bar.h - 6.0 },
        ChromeRect { x: bar.x + 3.0 + tw, y: bar.y + 3.0, w: tw, h: bar.h - 6.0 },
        ChromeRect { x: bar.x + 3.0 + tw * 2.0, y: bar.y + 3.0, w: tw, h: bar.h - 6.0 },
    ];
    for (i, (t, lbl)) in [
        (InspectorTab::Logcat, "Logcat"),
        (InspectorTab::Controls, "Kontrol"),
        (InspectorTab::Info, "Info"),
    ]
    .iter()
    .enumerate()
    {
        let r = tab_rects[i];
        let active = *t == tab;
        if active {
            fb.fill_round_rect(r.x, r.y, r.w, r.h, r.h * 0.5, 0xFFFF_FFFF);
            fb.stroke_round_rect(r.x, r.y, r.w, r.h, r.h * 0.5, 0.8, border);
        }
        let lw = fb.measure_text(lbl, 11.0);
        fb.draw_text(lbl, r.center_x() - lw * 0.5, r.center_y() + 3.6, 11.0, if active { ink } else { muted });
    }

    let clear_r = ChromeRect {
        x: panel_x + DEV_INSPECTOR_W - 102.0,
        y: 94.0,
        w: 86.0,
        h: 22.0,
    };

    match tab {
        InspectorTab::Logcat => {
            // Filter pill `Semua Level` + `Bersihkan Log`
            fb.fill_round_rect(panel_x + 16.0, 94.0, 88.0, 22.0, 11.0, 0xFFFF_FFFF);
            fb.stroke_round_rect(panel_x + 16.0, 94.0, 88.0, 22.0, 11.0, 0.9, border);
            fb.draw_text("Semua Level", panel_x + 26.0, 108.5, 9.8, ink);
            fb.draw_text("Bersihkan Log", clear_r.x + 6.0, 108.5, 9.8, forest);

            // White rounded log card
            let card_y = 128.0;
            let row_h = 48.0;
            let card_h = (logs.len().max(1) as f32 * row_h + 14.0).min(win_h - card_y - 18.0);
            fb.fill_round_rect(panel_x + 16.0, card_y, DEV_INSPECTOR_W - 32.0, card_h, 12.0, 0xFFFF_FFFF);
            fb.stroke_round_rect(panel_x + 16.0, card_y, DEV_INSPECTOR_W - 32.0, card_h, 12.0, 0.9, border);
            let mut ly = card_y + 20.0;
            for (i, log) in logs.iter().enumerate() {
                if ly + 22.0 > card_y + card_h {
                    break;
                }
                let lvl_color = match log.level {
                    'I' => forest,
                    'W' => 0xFFB4_5309,
                    'E' => 0xFFB9_1C1C,
                    _ => ink,
                };
                let head = format!("{}/{}", log.level, log.tag);
                fb.draw_text(&head, panel_x + 26.0, ly, 10.2, lvl_color);
                let tw = fb.measure_text(log.time, 9.2);
                fb.draw_text(log.time, panel_x + DEV_INSPECTOR_W - 26.0 - tw, ly, 9.2, muted);
                let msg = super::home::truncate_label(fb, log.message, 9.6, DEV_INSPECTOR_W - 52.0);
                fb.draw_text(&msg, panel_x + 26.0, ly + 15.0, 9.6, ink);
                if i + 1 < logs.len() {
                    fb.fill_rect(panel_x + 24.0, ly + 24.0, panel_x + DEV_INSPECTOR_W - 24.0, ly + 25.0, 0xFFEB_F1ED);
                }
                ly += row_h;
            }
        }
        InspectorTab::Controls => {
            let cy = 104.0;
            fb.fill_round_rect(panel_x + 16.0, cy, DEV_INSPECTOR_W - 32.0, 178.0, 12.0, 0xFFFF_FFFF);
            fb.stroke_round_rect(panel_x + 16.0, cy, DEV_INSPECTOR_W - 32.0, 178.0, 12.0, 0.9, border);
            for (i, (k, v)) in [
                ("Baterai", "84% · Normal"),
                ("Jaringan", "Wi-Fi 6 · Terhubung"),
                ("Lokasi GPS", "Jakarta (-6.21, 106.85)"),
                ("Skala Animasi", "1.0x (Material 3)"),
            ]
            .iter()
            .enumerate()
            {
                let ry = cy + 26.0 + i as f32 * 40.0;
                fb.draw_text(k, panel_x + 28.0, ry, 10.5, muted);
                fb.draw_text(v, panel_x + 28.0, ry + 15.0, 11.2, ink);
            }
        }
        InspectorTab::Info => {
            let cy = 104.0;
            fb.fill_round_rect(panel_x + 16.0, cy, DEV_INSPECTOR_W - 32.0, 210.0, 12.0, 0xFFFF_FFFF);
            fb.stroke_round_rect(panel_x + 16.0, cy, DEV_INSPECTOR_W - 32.0, 210.0, 12.0, 0.9, border);
            let api_s = format!("API {api_level}");
            for (i, (k, v)) in [
                ("Perangkat", device_name),
                ("Sistem", &api_s),
                ("Resolusi", resolution),
                ("Serial ADB", "emulator-5554 · Terhubung"),
                ("ABI", "x86_64 / ARM64"),
            ]
            .iter()
            .enumerate()
            {
                let ry = cy + 26.0 + i as f32 * 38.0;
                fb.draw_text(k, panel_x + 28.0, ry, 10.2, muted);
                fb.draw_text(v, panel_x + 28.0, ry + 14.0, 11.2, ink);
            }
        }
    }

    (close_r, tab_rects, clear_r)
}

/// Draw the single punch-hole camera from the layout. Call after the
/// guest screen blit. The guest status bar must not draw its own.
pub fn draw_punch_hole(fb: &mut Framebuffer, layout: &ChromeLayout) {
    let Some((cx, cy, r)) = layout.punch_hole else {
        return;
    };
    fb.fill_circle(cx, cy, r, 0xFF05_070A);
    fb.stroke_circle(cx, cy, (r - 0.4).max(0.5), 0.8, 0x33FF_FFFF);
    fb.fill_circle(cx, cy, r * 0.55, 0xFF16_202E);
    fb.fill_circle(
        cx - r * 0.22,
        cy - r * 0.22,
        (r * 0.16).max(0.7),
        0xB3BF_E3FF,
    );
}

/// Draw a menu panel backing from the palette (solid, readable in both
/// themes) with a soft shadow.
pub fn draw_menu_panel(fb: &mut Framebuffer, theme: ChromeTheme, rect: ChromeRect) {
    let p = theme.palette();
    fb.fill_round_rect_alpha(rect.x + 2.0, rect.y + 4.0, rect.w, rect.h, 12.0, p.shadow);
    fb.fill_round_rect(rect.x, rect.y, rect.w, rect.h, 12.0, p.panel);
    fb.stroke_round_rect(rect.x, rect.y, rect.w, rect.h, 12.0, 1.0, p.panel_border);
}

/// Draw one menu row: label left, detail right, accent fill when
/// selected. Text colors always come from the palette, so the light
/// theme gets dark text on the white panel (the old hardcoded
/// near-white text was unreadable there).
pub fn draw_menu_row(
    fb: &mut Framebuffer,
    theme: ChromeTheme,
    rect: ChromeRect,
    label: &str,
    detail: &str,
    selected: bool,
) {
    let p = theme.palette();
    if selected {
        fb.fill_round_rect(
            rect.x + 4.0,
            rect.y + 1.0,
            rect.w - 8.0,
            rect.h - 2.0,
            8.0,
            p.accent,
        );
    }
    let (fg, fg_detail) = if selected {
        (p.accent_text, p.accent_text)
    } else {
        (p.text_primary, p.text_secondary)
    };
    let baseline = rect.center_y() + 4.5;
    let detail_w = fb.measure_text(detail, 10.5);
    let shown = super::home::truncate_label(fb, label, 12.0, (rect.w - detail_w - 36.0).max(30.0));
    fb.draw_text(&shown, rect.x + 14.0, baseline, 12.0, fg);
    if !detail.is_empty() {
        fb.draw_text(
            detail,
            rect.x + rect.w - 14.0 - detail_w,
            baseline,
            10.5,
            fg_detail,
        );
    }
}

// ---------------------------------------------------------------------------
// Guest status bar (tidy, aligned, cutout drawn by exactly one owner)
// ---------------------------------------------------------------------------

/// Status-bar height inside the guest screen.
pub const STATUS_BAR_H: f32 = 28.0;

/// Foreground color for status-bar content over a dark or light backdrop.
pub fn status_bar_foreground(dark_backdrop: bool) -> u32 {
    if dark_backdrop {
        0xFFFF_FFFF
    } else {
        0xFF0F_172A
    }
}

/// Inputs for [`draw_status_bar`].
#[derive(Debug, Clone, Copy)]
pub struct StatusBarState<'a> {
    /// Guest API level; selects the era skin (clock size, battery and
    /// signal style) via [`AndroidSkin::for_api`]. Clamped to 30-35.
    pub api_level: u32,
    /// Clock text, e.g. "09:41".
    pub time: &'a str,
    /// Network label ("5G", "LTE") or `None` for signal bars.
    pub network_label: Option<&'a str>,
    pub battery_pct: u8,
    pub charging: bool,
    /// True when the backdrop (wallpaper/app) is dark.
    pub dark_backdrop: bool,
    /// Draw the punch-hole here. Set ONLY when the host chrome does not
    /// draw it (bezel off / headless). Both owners drawing = double
    /// camera, which is the bug this flag exists to prevent.
    pub draw_cutout: bool,
}

/// Draw a tidy status bar across the top of the guest screen: clock
/// left, network + battery right, everything on one center line. The
/// era skin for `state.api_level` decides the clock size, battery
/// style (Android 11 classic outline, 12+ filled pill, 14+ percent
/// inside the pill when it fits), and signal-bar geometry. No
/// background fill — it overlays the wallpaper/app like a real device.
pub fn draw_status_bar(fb: &mut Framebuffer, width: f32, state: &StatusBarState<'_>) {
    let skin = AndroidSkin::for_api(state.api_level);
    let fg = status_bar_foreground(state.dark_backdrop);
    let cy = STATUS_BAR_H * 0.5;
    let baseline = cy + skin.status_clock_size * 0.35;

    // Material You eras inset the clock a little further.
    let clock_x = if skin.api <= 30 { 16.0 } else { 20.0 };
    fb.draw_text(state.time, clock_x, baseline, skin.status_clock_size, fg);

    if state.draw_cutout {
        let r = punch_hole_radius(width);
        fb.fill_circle(width * 0.5, cy, r, 0xFF05_070A);
        fb.fill_circle(width * 0.5, cy, r * 0.55, 0xFF16_202E);
        fb.fill_circle(
            width * 0.5 - r * 0.22,
            cy - r * 0.22,
            (r * 0.16).max(0.7),
            0xB3BF_E3FF,
        );
    }

    // Right cluster, laid out from the right edge: battery, then network.
    // Percent-inside eras get a wider pill so the digits can fit.
    let bat_w = if skin.battery_percent_inside {
        30.0
    } else {
        24.0
    };
    let bat_h = if skin.api <= 30 { 11.0 } else { 12.0 };
    let bat_x = width - 16.0 - bat_w;
    let bat_y = cy - bat_h * 0.5;
    let pct = state.battery_pct.min(100) as f32 / 100.0;
    let fill_color = if state.charging {
        0xFF22_C55E
    } else if state.battery_pct <= 20 {
        0xFFF5_9E0B
    } else {
        fg
    };

    let percent_text = format!("{}", state.battery_pct.min(100));
    let percent_size = 9.0;
    let percent_w = fb.measure_text(&percent_text, percent_size);
    let percent_inside = skin.battery_percent_inside && percent_w <= bat_w - 6.0;

    if skin.api <= 30 {
        // Android 11: classic outlined battery with an inset fill.
        fb.stroke_round_rect(bat_x, bat_y, bat_w, bat_h, 3.0, 1.0, fg);
        fb.fill_round_rect(bat_x + bat_w + 1.0, cy - 2.5, 2.0, 5.0, 1.0, fg);
        let fill_w = ((bat_w - 4.0) * pct).max(if pct > 0.0 { 2.0 } else { 0.0 });
        if fill_w > 0.0 {
            fb.fill_round_rect(
                bat_x + 2.0,
                bat_y + 2.0,
                fill_w,
                bat_h - 4.0,
                1.5,
                fill_color,
            );
        }
    } else {
        // Android 12+: filled pill — translucent track, solid level.
        let radius = bat_h * 0.5;
        fb.fill_round_rect_alpha(bat_x, bat_y, bat_w, bat_h, radius, with_alpha(fg, 0x40));
        fb.fill_round_rect(
            bat_x + bat_w + 1.0,
            cy - 2.5,
            2.0,
            5.0,
            1.0,
            with_alpha(fg, 0x99),
        );
        let fill_w = (bat_w * pct).max(if pct > 0.0 { bat_h * 0.6 } else { 0.0 });
        if fill_w > 0.0 {
            fb.fill_round_rect(bat_x, bat_y, fill_w.min(bat_w), bat_h, radius, fill_color);
        }
    }

    if percent_inside {
        // Digits sit on the fill when it covers the center, so pick
        // the contrasting side; on the track they use the foreground.
        let on_fill = pct >= 0.5 || state.charging;
        let text_color = if on_fill {
            status_bar_foreground(!state.dark_backdrop)
        } else {
            fg
        };
        fb.draw_text(
            &percent_text,
            bat_x + (bat_w - percent_w) * 0.5,
            cy + percent_size * 0.35,
            percent_size,
            text_color,
        );
    } else if state.charging {
        // Small bolt over the battery center.
        let (bx, by) = (bat_x + bat_w * 0.5, cy);
        let bolt = if skin.api <= 30 {
            0xFFFF_FFFF
        } else {
            status_bar_foreground(!state.dark_backdrop)
        };
        fb.draw_line(bx + 1.5, by - 4.0, bx - 2.0, by + 0.5, 1.6, bolt);
        fb.draw_line(bx - 2.0, by + 0.5, bx + 0.5, by + 0.5, 1.6, bolt);
        fb.draw_line(bx + 0.5, by + 0.5, bx - 1.5, by + 4.0, 1.6, bolt);
    }

    match state.network_label {
        Some(label) => {
            let label_size = if skin.api <= 30 {
                11.0
            } else if skin.api >= 35 {
                12.0
            } else {
                11.5
            };
            let lw = fb.measure_text(label, label_size);
            fb.draw_text(
                label,
                bat_x - 8.0 - lw,
                cy + label_size * 0.35,
                label_size,
                fg,
            );
        }
        None => {
            // Signal bars per era: sharp stepped bars on Android 11,
            // rounded bars on 12-13, wider pill bars from 14.
            let (bar_w, gap, radius, step) = if skin.api <= 30 {
                (3.0, 2.0, 0.5, 2.4)
            } else if skin.api >= 34 {
                (3.6, 1.8, 1.8, 2.0)
            } else {
                (3.2, 1.8, 1.2, 2.2)
            };
            let base_y = cy + 5.0;
            let total_w = bar_w * 4.0 + gap * 3.0;
            let sig_x0 = bat_x - 8.0 - total_w;
            for i in 0..4 {
                let bh = 4.0 + i as f32 * step;
                let bx = sig_x0 + i as f32 * (bar_w + gap);
                fb.fill_round_rect(bx, base_y - bh, bar_w, bh, radius, fg);
            }
            // Crisp Wi-Fi fan arc left of cellular bars on Android 12+ eras.
            if skin.api >= 31 {
                let wx = sig_x0 - 11.0;
                let wy = base_y - 1.5;
                fb.fill_circle(wx, wy, 1.4, fg);
                for (r, thick, half_deg) in [(4.2f32, 1.3f32, 46.0f32), (7.6, 1.3, 44.0)] {
                    let segs = 10;
                    for s in 0..segs {
                        let a0 = (-90.0 - half_deg + (2.0 * half_deg) * s as f32 / segs as f32)
                            .to_radians();
                        let a1 = (-90.0 - half_deg + (2.0 * half_deg) * (s + 1) as f32 / segs as f32)
                            .to_radians();
                        fb.draw_line(
                            wx + r * a0.cos(),
                            wy + r * a0.sin(),
                            wx + r * a1.cos(),
                            wy + r * a1.sin(),
                            thick,
                            fg,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_theme_text_is_readable() {
        // The audit bug: light menu, near-white text. Every text color
        // must clear WCAG AA (4.5) on panel, toolbar, and desk.
        for theme in [ChromeTheme::Dark, ChromeTheme::Light] {
            let p = theme.palette();
            for bg in [
                p.panel,
                p.toolbar,
                p.desk_top,
                p.desk_bottom,
                p.button_hover,
            ] {
                assert!(
                    contrast_ratio(p.text_primary, bg) >= 4.5,
                    "{theme:?} primary on {bg:#010x}: {}",
                    contrast_ratio(p.text_primary, bg)
                );
                assert!(
                    contrast_ratio(p.text_secondary, bg) >= 4.5,
                    "{theme:?} secondary on {bg:#010x}: {}",
                    contrast_ratio(p.text_secondary, bg)
                );
            }
            assert!(contrast_ratio(p.accent_text, p.accent) >= 4.5);
            assert!(contrast_ratio(p.accent_text, p.button_active) >= 4.5);
        }
    }

    #[test]
    fn bezel_is_proportional_and_slim() {
        assert!((bezel_thickness(412.0) - 11.5).abs() < 0.6);
        assert_eq!(bezel_thickness(200.0), 6.0); // floor
        assert_eq!(bezel_thickness(800.0), 12.0); // ceiling
        assert!(bezel_thickness(360.0) < bezel_thickness(412.0));
        // Always slimmer than the old flat 16px slab at phone sizes.
        assert!(bezel_thickness(412.0) < 16.0);
    }

    #[test]
    fn layout_one_toolbar_slim_bezel_one_camera() {
        let (win_w, win_h) = ChromeLayout::window_size_for(412.0, 915.0, 0.72, true);
        let layout = ChromeLayout::compute(win_w, win_h, 412.0, 915.0, true);
        assert_eq!(layout.toolbar.h, TOOLBAR_H);
        assert!(layout.bezel_thickness >= 6.0 && layout.bezel_thickness <= 12.0);
        // Screen sits inside the bezel, below the toolbar, inside window.
        assert!(layout.screen.x > layout.bezel.x);
        assert!(layout.bezel.y >= TOOLBAR_H);
        assert!(layout.bezel.x + layout.bezel.w <= win_w + 0.5);
        assert!(layout.bezel.y + layout.bezel.h <= win_h + 0.5);
        // Aspect preserved.
        let aspect = layout.screen.w / layout.screen.h;
        assert!((aspect - 412.0 / 915.0).abs() < 0.01);
        // Exactly one punch-hole, centered on the screen near its top.
        let (cx, cy, r) = layout.punch_hole.expect("portrait punch-hole");
        assert!((cx - layout.screen.center_x()).abs() < 0.5);
        assert!(cy > layout.screen.y && cy < layout.screen.y + 30.0);
        assert!((3.5..=6.0).contains(&r));
    }

    #[test]
    fn landscape_and_bezel_off_have_no_host_camera() {
        let land = ChromeLayout::compute(1000.0, 600.0, 915.0, 412.0, true);
        assert_eq!(land.punch_hole, None);
        let bare = ChromeLayout::compute(500.0, 1000.0, 412.0, 915.0, false);
        assert_eq!(bare.punch_hole, None);
        assert_eq!(bare.bezel_thickness, 0.0);
        assert_eq!(bare.bezel, bare.screen);
    }

    #[test]
    fn toolbar_buttons_are_icons_in_one_strip() {
        let layout = ChromeLayout::compute(500.0, 1000.0, 412.0, 915.0, true);
        for action in ToolbarAction::ALL {
            let rect = layout.toolbar_button(action);
            assert!(rect.y >= 0.0 && rect.y + rect.h <= TOOLBAR_H);
            assert_eq!(
                layout.toolbar_hit(rect.center_x(), rect.center_y()),
                Some(action)
            );
            assert!(!action.label().is_empty());
        }
        // Buttons do not overlap and stay inside the window.
        let first = layout.toolbar_button(ToolbarAction::Home);
        let last = layout.toolbar_button(ToolbarAction::Screenshot);
        assert!(first.x > 100.0, "title space kept: {}", first.x);
        assert!(last.x + last.w <= 500.0);
        assert_eq!(layout.toolbar_hit(250.0, 500.0), None);
    }

    #[test]
    fn guest_mapping_round_trips() {
        let layout = ChromeLayout::compute(500.0, 1000.0, 412.0, 915.0, true);
        let (gx, gy) = layout
            .to_guest(
                layout.screen.center_x(),
                layout.screen.center_y(),
                412.0,
                915.0,
            )
            .unwrap();
        assert!((gx - 206.0).abs() < 1.0 && (gy - 457.5).abs() < 1.0);
        // Bezel and toolbar points are not guest touches.
        assert_eq!(
            layout.to_guest(layout.bezel.x + 2.0, layout.bezel.y + 40.0, 412.0, 915.0),
            None
        );
        assert_eq!(layout.to_guest(250.0, 10.0, 412.0, 915.0), None);
    }

    #[test]
    fn draw_chrome_paints_toolbar_bezel_and_camera() {
        let (win_w, win_h) = ChromeLayout::window_size_for(412.0, 915.0, 0.72, true);
        let layout = ChromeLayout::compute(win_w, win_h, 412.0, 915.0, true);
        let mut fb = Framebuffer::new(win_w as u32, win_h as u32, 0xFF00_0000);
        draw_desk(&mut fb, ChromeTheme::Light);
        draw_toolbar(
            &mut fb,
            &layout,
            ChromeTheme::Light,
            "Pixel 7 · API 33",
            &[ToolbarAction::Bezel],
            None,
        );
        draw_bezel(&mut fb, &layout, ChromeTheme::Light);
        // Guest screen placeholder, then the one camera on top.
        fb.fill_round_rect(
            layout.screen.x,
            layout.screen.y,
            layout.screen.w,
            layout.screen.h,
            layout.screen_radius,
            0xFFEB_F1FF,
        );
        draw_punch_hole(&mut fb, &layout);
        let p = ChromeTheme::Light.palette();
        assert_eq!(fb.get_pixel(2, 2), p.toolbar);
        let (cx, cy, _) = layout.punch_hole.unwrap();
        assert_eq!(fb.get_pixel(cx as i32, cy as i32), 0xFF16_202E);
        // Bezel ring pixel (left edge center) is the dark frame color.
        let bx = (layout.bezel.x + layout.bezel_thickness * 0.5) as i32;
        let by = layout.bezel.center_y() as i32;
        assert_eq!(fb.get_pixel(bx, by), p.bezel);
    }

    #[test]
    fn light_menu_row_draws_dark_text_on_white() {
        let mut fb = Framebuffer::new(240, 80, 0xFFE9_ECF4);
        let panel = ChromeRect {
            x: 8.0,
            y: 8.0,
            w: 224.0,
            h: 64.0,
        };
        draw_menu_panel(&mut fb, ChromeTheme::Light, panel);
        draw_menu_row(
            &mut fb,
            ChromeTheme::Light,
            ChromeRect {
                x: 8.0,
                y: 12.0,
                w: 224.0,
                h: 28.0,
            },
            "Pixel 7",
            "412×915",
            false,
        );
        draw_menu_row(
            &mut fb,
            ChromeTheme::Light,
            ChromeRect {
                x: 8.0,
                y: 40.0,
                w: 224.0,
                h: 28.0,
            },
            "Pixel 9 Pro",
            "428×952",
            true,
        );
        // Panel corner is white; the unselected row contains dark text
        // pixels (anti-aliased glyphs, so count by luminance, not exact
        // color) instead of near-white text on white.
        assert_eq!(fb.get_pixel(16, 68), 0xFFFF_FFFF);
        let dark_text = (12..40)
            .flat_map(|y| (8..232).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let px = fb.get_pixel(x, y);
                let lum = 0.2126 * ((px >> 16) & 0xff) as f32
                    + 0.7152 * ((px >> 8) & 0xff) as f32
                    + 0.0722 * (px & 0xff) as f32;
                lum < 100.0
            })
            .count();
        assert!(dark_text > 20, "dark text pixels: {dark_text}");
    }

    #[test]
    fn status_bar_draws_without_cutout_by_default() {
        let mut fb = Framebuffer::new(412, 60, 0xFF10_1826);
        draw_status_bar(
            &mut fb,
            412.0,
            &StatusBarState {
                api_level: 33,
                time: "09:41",
                network_label: None,
                battery_pct: 80,
                charging: false,
                dark_backdrop: true,
                draw_cutout: false,
            },
        );
        // Center stays backdrop-colored: host owns the camera.
        assert_eq!(fb.get_pixel(206, 14), 0xFF10_1826);
        // Clock and battery painted something.
        assert!(fb.count_pixels_not(0xFF10_1826) > 100);

        // With cutout ownership, exactly the center is the lens.
        draw_status_bar(
            &mut fb,
            412.0,
            &StatusBarState {
                api_level: 30,
                time: "09:41",
                network_label: Some("5G"),
                battery_pct: 15,
                charging: true,
                dark_backdrop: false,
                draw_cutout: true,
            },
        );
        assert_eq!(fb.get_pixel(206, 14), 0xFF16_202E);
    }

    #[test]
    fn status_bar_look_changes_with_api_level() {
        let render = |api_level: u32| {
            let mut fb = Framebuffer::new(412, 60, 0xFF10_1826);
            draw_status_bar(
                &mut fb,
                412.0,
                &StatusBarState {
                    api_level,
                    time: "09:41",
                    network_label: None,
                    battery_pct: 82,
                    charging: false,
                    dark_backdrop: true,
                    draw_cutout: false,
                },
            );
            fb.pixels
        };
        let diff = |a: &[u32], b: &[u32]| a.iter().zip(b.iter()).filter(|(x, y)| x != y).count();
        // Classic outline (11) vs pill (12) vs percent-inside (15).
        assert!(diff(&render(30), &render(31)) > 50);
        assert!(diff(&render(31), &render(35)) > 50);
        assert!(diff(&render(30), &render(35)) > 50);
    }

    #[test]
    fn side_rail_fits_beside_bezel_without_overlap() {
        let (w, h) = ChromeLayout::window_size_with_rail(412.0, 915.0, 0.72, true);
        let lay = ChromeLayout::compute(w, h, 412.0, 915.0, true);
        let rail = lay.side_rail_rect().expect("rail visible with rail window size");
        assert!(rail.x >= lay.bezel.x + lay.bezel.w + 8.0);
        assert!(rail.x + rail.w <= lay.win_w - 4.0);
        for action in SideAction::ALL {
            let btn = lay.side_rail_button(action).expect("button exists");
            assert_eq!(lay.side_rail_hit(btn.center_x(), btn.center_y()), Some(action));
        }
        let mut fb = Framebuffer::new(w as u32, h as u32, 0xFF00_0000);
        draw_side_rail(&mut fb, &lay, ChromeTheme::Dark, Some(SideAction::Power));
        assert!(fb.count_pixels_not(0xFF00_0000) > 100);
    }
}
