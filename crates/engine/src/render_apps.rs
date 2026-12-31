//! Rendering routines for all built-in Material 3 Expressive system apps,
//! two-stage Notification Shade/Quick Settings, App Drawer, interactive
//! Recents carousel, Tablet Taskbar, context menu, and debug overlays.

use crate::app_state::{ClockTab, SettingsPage, SystemAppsState};
use crate::icons::*;
use crate::sensors::{NavMode, NetworkMode, SensorState};
use crate::shade::{ShadeStage, ShadeState};
use crate::timeutil::LocalClock;
use crate::{InstalledApp, SystemScreen};
use gfx::skin::{draw_icon_shape, AndroidSkin, QsStyle};
use gfx::Framebuffer;

/// Draw one built-in app icon in the era's icon shape. Themed-icon
/// eras (Android 13+) render every built-in as a monochrome tonal
/// tile (`accent_soft` fill, `accent` glyph); older eras keep the
/// app's full brand color with a white glyph.
#[allow(clippy::too_many_arguments)]
pub fn draw_builtin_icon(
    fb: &mut Framebuffer,
    cx: f32,
    cy: f32,
    r: f32,
    color: u32,
    kind: u8,
    label: &str,
    skin: &AndroidSkin,
) {
    draw_icon_shape(fb, cx, cy + 1.5, r, 0x3300_0000, skin);
    if skin.api == 33 || skin.api == 36 {
        // Sage/Forest/Mint/Cream palette matching Reference Image 2.
        let (tile, glyph) = match kind {
            0 | 11 => (0xFF0B_5D38, 0xFFFF_FFFF), // Settings, Phone: deep forest
            4 | 7 | 9 => (0xFFBF_E0C8, 0xFF0B_5D38), // Calc, Gallery, Messages: soft mint
            8 => (0xFFF5_CBCB, 0xFF5D_1B1B),      // Notes: soft blush
            3 | 5 | 6 | 10 => (0xFFFF_FFFF, 0xFF14_231B), // Clock, Files, Camera, Browser: white
            _ => (0xFF0B_5D38, 0xFFFF_FFFF),
        };
        draw_icon_shape(fb, cx, cy, r, tile, skin);
        draw_app_glyph(fb, cx, cy, kind, label, glyph);
    } else if skin.themed_icons {
        draw_icon_shape(fb, cx, cy, r, skin.accent_soft, skin);
        draw_app_glyph(fb, cx, cy, kind, label, skin.accent);
    } else {
        draw_icon_shape(fb, cx, cy, r, color, skin);
        let glyph = if kind == 8 { 0xFF0F_172A } else { 0xFFFF_FFFF };
        draw_app_glyph(fb, cx, cy, kind, label, glyph);
    }
}

/// Draw one circular dock icon matching Reference Image 2's 4 circular bottom buttons.
pub fn draw_sage_dock_icon(
    fb: &mut Framebuffer,
    cx: f32,
    cy: f32,
    r: f32,
    kind: u8,
    label: &str,
) {
    fb.fill_circle(cx, cy + 1.8, r, 0x3800_0000);
    let (tile, glyph) = match kind {
        11 => (0xFF0B_5D38, 0xFFFF_FFFF), // Phone: forest
        9 => (0xFFBF_E0C8, 0xFF0B_5D38),  // Messages: mint
        10 => (0xFFFF_FFFF, 0xFF0B_5D38), // Browser: white w/ forest globe
        6 => (0xFFFF_FFFF, 0xFF14_231B),  // Camera: white w/ charcoal lens
        _ => (0xFFFF_FFFF, 0xFF14_231B),
    };
    fb.fill_circle(cx, cy, r, tile);
    draw_app_glyph(fb, cx, cy, kind, label, glyph);
}

pub const STATUS_BAR_H: f32 = gfx::chrome::STATUS_BAR_H;
pub const NAV_BAR_H: f32 = 32.0;

pub fn palette(dark: bool) -> (u32, u32, u32, u32, u32, u32) {
    if dark {
        (
            0xFF0E1117, // bg
            0xFF191D26, // card
            0x26FFFFFF, // border
            0xFF262C3A, // sep
            0xFFF8FAFC, // fg
            0xFF94A3B8, // muted
        )
    } else {
        (
            0xFFF3F5FA, // bg
            0xFFFFFFFF, // card
            0x14000000, // border
            0xFFE6EAF2, // sep
            0xFF0F172A, // fg
            0xFF64748B, // muted
        )
    }
}

/// Draw the guest status bar via `gfx::chrome::draw_status_bar` (the
/// single tidy implementation: clock, network, battery on one line).
///
/// `draw_cutout` decides who owns the punch-hole camera: pass `false`
/// when the host chrome draws it (bezel shown) so exactly one camera
/// is visible, `true` when the guest owns it (bezel off / headless).
/// Non-overlay bars (inside system apps) keep the dark strip behind
/// the content; overlay bars sit directly on the wallpaper.
#[allow(clippy::too_many_arguments)]
pub fn draw_status_bar_ex(
    fb: &mut Framebuffer,
    w: f32,
    overlay_on_wallpaper: bool,
    dark: bool,
    draw_cutout: bool,
    sensors: &SensorState,
    clock: &LocalClock,
    api_level: u32,
) {
    if !overlay_on_wallpaper {
        fb.fill_rect(0.0, 0.0, w, STATUS_BAR_H, 0xFF14161D);
    }
    let time_str = sensors
        .override_time
        .clone()
        .unwrap_or_else(|| clock.hh_mm());
    // Wi-Fi shows as signal bars; other modes as their label. The
    // non-overlay strip is always dark, so its backdrop is dark even
    // in the light theme.
    let network_label = match sensors.network {
        NetworkMode::Wifi => None,
        NetworkMode::Offline => Some("Off"),
        other => Some(other.as_str()),
    };
    gfx::chrome::draw_status_bar(
        fb,
        w,
        &gfx::chrome::StatusBarState {
            time: &time_str,
            network_label,
            battery_pct: sensors.battery_pct,
            charging: sensors.battery_charging,
            dark_backdrop: dark || !overlay_on_wallpaper,
            draw_cutout,
            api_level,
        },
    );

    // Status indicators next to the clock (DND / low power), in the
    // same foreground the status bar just used.
    let fg = gfx::chrome::status_bar_foreground(dark || !overlay_on_wallpaper);
    let mut lx = 64.0;
    if sensors.dnd {
        draw_moon_icon(fb, lx, STATUS_BAR_H * 0.5, fg);
        lx += 16.0;
    }
    if sensors.low_power {
        draw_bolt_icon(fb, lx, STATUS_BAR_H * 0.5, 0xFFF59E0B);
    }
}

pub fn draw_nav_bar(
    fb: &mut Framebuffer,
    w: f32,
    h: f32,
    dark: bool,
    nav_mode: NavMode,
    skin: &AndroidSkin,
) {
    match nav_mode {
        NavMode::Gesture => {
            // Pill width comes from the skin; its weight grows with
            // the era (light Android 11 bar, bolder later bars).
            let pill_w = skin.nav_pill_width;
            let pill_h = match &skin.qs_style {
                QsStyle::CompactTiles => 4.0,
                QsStyle::LargePills => 4.5,
                QsStyle::TonalPills => 5.0,
            };
            let pill_col = if dark { 0xCCFF_FFFF } else { 0x880F_172A };
            fb.fill_round_rect_alpha(
                w * 0.5 - pill_w * 0.5,
                h - 6.0 - pill_h,
                pill_w,
                pill_h,
                pill_h * 0.5,
                pill_col,
            );
        }
        NavMode::ThreeButton => {
            let nav_y = h - NAV_BAR_H;
            let nav_cy = nav_y + NAV_BAR_H * 0.5;
            // Android 11 keeps the classic solid-black bar; from
            // Android 12 the bar follows the theme instead.
            let (bar_bg, icon) = if skin.api <= 30 {
                (0xFF00_0000, 0xFFFF_FFFF)
            } else if dark {
                (0xFF1A_1D24, 0xFFE2_E8F0)
            } else {
                (0xFFF1_F5F9, 0xFF0F_172A)
            };
            fb.fill_rect(0.0, nav_y, w, h, bar_bg);
            let bx = w / 6.0;
            fb.draw_line(bx + 5.0, nav_cy - 6.0, bx - 5.0, nav_cy, 2.0, icon);
            fb.draw_line(bx - 5.0, nav_cy, bx + 5.0, nav_cy + 6.0, 2.0, icon);
            fb.draw_line(bx + 5.0, nav_cy - 6.0, bx + 5.0, nav_cy + 6.0, 2.0, icon);
            fb.stroke_circle(w * 0.5, nav_cy, 6.8, 2.0, icon);
            fb.stroke_round_rect(
                w * 5.0 / 6.0 - 6.0,
                nav_cy - 6.0,
                12.0,
                12.0,
                2.5,
                2.0,
                icon,
            );
        }
    }
}

pub fn draw_tablet_taskbar(fb: &mut Framebuffer, w: f32, h: f32, dark: bool, skin: &AndroidSkin) {
    if w < 600.0 {
        return;
    }
    let bar_w = 340.0f32.min(w - 40.0);
    let bx = (w - bar_w) * 0.5;
    let by = h - 66.0;
    fb.fill_round_rect_alpha(
        bx,
        by,
        bar_w,
        52.0,
        24.0,
        if dark { 0xDD181C26 } else { 0xDDF8FAFC },
    );
    fb.stroke_round_rect(
        bx,
        by,
        bar_w,
        52.0,
        24.0,
        1.0,
        if dark { 0x33FFFFFF } else { 0x1F000000 },
    );
    // (color, glyph kind, label) matching `draw_app_glyph` kinds.
    let items: [(u32, u8, &str); 6] = [
        (0xFF1E293B, 6, "Camera"),
        (0xFFF59E0B, 5, "Files"),
        (0xFF0EA5E9, 7, "Gallery"),
        (0xFFFACC15, 8, "Notes"),
        (0xFF10B981, 10, "Browser"),
        (0xFF475569, 0, "Settings"),
    ];
    let step = bar_w / items.len() as f32;
    for (i, (col, kind, label)) in items.iter().enumerate() {
        let cx = bx + (i as f32 + 0.5) * step;
        let cy = by + 26.0;
        draw_builtin_icon(fb, cx, cy, 17.0, *col, *kind, label, skin);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_shade_overlay(
    fb: &mut Framebuffer,
    w: f32,
    h: f32,
    dark: bool,
    qs_wifi: bool,
    qs_bt: bool,
    qs_airplane: bool,
    sensors: &SensorState,
    shade: &ShadeState,
    clock: &LocalClock,
    slide_t: f32,
    skin: &AndroidSkin,
) {
    let (_, _, _, _, fg, muted) = palette(dark);
    let accent = skin.accent;
    let panel_bg = if dark { 0xF711_1520 } else { 0xF7F3_F5FA };
    let card_bg = if dark { 0xFF1D_2332 } else { 0xFFFFFFFF };
    let inactive_bg = if dark { 0xFF23_2938 } else { 0xFFE2_E8F0 };
    let scrim_a = (0x88 as f32 * slide_t) as u8;
    fb.fill_rect(0.0, 0.0, w, h, (scrim_a as u32) << 24);

    let compact = matches!(&skin.qs_style, QsStyle::CompactTiles);
    let tonal = matches!(&skin.qs_style, QsStyle::TonalPills);
    let full_qs = shade.stage == ShadeStage::QuickSettings;
    let landscape = w > h;
    let target_h = if full_qs {
        if landscape {
            274.0
        } else if compact {
            // Three rows of compact tiles + footer.
            388.0f32.min(h * 0.80)
        } else {
            378.0f32.min(h * 0.78)
        }
    } else {
        (164.0 + shade.items.len().min(3) as f32 * 64.0).min(h * 0.78)
    };
    let y_off = -target_h * (1.0 - slide_t);

    let panel_r = (skin.notif_radius * 1.4).clamp(18.0, 32.0);
    fb.fill_round_rect_alpha(8.0, 8.0 + y_off, w - 16.0, target_h, panel_r, panel_bg);
    fb.stroke_round_rect(
        8.0,
        8.0 + y_off,
        w - 16.0,
        target_h,
        panel_r,
        1.0,
        if dark { 0x26FFFFFF } else { 0x18000000 },
    );

    let header = format!(
        "{}  ·  {}  ·  {}%",
        clock.hh_mm(),
        clock.short_date(),
        sensors.battery_pct
    );
    fb.draw_text(&header, 26.0, 36.0 + y_off, 12.5, fg);
    let act_lbl = if full_qs { "Done" } else { "Expand" };
    let aw = fb.measure_text(act_lbl, 12.0);
    let act_fg = if dark { 0xFFBF_E0C8 } else { accent };
    fb.draw_text(act_lbl, w - aw - 26.0, 36.0 + y_off, 12.0, act_fg);

    // Brightness slider; its corner follows the era's tile radius.
    let by = 52.0 + y_off;
    let slider_r = skin.tile_radius.min(14.0);
    fb.fill_round_rect(
        22.0,
        by,
        w - 44.0,
        28.0,
        slider_r,
        if dark { 0xFF25_2B3B } else { 0xFFE2_E8F0 },
    );
    let fill_w = ((w - 44.0) * sensors.brightness).max(34.0);
    fb.fill_round_rect(22.0, by, fill_w, 28.0, slider_r, accent);
    draw_sun_icon(fb, 38.0, by + 14.0, 0xFFFFFFFF);

    // Active-tile colors per era: compact/large-pill eras fill the
    // tile with the solid accent, tonal-pill eras use an accent_soft
    // fill with accent glyphs.
    let tile_colors = |active: bool| -> (u32, u32, u32) {
        if !active {
            (inactive_bg, fg, muted)
        } else if tonal {
            // accent_soft is a light tonal container in every theme,
            // so its text is dark ink with an accent sub-label.
            (skin.accent_soft, 0xFF1F_1B2E, accent)
        } else {
            (accent, 0xFFFFFFFF, 0xCCFFFFFF)
        }
    };
    let tile_icon_color = |active: bool, tfg: u32| -> u32 {
        if active && tonal {
            accent
        } else {
            tfg
        }
    };

    if full_qs {
        // CompactTiles (Android 11): small tiles, 3 columns, icon
        // over label. Pill eras: large pills, 2 columns, icon beside
        // the label.
        let cols: usize = if landscape {
            4
        } else if compact {
            3
        } else {
            2
        };
        let tiles: [(&str, &str, bool, u8); 8] = [
            ("Wi-Fi", if qs_wifi { "On" } else { "Off" }, qs_wifi, 0),
            ("Bluetooth", if qs_bt { "On" } else { "Off" }, qs_bt, 1),
            ("Dark theme", if dark { "On" } else { "Off" }, dark, 2),
            (
                "Rotate",
                if landscape { "Land" } else { "Port" },
                landscape,
                3,
            ),
            (
                "Airplane",
                if qs_airplane { "On" } else { "Off" },
                qs_airplane,
                4,
            ),
            (
                "DND",
                if sensors.dnd { "On" } else { "Off" },
                sensors.dnd,
                6,
            ),
            (
                "Saver",
                if sensors.low_power { "On" } else { "Off" },
                sensors.low_power,
                7,
            ),
            ("Settings", "Open", false, 5),
        ];
        let gap = 10.0;
        let tw = (w - 44.0 - gap * (cols - 1) as f32) / cols as f32;
        let th = if compact { 66.0 } else { 48.0 };
        for (i, (title, sub, active, kind)) in tiles.iter().enumerate() {
            let col = (i % cols) as f32;
            let row = (i / cols) as f32;
            let tx = 22.0 + col * (tw + gap);
            let ty = 94.0 + y_off + row * (th + gap);
            let (bg, tfg, sfg) = tile_colors(*active);
            let ifg = tile_icon_color(*active, tfg);
            fb.fill_round_rect(tx, ty, tw, th, skin.tile_radius, bg);
            let (icx, icy) = if compact {
                (tx + tw * 0.5, ty + 24.0)
            } else {
                (tx + 22.0, ty + th * 0.5)
            };
            if compact {
                // Icon sits in its own circle, Android 11 style.
                fb.fill_circle(
                    icx,
                    icy,
                    15.0,
                    if *active {
                        0x33FF_FFFF
                    } else if dark {
                        0xFF2D_3548
                    } else {
                        0xFFFFFFFF
                    },
                );
            }
            match kind {
                0 => draw_wifi_icon(fb, icx, icy, ifg),
                1 => draw_bt_icon(fb, icx, icy, ifg),
                2 => fb.fill_circle(icx, icy, 6.2, ifg),
                3 => fb.stroke_round_rect(icx - 5.5, icy - 7.0, 11.0, 14.0, 2.0, 1.6, ifg),
                4 => draw_plane_icon(fb, icx, icy, ifg),
                6 => draw_moon_icon(fb, icx, icy, ifg),
                7 => draw_bolt_icon(fb, icx, icy, ifg),
                _ => draw_gear_icon_sm(fb, icx, icy, ifg),
            }
            if compact {
                let lw = fb.measure_text(title, 10.5);
                fb.draw_text(title, tx + (tw - lw) * 0.5, ty + 54.0, 10.5, tfg);
            } else {
                fb.draw_text(title, tx + 40.0, ty + 21.0, 11.5, tfg);
                fb.draw_text(sub, tx + 40.0, ty + 35.5, 9.8, sfg);
            }
        }
    } else {
        // Stage 1: compact 4-icon QS strip + notification cards.
        // Tile shape and active color still follow the era.
        let qs_cols = 4;
        let gap = 8.0;
        let cw = (w - 44.0 - gap * (qs_cols - 1) as f32) / qs_cols as f32;
        for (i, (active, kind)) in [(qs_wifi, 0), (qs_bt, 1), (dark, 2), (sensors.dnd, 3)]
            .iter()
            .enumerate()
        {
            let tx = 22.0 + i as f32 * (cw + gap);
            let ty = 92.0 + y_off;
            let (bg, tfg, _) = tile_colors(*active);
            let col = tile_icon_color(*active, tfg);
            fb.fill_round_rect(tx, ty, cw, 38.0, skin.tile_radius.min(19.0), bg);
            let icx = tx + cw * 0.5;
            let icy = ty + 19.0;
            match kind {
                0 => draw_wifi_icon(fb, icx, icy, col),
                1 => draw_bt_icon(fb, icx, icy, col),
                2 => fb.fill_circle(icx, icy, 6.0, col),
                _ => draw_moon_icon(fb, icx, icy, col),
            }
        }
        let mut ny = 144.0 + y_off;
        if shade.items.is_empty() {
            let msg = "No notifications";
            let mw = fb.measure_text(msg, 12.0);
            fb.draw_text(msg, (w - mw) * 0.5, ny + 26.0, 12.0, muted);
        } else {
            for (i, n) in shade.items.iter().take(3).enumerate() {
                let ry = ny + i as f32 * 60.0;
                fb.fill_round_rect(18.0, ry, w - 36.0, 52.0, skin.notif_radius, card_bg);
                fb.fill_circle(36.0, ry + 26.0, 10.0, n.accent);
                fb.draw_text(&n.title, 54.0, ry + 22.0, 12.0, fg);
                let tw = fb.measure_text(&n.time_label, 9.5);
                fb.draw_text(&n.time_label, w - 30.0 - tw, ry + 22.0, 9.5, muted);
                let mut body = n.body.clone();
                while fb.measure_text(&body, 10.5) > w - 104.0 && body.chars().count() > 4 {
                    body.pop();
                }
                fb.draw_text(&body, 54.0, ry + 39.0, 10.5, muted);
            }
            ny += shade.items.len().min(3) as f32 * 60.0;
            let clr = "Clear all";
            let cw = fb.measure_text(clr, 11.0);
            fb.draw_text(
                clr,
                w - cw - 24.0,
                (ny + 8.0).min(target_h - 14.0 + y_off),
                11.0,
                accent,
            );
        }
    }
    // Full QS footer bar (Settings + Power shortcuts)
    if full_qs {
        let fy = target_h + y_off - 42.0;
        let btn_bg = if dark { 0xFF23_2938 } else { 0xFFE2_E8F0 };
        fb.fill_round_rect(w - 104.0, fy, 36.0, 28.0, 14.0, btn_bg);
        draw_gear_icon_sm(fb, w - 86.0, fy + 14.0, fg);
        fb.fill_round_rect(w - 58.0, fy, 36.0, 28.0, 14.0, btn_bg);
        draw_power_icon(fb, w - 40.0, fy + 14.0, fg);
        fb.draw_text(
            &format!("{} · API {}", skin.era, skin.api),
            24.0,
            fy + 18.0,
            10.5,
            muted,
        );
    }
    // Drag handle pill at bottom of shade
    fb.fill_round_rect_alpha(
        w * 0.5 - 24.0,
        target_h + y_off - 4.0,
        48.0,
        4.0,
        2.0,
        muted,
    );
}

pub fn draw_heads_up(
    fb: &mut Framebuffer,
    w: f32,
    dark: bool,
    shade: &ShadeState,
    skin: &AndroidSkin,
) {
    let Some((notif, at)) = &shade.heads_up else {
        return;
    };
    let elapsed = at.elapsed().as_secs_f32();
    if elapsed >= 3.5 {
        return;
    }
    // Slide down with gentle overshoot (260ms), slide back up on dismiss (220ms).
    let enter_raw = (elapsed / 0.26).clamp(0.0, 1.0);
    let enter_e = {
        let s = enter_raw - 1.0;
        s * s * (2.4 * s + 1.4) + 1.0
    };
    let exit_t = ((3.5 - elapsed) / 0.22).clamp(0.0, 1.0);
    let slide = enter_e.min(exit_t);
    let (_, card, border, _, fg, muted) = palette(dark);
    let target_y = STATUS_BAR_H + 8.0;
    let y = target_y - (1.0 - slide) * 76.0;
    let card_a = ((0xF2 as f32 * exit_t) as u32) << 24;
    fb.fill_round_rect_alpha(
        12.0,
        y,
        w - 24.0,
        56.0,
        skin.notif_radius,
        (card & 0x00FF_FFFF) | card_a,
    );
    fb.stroke_round_rect(12.0, y, w - 24.0, 56.0, skin.notif_radius, 1.0, border);
    fb.fill_circle(34.0, y + 28.0, 12.0, notif.accent);
    fb.draw_text(
        &format!("{} · {}", notif.app, notif.title),
        54.0,
        y + 24.0,
        12.0,
        fg,
    );
    fb.draw_text(&notif.body, 54.0, y + 41.0, 10.5, muted);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_app_drawer(
    fb: &mut Framebuffer,
    w: f32,
    h: f32,
    dark: bool,
    apps: &SystemAppsState,
    installed: &[InstalledApp],
    progress: f32,
    skin: &AndroidSkin,
) {
    let (bg, card, border, _, fg, muted) = palette(dark);
    let y_off = (h * 0.65) * (1.0 - progress);
    fb.fill_rect(0.0, y_off, w, h, (bg & 0x00FF_FFFF) | 0xF400_0000);
    // Search box inside drawer
    let sy = STATUS_BAR_H + 14.0 + y_off;
    fb.fill_round_rect(16.0, sy, w - 32.0, 38.0, 19.0, card);
    fb.stroke_round_rect(16.0, sy, w - 32.0, 38.0, 19.0, 0.9, border);
    draw_search_icon(fb, 35.0, sy + 19.0, skin.accent);
    let q_shown = if apps.search_query.is_empty() {
        "Search all apps..."
    } else {
        apps.search_query.as_str()
    };
    fb.draw_text(
        q_shown,
        52.0,
        sy + 24.0,
        12.5,
        if apps.search_query.is_empty() {
            muted
        } else {
            fg
        },
    );

    let all_items = drawer_entries(installed, &apps.search_query);
    let cols: usize = if w > h { 5 } else { 4 };
    let cw = (w - 24.0) / cols as f32;
    let start_y = sy + 58.0 - apps.drawer_scroll;
    for (i, (label, color, kind, _)) in all_items.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let cx = 12.0 + col as f32 * cw + cw * 0.5;
        let cy = start_y + row as f32 * 86.0 + 24.0;
        if cy < sy + 30.0 || cy > h - 18.0 {
            continue;
        }
        // Installed apps (kind 99) take the era accent; built-ins
        // keep their brand color unless themed icons apply.
        let base = if *kind == 99 { skin.accent } else { *color };
        draw_builtin_icon(fb, cx, cy, 23.0, base, *kind, label, skin);
        let lw = fb.measure_text(label, 10.5);
        fb.draw_text(label, cx - lw * 0.5, cy + 38.0, 10.5, fg);
    }
}

pub fn drawer_entries(installed: &[InstalledApp], query: &str) -> Vec<(String, u32, u8, String)> {
    // Same AOSP app set as the home grid, from the one registry, so
    // Home and the drawer can never drift apart.
    let mut items: Vec<(String, u32, u8, String)> = crate::home::HOME_APP_INDICES
        .iter()
        .map(|&i| {
            let a = &crate::home::BUILTIN_HOME_APPS[i];
            (
                a.label.to_string(),
                a.color,
                a.kind,
                a.target_id.to_string(),
            )
        })
        .collect();
    for app in installed {
        let lbl = app
            .info
            .application_label
            .clone()
            .unwrap_or_else(|| app.info.package.clone());
        items.push((lbl, 0xFF6366F1, 99, format!("apk:{}", app.info.package)));
    }
    let q = query.trim().to_ascii_lowercase();
    if !q.is_empty() {
        items.retain(|(l, _, _, _)| l.to_ascii_lowercase().contains(&q));
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    items
}

pub fn draw_app_glyph(fb: &mut Framebuffer, cx: f32, cy: f32, kind: u8, label: &str, col: u32) {
    match kind {
        0 => draw_gear_icon(fb, cx, cy, col),
        1 => draw_info_icon(fb, cx, cy, col),
        3 => draw_clock_icon(fb, cx, cy, col),
        4 => draw_calc_icon(fb, cx, cy, col),
        5 => draw_files_icon(fb, cx, cy, col),
        6 => draw_camera_icon(fb, cx, cy, col),
        7 => draw_gallery_icon(fb, cx, cy, col),
        8 => draw_notes_icon(fb, cx, cy, col),
        9 => draw_messages_icon(fb, cx, cy, col),
        10 => draw_browser_icon(fb, cx, cy, col),
        11 => draw_phone_icon(fb, cx, cy, col),
        _ => {
            let init: String = label.chars().take(1).collect();
            let iw = fb.measure_text(&init, 19.0);
            fb.draw_text(&init, cx - iw * 0.5, cy + 7.0, 19.0, col);
        }
    }
}

pub fn draw_recents_carousel(
    fb: &mut Framebuffer,
    w: f32,
    h: f32,
    dark: bool,
    apps: &SystemAppsState,
) {
    let (_, card, border, _, fg, muted) = palette(dark);
    fb.fill_rect(0.0, 0.0, w, h, 0xAA0A_0D14);
    fb.draw_text("Recents", 20.0, STATUS_BAR_H + 34.0, 20.0, 0xFFFFFFFF);
    if !apps.recent_cards.is_empty() {
        let clr = "Clear all";
        let cw = fb.measure_text(clr, 12.0);
        fb.fill_round_rect_alpha(
            w - cw - 36.0,
            STATUS_BAR_H + 16.0,
            cw + 20.0,
            28.0,
            14.0,
            0x44FFFFFF,
        );
        fb.draw_text(clr, w - cw - 26.0, STATUS_BAR_H + 34.0, 12.0, 0xFFFFFFFF);
    }

    if apps.recent_cards.is_empty() {
        let msg = "No recent apps yet";
        let mw = fb.measure_text(msg, 14.0);
        fb.draw_text(msg, (w - mw) * 0.5, h * 0.48, 14.0, muted);
        return;
    }

    let card_w = (w * 0.58).clamp(180.0, 260.0);
    let card_h = (h * 0.56).clamp(240.0, 440.0);
    let cy = (h - card_h) * 0.5;
    for (i, rc) in apps.recent_cards.iter().take(4).enumerate() {
        let cx = (w - card_w) * 0.5 + i as f32 * (card_w + 18.0);
        if cx > w {
            break;
        }
        fb.draw_text(&rc.title, cx + 8.0, cy - 10.0, 13.0, 0xFFFFFFFF);
        fb.fill_round_rect(cx, cy, card_w, card_h, 22.0, card);
        if let Some((tw, th, ref px)) = rc.thumb {
            fb.draw_bitmap_scaled(px, tw, th, cx + 4.0, cy + 4.0, card_w - 8.0, card_h - 8.0);
        } else {
            let lbl = &rc.title;
            let lw = fb.measure_text(lbl, 16.0);
            fb.draw_text(lbl, cx + (card_w - lw) * 0.5, cy + card_h * 0.5, 16.0, fg);
        }
        fb.stroke_round_rect(cx, cy, card_w, card_h, 22.0, 1.2, border);
    }
    let hint = "Swipe up on a card to close · Tap to open";
    let hw = fb.measure_text(hint, 11.0);
    fb.draw_text(hint, (w - hw) * 0.5, h - 54.0, 11.0, 0xCCFFFFFF);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_settings_hierarchical(
    fb: &mut Framebuffer,
    w: f32,
    dark: bool,
    device_name: &str,
    api: u32,
    sensors: &SensorState,
    apps: &SystemAppsState,
    res: (u32, u32),
) {
    let (_, card, border, sep, fg, muted) = palette(dark);
    let accent = 0xFF6366F1;
    let card_x = 14.0;
    let card_w = w - 28.0;
    let top = STATUS_BAR_H + 56.0 - apps.settings_scroll;

    let heading = match apps.settings_page {
        SettingsPage::Root => "Settings",
        SettingsPage::Network => "< Network & internet",
        SettingsPage::Display => "< Display",
        SettingsPage::Sound => "< Sound & vibration",
        SettingsPage::Battery => "< Battery",
        SettingsPage::Developer => "< Developer options",
    };
    fb.draw_text(heading, 18.0, STATUS_BAR_H + 38.0, 22.0, fg);

    match apps.settings_page {
        SettingsPage::Root => {
            let rows: [(&str, &str, u32); 6] = [
                ("Network & internet", sensors.network.as_str(), 0xFF0EA5E9),
                (
                    "Display",
                    if dark { "Dark theme" } else { "Light theme" },
                    0xFF6366F1,
                ),
                (
                    "Sound & vibration",
                    if sensors.muted { "Muted" } else { "Normal" },
                    0xFF10B981,
                ),
                ("Battery", &format!("{}%", sensors.battery_pct), 0xFFF59E0B),
                ("Developer options", "FPS · Slow anim · Bounds", 0xFFEC4899),
                ("About emulated device", device_name, 0xFF0D9488),
            ];
            let ch = rows.len() as f32 * 56.0;
            fb.fill_round_rect(card_x, top, card_w, ch, 22.0, card);
            fb.stroke_round_rect(card_x, top, card_w, ch, 22.0, 1.0, border);
            for (i, (title, sub, chip)) in rows.iter().enumerate() {
                let ry = top + i as f32 * 56.0;
                if i > 0 {
                    fb.fill_rect(card_x + 54.0, ry, card_x + card_w - 14.0, ry + 1.0, sep);
                }
                fb.fill_circle(card_x + 28.0, ry + 28.0, 14.0, *chip);
                let icx = card_x + 28.0;
                let icy = ry + 28.0;
                match i {
                    0 => draw_wifi_icon(fb, icx, icy - 1.5, 0xFFFFFFFF),
                    1 => draw_sun_icon(fb, icx, icy, 0xFFFFFFFF),
                    2 => draw_speaker_icon(fb, icx, icy, 0xFFFFFFFF),
                    3 => draw_bolt_icon(fb, icx, icy, 0xFFFFFFFF),
                    4 => draw_code_icon(fb, icx, icy, 0xFFFFFFFF),
                    _ => draw_info_icon(fb, icx, icy, 0xFFFFFFFF),
                }
                fb.draw_text(title, card_x + 52.0, ry + 24.0, 13.5, fg);
                fb.draw_text(sub, card_x + 52.0, ry + 41.0, 10.5, muted);
                draw_chevron_right(fb, card_x + card_w - 20.0, icy, muted);
            }
        }
        SettingsPage::Network => {
            fb.fill_round_rect(card_x, top, card_w, 108.0, 22.0, card);
            fb.draw_text("Network profile", card_x + 18.0, top + 32.0, 13.5, fg);
            let nw = sensors.network.as_str();
            let lw = fb.measure_text(nw, 12.5);
            fb.draw_text(nw, card_x + card_w - 18.0 - lw, top + 32.0, 12.5, accent);
            fb.fill_rect(
                card_x + 18.0,
                top + 54.0,
                card_x + card_w - 18.0,
                top + 55.0,
                sep,
            );
            fb.draw_text("GPS location", card_x + 18.0, top + 86.0, 13.5, fg);
            let gw = fb.measure_text(&sensors.gps_label, 12.0);
            fb.draw_text(
                &sensors.gps_label,
                card_x + card_w - 18.0 - gw,
                top + 86.0,
                12.0,
                muted,
            );
        }
        SettingsPage::Display => {
            let wall_names = ["Aurora", "Ocean", "Sunset", "Slate"];
            let rows_h = 264.0;
            fb.fill_round_rect(card_x, top, card_w, rows_h, 22.0, card);
            fb.draw_text("Dark theme", card_x + 18.0, top + 32.0, 13.5, fg);
            draw_m3_switch(fb, card_x + card_w - 60.0, top + 14.0, dark, accent);
            fb.fill_rect(
                card_x + 18.0,
                top + 52.0,
                card_x + card_w - 18.0,
                top + 53.0,
                sep,
            );
            fb.draw_text("Wallpaper preset", card_x + 18.0, top + 84.0, 13.5, fg);
            let wn = wall_names[(sensors.wallpaper_id as usize) % 4];
            let ww = fb.measure_text(wn, 12.5);
            fb.draw_text(wn, card_x + card_w - 18.0 - ww, top + 84.0, 12.5, accent);
            fb.fill_rect(
                card_x + 18.0,
                top + 104.0,
                card_x + card_w - 18.0,
                top + 105.0,
                sep,
            );
            fb.draw_text("Navigation mode", card_x + 18.0, top + 136.0, 13.5, fg);
            let nm = match sensors.nav_mode {
                NavMode::Gesture => "Gestures",
                NavMode::ThreeButton => "3-Button",
            };
            let nmw = fb.measure_text(nm, 12.5);
            fb.draw_text(nm, card_x + card_w - 18.0 - nmw, top + 136.0, 12.5, accent);
            fb.fill_rect(
                card_x + 18.0,
                top + 156.0,
                card_x + card_w - 18.0,
                top + 157.0,
                sep,
            );
            fb.draw_text("Orientation", card_x + 18.0, top + 188.0, 13.5, fg);
            let ori = if res.0 > res.1 {
                "Landscape"
            } else {
                "Portrait"
            };
            let ow = fb.measure_text(ori, 12.5);
            fb.draw_text(ori, card_x + card_w - 18.0 - ow, top + 188.0, 12.5, muted);
            fb.fill_rect(
                card_x + 18.0,
                top + 208.0,
                card_x + card_w - 18.0,
                top + 209.0,
                sep,
            );
            fb.draw_text("Always-On Display", card_x + 18.0, top + 240.0, 13.5, fg);
            draw_m3_switch(
                fb,
                card_x + card_w - 60.0,
                top + 222.0,
                sensors.aod_enabled,
                accent,
            );
        }
        SettingsPage::Sound => {
            fb.fill_round_rect(card_x, top, card_w, 160.0, 22.0, card);
            fb.draw_text("Mute all sounds", card_x + 18.0, top + 34.0, 13.5, fg);
            draw_m3_switch(
                fb,
                card_x + card_w - 60.0,
                top + 16.0,
                sensors.muted,
                accent,
            );
            fb.fill_rect(
                card_x + 18.0,
                top + 54.0,
                card_x + card_w - 18.0,
                top + 55.0,
                sep,
            );
            fb.draw_text("Do Not Disturb", card_x + 18.0, top + 86.0, 13.5, fg);
            draw_m3_switch(fb, card_x + card_w - 60.0, top + 68.0, sensors.dnd, accent);
            fb.fill_rect(
                card_x + 18.0,
                top + 106.0,
                card_x + card_w - 18.0,
                top + 107.0,
                sep,
            );
            fb.draw_text("Ring / Alarm volume", card_x + 18.0, top + 138.0, 13.5, fg);
            let vl = format!("{}/{} ", sensors.ring_volume, sensors.alarm_volume);
            let vw = fb.measure_text(&vl, 12.5);
            fb.draw_text(&vl, card_x + card_w - 18.0 - vw, top + 138.0, 12.5, muted);
        }
        SettingsPage::Battery => {
            fb.fill_round_rect(card_x, top, card_w, 160.0, 22.0, card);
            fb.draw_text("Battery level", card_x + 18.0, top + 34.0, 13.5, fg);
            let bv = format!(
                "{}% ({})",
                sensors.battery_pct,
                if sensors.battery_charging {
                    "Charging"
                } else {
                    "Discharging"
                }
            );
            let bw = fb.measure_text(&bv, 12.0);
            fb.draw_text(
                &bv,
                card_x + card_w - 18.0 - bw,
                top + 34.0,
                12.0,
                0xFF22C55E,
            );
            fb.fill_rect(
                card_x + 18.0,
                top + 54.0,
                card_x + card_w - 18.0,
                top + 55.0,
                sep,
            );
            fb.draw_text("Charging simulation", card_x + 18.0, top + 86.0, 13.5, fg);
            draw_m3_switch(
                fb,
                card_x + card_w - 60.0,
                top + 68.0,
                sensors.battery_charging,
                0xFF22C55E,
            );
            fb.fill_rect(
                card_x + 18.0,
                top + 106.0,
                card_x + card_w - 18.0,
                top + 107.0,
                sep,
            );
            fb.draw_text("Battery saver", card_x + 18.0, top + 138.0, 13.5, fg);
            draw_m3_switch(
                fb,
                card_x + card_w - 60.0,
                top + 120.0,
                sensors.low_power,
                0xFFF59E0B,
            );
        }
        SettingsPage::Developer => {
            let toggles = [
                ("FPS & Status HUD", sensors.show_fps_hud),
                ("Slow animations (4x)", sensors.slow_animations),
                ("Reduce motion", sensors.reduce_motion),
                ("Show tap points", sensors.show_tap_points),
                ("Show layout bounds", sensors.layout_bounds),
            ];
            let scales = [
                (
                    "Window animation scale",
                    crate::anim::format_anim_scale(sensors.window_anim_scale),
                ),
                (
                    "Transition animation scale",
                    crate::anim::format_anim_scale(sensors.transition_anim_scale),
                ),
                (
                    "Animator duration scale",
                    crate::anim::format_anim_scale(sensors.animator_duration_scale),
                ),
            ];
            let total_rows = toggles.len() + scales.len();
            fb.fill_round_rect(card_x, top, card_w, total_rows as f32 * 48.0 + 4.0, 22.0, card);
            for (i, (label, on)) in toggles.iter().enumerate() {
                let ry = top + i as f32 * 48.0;
                if i > 0 {
                    fb.fill_rect(card_x + 18.0, ry, card_x + card_w - 18.0, ry + 1.0, sep);
                }
                fb.draw_text(label, card_x + 18.0, ry + 29.0, 12.5, fg);
                draw_m3_switch(fb, card_x + card_w - 60.0, ry + 12.0, *on, accent);
            }
            for (j, (label, val)) in scales.iter().enumerate() {
                let i = toggles.len() + j;
                let ry = top + i as f32 * 48.0;
                fb.fill_rect(card_x + 18.0, ry, card_x + card_w - 18.0, ry + 1.0, sep);
                fb.draw_text(label, card_x + 18.0, ry + 29.0, 12.5, fg);
                let vw = fb.measure_text(val, 12.0);
                let pill_w = (vw + 24.0).max(46.0);
                let pill_x = card_x + card_w - 18.0 - pill_w;
                fb.fill_round_rect(
                    pill_x,
                    ry + 12.0,
                    pill_w,
                    24.0,
                    12.0,
                    if dark { 0xFF23_2938 } else { 0xFFE2_E8F0 },
                );
                fb.draw_text(val, pill_x + (pill_w - vw) * 0.5, ry + 28.0, 12.0, accent);
            }
            let meta = format!("API {api} · {}×{} · GDI/wgpu", res.0, res.1);
            fb.draw_text(
                &meta,
                card_x + 14.0,
                top + total_rows as f32 * 48.0 + 24.0,
                11.0,
                muted,
            );
        }
    }
}

pub fn draw_clock_tabs(
    fb: &mut Framebuffer,
    w: f32,
    h: f32,
    dark: bool,
    apps: &SystemAppsState,
    clock: &LocalClock,
) {
    let (_, card, border, _, fg, muted) = palette(dark);
    let accent = 0xFF6366F1;
    let tab_title = match apps.clock_tab {
        ClockTab::Alarm => "Alarm",
        ClockTab::Clock => "Clock",
        ClockTab::Timer => "Timer",
        ClockTab::Stopwatch => "Stopwatch",
    };
    fb.draw_text(tab_title, 18.0, STATUS_BAR_H + 38.0, 24.0, fg);

    match apps.clock_tab {
        ClockTab::Clock => {
            let cx = w * 0.5;
            let cy = STATUS_BAR_H + 158.0;
            fb.fill_circle(cx, cy, 84.0, card);
            fb.stroke_circle(cx, cy, 84.0, 2.0, border);
            for i in 0..12 {
                let ang = (i as f32) * std::f32::consts::TAU / 12.0 - std::f32::consts::FRAC_PI_2;
                fb.draw_line(
                    cx + ang.cos() * 68.0,
                    cy + ang.sin() * 68.0,
                    cx + ang.cos() * 76.0,
                    cy + ang.sin() * 76.0,
                    if i % 3 == 0 { 2.8 } else { 1.4 },
                    muted,
                );
            }
            let hr_ang = ((clock.hour % 12) as f32 + clock.minute as f32 / 60.0)
                * std::f32::consts::TAU
                / 12.0
                - std::f32::consts::FRAC_PI_2;
            let min_ang =
                (clock.minute as f32 + clock.second as f32 / 60.0) * std::f32::consts::TAU / 60.0
                    - std::f32::consts::FRAC_PI_2;
            let sec_ang =
                clock.second as f32 * std::f32::consts::TAU / 60.0 - std::f32::consts::FRAC_PI_2;
            fb.draw_line(
                cx,
                cy,
                cx + hr_ang.cos() * 42.0,
                cy + hr_ang.sin() * 42.0,
                4.2,
                fg,
            );
            fb.draw_line(
                cx,
                cy,
                cx + min_ang.cos() * 60.0,
                cy + min_ang.sin() * 60.0,
                2.8,
                accent,
            );
            fb.draw_line(
                cx,
                cy,
                cx + sec_ang.cos() * 68.0,
                cy + sec_ang.sin() * 68.0,
                1.4,
                0xFFEF4444,
            );
            fb.fill_circle(cx, cy, 4.5, accent);
            let ts = clock.hh_mm_ss();
            let tw = fb.measure_text(&ts, 36.0);
            fb.draw_text(&ts, (w - tw) * 0.5, cy + 132.0, 36.0, fg);
            let ds = clock.short_date();
            let dw = fb.measure_text(&ds, 13.0);
            fb.draw_text(&ds, (w - dw) * 0.5, cy + 158.0, 13.0, muted);
        }
        ClockTab::Alarm => {
            for (i, a) in apps.alarms.iter().enumerate() {
                let y = STATUS_BAR_H + 58.0 + i as f32 * 76.0;
                fb.fill_round_rect(14.0, y, w - 28.0, 66.0, 20.0, card);
                fb.draw_text(
                    &format!("{:02}:{:02}", a.hour, a.minute),
                    28.0,
                    y + 34.0,
                    24.0,
                    if a.enabled { fg } else { muted },
                );
                fb.draw_text(&a.label, 28.0, y + 54.0, 11.0, muted);
                draw_m3_switch(fb, w - 74.0, y + 21.0, a.enabled, accent);
            }
            let by = STATUS_BAR_H + 58.0 + apps.alarms.len() as f32 * 76.0 + 10.0;
            fb.fill_round_rect(w * 0.5 - 64.0, by, 128.0, 38.0, 19.0, accent);
            let lbl = "+ Add alarm";
            let lw = fb.measure_text(lbl, 12.5);
            fb.draw_text(lbl, (w - lw) * 0.5, by + 24.0, 12.5, 0xFFFFFFFF);
        }
        ClockTab::Timer => {
            let rem = apps.timer_remaining();
            let mins = (rem as u32) / 60;
            let secs = (rem as u32) % 60;
            let txt = format!("{mins:02}:{secs:02}");
            let tw = fb.measure_text(&txt, 54.0);
            fb.draw_text(&txt, (w - tw) * 0.5, STATUS_BAR_H + 170.0, 54.0, fg);
            for (i, lbl) in ["+10s", "+1m", "Reset"].iter().enumerate() {
                let bx = 24.0 + i as f32 * ((w - 68.0) / 3.0 + 10.0);
                let bw = (w - 68.0) / 3.0;
                fb.fill_round_rect(bx, STATUS_BAR_H + 220.0, bw, 36.0, 18.0, card);
                let lw = fb.measure_text(lbl, 12.0);
                fb.draw_text(lbl, bx + (bw - lw) * 0.5, STATUS_BAR_H + 243.0, 12.0, fg);
            }
            let act = if apps.timer_running { "Pause" } else { "Start" };
            fb.fill_round_rect(
                w * 0.5 - 64.0,
                STATUS_BAR_H + 280.0,
                128.0,
                44.0,
                22.0,
                accent,
            );
            let aw = fb.measure_text(act, 14.0);
            fb.draw_text(act, (w - aw) * 0.5, STATUS_BAR_H + 307.0, 14.0, 0xFFFFFFFF);
        }
        ClockTab::Stopwatch => {
            let s = apps.stopwatch_secs();
            let mins = (s as u32) / 60;
            let secs = (s as u32) % 60;
            let cs = ((s.fract()) * 100.0) as u32;
            let txt = format!("{mins:02}:{secs:02}.{cs:02}");
            let tw = fb.measure_text(&txt, 46.0);
            fb.draw_text(&txt, (w - tw) * 0.5, STATUS_BAR_H + 160.0, 46.0, fg);
            let act = if apps.sw_running { "Pause" } else { "Start" };
            fb.fill_round_rect(
                w * 0.5 - 110.0,
                STATUS_BAR_H + 210.0,
                102.0,
                42.0,
                21.0,
                accent,
            );
            let aw = fb.measure_text(act, 13.5);
            fb.draw_text(
                act,
                w * 0.5 - 59.0 - aw * 0.5,
                STATUS_BAR_H + 236.0,
                13.5,
                0xFFFFFFFF,
            );
            let rlbl = if apps.sw_running { "Lap" } else { "Reset" };
            fb.fill_round_rect(w * 0.5 + 8.0, STATUS_BAR_H + 210.0, 102.0, 42.0, 21.0, card);
            let rw = fb.measure_text(rlbl, 13.5);
            fb.draw_text(
                rlbl,
                w * 0.5 + 59.0 - rw * 0.5,
                STATUS_BAR_H + 236.0,
                13.5,
                fg,
            );
            for (i, lap) in apps.sw_laps.iter().rev().take(5).enumerate() {
                fb.draw_text(
                    lap,
                    32.0,
                    STATUS_BAR_H + 286.0 + i as f32 * 24.0,
                    12.5,
                    muted,
                );
            }
        }
    }

    // Bottom Clock tab bar
    let tab_y = h - NAV_BAR_H - 48.0;
    fb.fill_rect(0.0, tab_y, w, h - NAV_BAR_H, card);
    for (i, (lbl, tab)) in [
        ("Alarm", ClockTab::Alarm),
        ("Clock", ClockTab::Clock),
        ("Timer", ClockTab::Timer),
        ("Watch", ClockTab::Stopwatch),
    ]
    .iter()
    .enumerate()
    {
        let tx = i as f32 * (w / 4.0) + w / 8.0;
        let col = if *tab == apps.clock_tab {
            accent
        } else {
            muted
        };
        let lw = fb.measure_text(lbl, 11.5);
        fb.draw_text(lbl, tx - lw * 0.5, tab_y + 29.0, 11.5, col);
    }
}

pub fn draw_gallery_app(fb: &mut Framebuffer, w: f32, h: f32, dark: bool, apps: &SystemAppsState) {
    let (_, card, border, _, fg, muted) = palette(dark);
    if let (Some(idx), Some((iw, ih, ref px))) = (apps.gallery_selected, &apps.gallery_preview) {
        fb.fill_rect(0.0, STATUS_BAR_H, w, h - NAV_BAR_H, 0xFF0A0C10);
        let avail_w = (w - 20.0) * apps.gallery_zoom;
        let avail_h = (h - STATUS_BAR_H - NAV_BAR_H - 72.0) * apps.gallery_zoom;
        let aspect = (*iw as f32) / (*ih as f32).max(1.0);
        let (dw, dh) = if avail_w / avail_h > aspect {
            (avail_h * aspect, avail_h)
        } else {
            (avail_w, avail_w / aspect)
        };
        fb.draw_bitmap_scaled(
            px,
            *iw,
            *ih,
            (w - dw) * 0.5,
            STATUS_BAR_H + 46.0 + (h - STATUS_BAR_H - NAV_BAR_H - 72.0 - dh) * 0.5,
            dw,
            dh,
        );
        let name = apps
            .gallery_entries
            .get(idx)
            .map_or("Photo", |e| e.name.as_str());
        fb.draw_text(
            &format!("< {name}"),
            16.0,
            STATUS_BAR_H + 30.0,
            13.0,
            0xFFFFFFFF,
        );
        fb.fill_round_rect(w - 82.0, STATUS_BAR_H + 10.0, 68.0, 26.0, 13.0, 0xFFEF4444);
        fb.draw_text("Delete", w - 68.0, STATUS_BAR_H + 27.0, 11.5, 0xFFFFFFFF);
        return;
    }

    fb.draw_text("Gallery", 18.0, STATUS_BAR_H + 38.0, 24.0, fg);
    if apps.gallery_entries.is_empty() {
        let msg = "No photos yet";
        let mw = fb.measure_text(msg, 14.0);
        fb.draw_text(msg, (w - mw) * 0.5, h * 0.45, 14.0, fg);
        let sub = "Take a photo in Camera or press Shot";
        let sw = fb.measure_text(sub, 11.5);
        fb.draw_text(sub, (w - sw) * 0.5, h * 0.45 + 24.0, 11.5, muted);
        return;
    }
    for (i, entry) in apps.gallery_entries.iter().take(12).enumerate() {
        let y = STATUS_BAR_H + 58.0 + i as f32 * 52.0;
        if y + 44.0 > h - NAV_BAR_H {
            break;
        }
        fb.fill_round_rect(14.0, y, w - 28.0, 46.0, 14.0, card);
        fb.stroke_round_rect(14.0, y, w - 28.0, 46.0, 14.0, 0.8, border);
        fb.fill_round_rect(22.0, y + 9.0, 28.0, 28.0, 8.0, 0xFF0284C7);
        draw_gallery_icon(fb, 36.0, y + 23.0, 0xFFFFFFFF);
        fb.draw_text(&entry.name, 58.0, y + 22.0, 12.5, fg);
        fb.draw_text(
            &format!("{} KB", entry.size_bytes / 1024),
            58.0,
            y + 37.0,
            10.0,
            muted,
        );
    }
}

pub fn draw_notes_app(fb: &mut Framebuffer, w: f32, h: f32, dark: bool, apps: &SystemAppsState) {
    let (_, card, border, _, fg, muted) = palette(dark);
    if apps.note_editing.is_some() {
        fb.draw_text("< Save note", 18.0, STATUS_BAR_H + 34.0, 18.0, 0xFF6366F1);
        fb.fill_round_rect(
            14.0,
            STATUS_BAR_H + 52.0,
            w - 28.0,
            h - STATUS_BAR_H - NAV_BAR_H - 72.0,
            18.0,
            card,
        );
        fb.stroke_round_rect(
            14.0,
            STATUS_BAR_H + 52.0,
            w - 28.0,
            h - STATUS_BAR_H - NAV_BAR_H - 72.0,
            18.0,
            1.0,
            border,
        );
        let max_chars = ((w - 56.0) / 7.2).max(16.0) as usize;
        let mut y = STATUS_BAR_H + 80.0;
        let text = format!("{}|", apps.note_draft);
        for chunk in text.as_bytes().chunks(max_chars) {
            if let Ok(s) = std::str::from_utf8(chunk) {
                fb.draw_text(s, 26.0, y, 13.0, fg);
                y += 20.0;
                if y > h - NAV_BAR_H - 30.0 {
                    break;
                }
            }
        }
        return;
    }

    fb.draw_text("Notes", 18.0, STATUS_BAR_H + 38.0, 24.0, fg);
    fb.fill_round_rect(w - 102.0, STATUS_BAR_H + 14.0, 88.0, 32.0, 16.0, 0xFFEAB308);
    fb.draw_text("+ New", w - 76.0, STATUS_BAR_H + 34.0, 12.5, 0xFF0F172A);
    for (i, n) in apps.notes.iter().enumerate() {
        let y = STATUS_BAR_H + 58.0 + i as f32 * 66.0;
        if y + 58.0 > h - NAV_BAR_H {
            break;
        }
        fb.fill_round_rect(14.0, y, w - 28.0, 58.0, 16.0, card);
        fb.stroke_round_rect(14.0, y, w - 28.0, 58.0, 16.0, 0.8, border);
        fb.draw_text(&n.title, 26.0, y + 24.0, 13.0, fg);
        let mut prev = n.body.replace('\n', " ");
        while fb.measure_text(&prev, 11.0) > w - 64.0 && prev.chars().count() > 4 {
            prev.pop();
        }
        fb.draw_text(&prev, 26.0, y + 43.0, 11.0, muted);
    }
}

pub fn draw_phone_app(fb: &mut Framebuffer, w: f32, h: f32, dark: bool, apps: &SystemAppsState) {
    let (_, card, _, _, fg, muted) = palette(dark);
    if apps.in_call {
        fb.fill_rect(0.0, STATUS_BAR_H, w, h - NAV_BAR_H, 0xFF0F172A);
        let num = if apps.dial_number.is_empty() {
            "Unknown"
        } else {
            apps.dial_number.as_str()
        };
        let nw = fb.measure_text(num, 26.0);
        fb.draw_text(num, (w - nw) * 0.5, h * 0.28, 26.0, 0xFFFFFFFF);
        let st = "Calling (simulated)...";
        let sw = fb.measure_text(st, 13.0);
        fb.draw_text(st, (w - sw) * 0.5, h * 0.28 + 30.0, 13.0, 0xFF94A3B8);
        fb.fill_circle(w * 0.5, h - 130.0, 34.0, 0xFFEF4444);
        fb.draw_text("End", w * 0.5 - 12.0, h - 125.0, 13.0, 0xFFFFFFFF);
        return;
    }

    fb.draw_text("Phone", 18.0, STATUS_BAR_H + 38.0, 24.0, fg);
    let shown = if apps.dial_number.is_empty() {
        "Enter number"
    } else {
        apps.dial_number.as_str()
    };
    let sw = fb.measure_text(shown, 28.0);
    fb.draw_text(
        shown,
        (w - sw) * 0.5,
        STATUS_BAR_H + 92.0,
        28.0,
        if apps.dial_number.is_empty() {
            muted
        } else {
            fg
        },
    );

    let keys = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "*", "0", "#"];
    let top = STATUS_BAR_H + 124.0;
    let gap = 12.0;
    let cw = (w - 64.0 - gap * 2.0) / 3.0;
    let ch = 52.0;
    for (i, k) in keys.iter().enumerate() {
        let col = (i % 3) as f32;
        let row = (i / 3) as f32;
        let bx = 32.0 + col * (cw + gap);
        let by = top + row * (ch + gap);
        fb.fill_round_rect(bx, by, cw, ch, 26.0, card);
        let kw = fb.measure_text(k, 22.0);
        fb.draw_text(k, bx + (cw - kw) * 0.5, by + 33.0, 22.0, fg);
    }
    let call_y = top + 4.0 * (ch + gap) + 12.0;
    fb.fill_circle(w * 0.5, call_y + 28.0, 28.0, 0xFF22C55E);
    draw_phone_icon(fb, w * 0.5, call_y + 28.0, 0xFFFFFFFF);
    if !apps.dial_number.is_empty() {
        fb.draw_text("Del", w - 66.0, call_y + 33.0, 13.0, muted);
    }
}

pub fn draw_messages_app(fb: &mut Framebuffer, w: f32, h: f32, dark: bool, apps: &SystemAppsState) {
    let (_, card, border, _, fg, muted) = palette(dark);
    fb.draw_text("Messages · Alex", 18.0, STATUS_BAR_H + 38.0, 20.0, fg);
    let mut y = STATUS_BAR_H + 62.0;
    for m in apps.messages.iter().rev().take(6).rev() {
        let mw = (fb.measure_text(&m.text, 12.0) + 26.0).min(w - 64.0);
        let x = if m.from_me { w - 16.0 - mw } else { 16.0 };
        let bcol = if m.from_me { 0xFF6366F1 } else { card };
        let tcol = if m.from_me { 0xFFFFFFFF } else { fg };
        fb.fill_round_rect(x, y, mw, 38.0, 16.0, bcol);
        fb.draw_text(&m.text, x + 13.0, y + 23.0, 12.0, tcol);
        y += 46.0;
        if y > h - NAV_BAR_H - 64.0 {
            break;
        }
    }
    let iy = h - NAV_BAR_H - 52.0;
    fb.fill_round_rect(12.0, iy, w - 82.0, 40.0, 20.0, card);
    fb.stroke_round_rect(12.0, iy, w - 82.0, 40.0, 20.0, 0.9, border);
    let shown = if apps.msg_draft.is_empty() {
        "Text message..."
    } else {
        apps.msg_draft.as_str()
    };
    fb.draw_text(
        shown,
        26.0,
        iy + 25.0,
        12.0,
        if apps.msg_draft.is_empty() { muted } else { fg },
    );
    fb.fill_round_rect(w - 62.0, iy, 50.0, 40.0, 20.0, 0xFF6366F1);
    fb.draw_text("Send", w - 52.0, iy + 25.0, 11.5, 0xFFFFFFFF);
}

pub fn draw_browser_app(fb: &mut Framebuffer, w: f32, h: f32, dark: bool, apps: &SystemAppsState) {
    let (_, card, border, _, fg, muted) = palette(dark);
    let uy = STATUS_BAR_H + 10.0;
    fb.fill_round_rect(12.0, uy, w - 24.0, 36.0, 18.0, card);
    fb.stroke_round_rect(
        12.0,
        uy,
        w - 24.0,
        36.0,
        18.0,
        1.0,
        if apps.browser_editing {
            0xFF6366F1
        } else {
            border
        },
    );
    let url_txt = if apps.browser_editing {
        format!("{}|", apps.browser_url)
    } else {
        apps.browser_url.clone()
    };
    fb.draw_text(&url_txt, 26.0, uy + 23.0, 12.0, fg);

    let cy = uy + 52.0;
    fb.fill_round_rect(14.0, cy, w - 28.0, h - cy - NAV_BAR_H - 16.0, 20.0, card);
    let (title, lines): (&str, [&str; 4]) = match apps.browser_url.as_str() {
        "nyawit://about" => (
            "About Nyawit Browser",
            [
                "Clean-room lightweight reader page.",
                "Type a URL in the bar above and hit Enter.",
                "Full Chromium/WebView is on the long-term roadmap.",
                "Try: nyawit://home or nyawit://help",
            ],
        ),
        "nyawit://help" => (
            "Simulator Shortcuts",
            [
                "H / Esc: Home / Back   L: Power/Lock",
                "R: Rotate   D: Dark/Light   B: Bezel",
                "ArrowUp/Down: Volume   S: Screenshot",
                "Alt+Drag: Pinch zoom   Drop .apk/.png/.txt",
            ],
        ),
        _ => (
            "NyawitDroid Start",
            [
                "Welcome to the standalone Android Simulator.",
                "Bookmarks: nyawit://about · nyawit://help",
                "Use nyctl openurl <uri> from CLI to open links.",
                "Drag & drop .apk files onto this window to run.",
            ],
        ),
    };
    fb.draw_text(title, 28.0, cy + 36.0, 18.0, fg);
    for (i, ln) in lines.iter().enumerate() {
        fb.draw_text(ln, 28.0, cy + 70.0 + i as f32 * 24.0, 11.5, muted);
    }
}

pub fn draw_context_menu(fb: &mut Framebuffer, w: f32, h: f32, dark: bool, apps: &SystemAppsState) {
    let Some(menu) = &apps.context_menu else {
        return;
    };
    let (_, card, border, sep, fg, _) = palette(dark);
    let mw = 170.0;
    let mh = if menu.is_apk { 126.0 } else { 88.0 };
    let mx = menu.x.clamp(12.0, w - mw - 12.0);
    let my = menu.y.clamp(STATUS_BAR_H + 10.0, h - mh - 40.0);
    fb.fill_round_rect_alpha(mx + 2.0, my + 4.0, mw, mh, 16.0, 0x55000000);
    fb.fill_round_rect(mx, my, mw, mh, 16.0, card);
    fb.stroke_round_rect(mx, my, mw, mh, 16.0, 1.0, border);
    fb.draw_text(
        &format!("Open {}", menu.app_label),
        mx + 14.0,
        my + 27.0,
        12.0,
        fg,
    );
    fb.fill_rect(mx + 12.0, my + 42.0, mx + mw - 12.0, my + 43.0, sep);
    fb.draw_text("App info", mx + 14.0, my + 67.0, 12.0, fg);
    if menu.is_apk {
        fb.fill_rect(mx + 12.0, my + 84.0, mx + mw - 12.0, my + 85.0, sep);
        fb.draw_text("Uninstall", mx + 14.0, my + 108.0, 12.0, 0xFFEF4444);
    }
}

pub fn draw_debug_overlays(
    fb: &mut Framebuffer,
    w: f32,
    h: f32,
    sensors: &SensorState,
    system_screen: SystemScreen,
) {
    if sensors.layout_bounds {
        fb.stroke_round_rect(
            2.0,
            STATUS_BAR_H,
            w - 4.0,
            h - STATUS_BAR_H - NAV_BAR_H,
            0.0,
            1.0,
            0x8838BDF8,
        );
        fb.stroke_round_rect(
            14.0,
            STATUS_BAR_H + 10.0,
            w - 28.0,
            h - STATUS_BAR_H - NAV_BAR_H - 20.0,
            0.0,
            0.8,
            0x66EC4899,
        );
    }
    if sensors.show_fps_hud {
        let lbl = format!(
            "{:?} {}x{} {}% {}",
            system_screen,
            w as u32,
            h as u32,
            sensors.battery_pct,
            if sensors.slow_animations {
                "0.25x"
            } else {
                "1x"
            }
        );
        let lw = fb.measure_text(&lbl, 9.5);
        fb.fill_round_rect_alpha(8.0, STATUS_BAR_H + 4.0, lw + 12.0, 18.0, 6.0, 0xCC000000);
        fb.draw_text(&lbl, 14.0, STATUS_BAR_H + 16.0, 9.5, 0xFF22C55E);
    }
    if let Some((tx, ty, at)) = sensors.last_tap {
        if at.elapsed().as_secs_f32() < 0.45 && sensors.show_tap_points {
            fb.fill_circle(tx, ty, 11.0, 0x66FBBF24);
            fb.stroke_circle(tx, ty, 14.0, 1.5, 0xFFFBBF24);
        }
    }
}
