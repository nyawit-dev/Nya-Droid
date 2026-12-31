//! Crisp SDF vector icon helpers for Material 3 Expressive system apps,
//! Quick Settings tiles, status bar indicators, and navigation chrome.

use gfx::Framebuffer;

pub fn draw_m3_switch(fb: &mut Framebuffer, x: f32, y: f32, on: bool, accent: u32) {
    let track_col = if on { accent } else { 0xFFCBD5E1 };
    fb.fill_round_rect(x, y, 44.0, 24.0, 12.0, track_col);
    let thumb_cx = if on { x + 32.0 } else { x + 12.0 };
    fb.fill_circle(thumb_cx, y + 12.0, 9.0, 0xFFFFFFFF);
}

pub fn draw_gear_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    for i in 0..8 {
        let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
        fb.draw_line(
            cx + ang.cos() * 6.5,
            cy + ang.sin() * 6.5,
            cx + ang.cos() * 10.2,
            cy + ang.sin() * 10.2,
            2.8,
            color,
        );
    }
    fb.stroke_circle(cx, cy, 6.2, 2.6, color);
}

pub fn draw_info_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_circle(cx, cy, 9.5, 2.0, color);
    fb.fill_circle(cx, cy - 4.4, 1.4, color);
    fb.draw_line(cx, cy - 0.8, cx, cy + 5.2, 2.2, color);
}

pub fn draw_search_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_circle(cx - 1.5, cy - 1.5, 5.2, 1.7, color);
    fb.draw_line(cx + 2.4, cy + 2.4, cx + 6.2, cy + 6.2, 1.8, color);
}

pub fn draw_clock_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_circle(cx, cy, 10.5, 2.0, color);
    fb.draw_line(cx, cy, cx, cy - 6.0, 2.0, color);
    fb.draw_line(cx, cy, cx + 4.5, cy + 2.0, 2.0, color);
}

pub fn draw_calc_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.draw_line(cx - 8.0, cy - 4.5, cx - 2.0, cy - 4.5, 1.8, color);
    fb.draw_line(cx - 5.0, cy - 7.5, cx - 5.0, cy - 1.5, 1.8, color);
    fb.draw_line(cx + 2.0, cy - 4.5, cx + 8.0, cy - 4.5, 1.8, color);
    fb.draw_line(cx - 7.5, cy + 3.0, cx - 2.5, cy + 8.0, 1.8, color);
    fb.draw_line(cx - 2.5, cy + 3.0, cx - 7.5, cy + 8.0, 1.8, color);
    fb.draw_line(cx + 2.0, cy + 4.0, cx + 8.0, cy + 4.0, 1.8, color);
    fb.draw_line(cx + 2.0, cy + 7.5, cx + 8.0, cy + 7.5, 1.8, color);
}

pub fn draw_files_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.fill_round_rect(cx - 10.0, cy - 7.0, 9.0, 5.0, 2.0, color);
    fb.stroke_round_rect(cx - 10.0, cy - 4.0, 20.0, 13.0, 3.0, 2.0, color);
}

pub fn draw_camera_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_round_rect(cx - 10.5, cy - 6.5, 21.0, 14.5, 3.5, 1.9, color);
    fb.fill_round_rect(cx - 4.5, cy - 9.5, 9.0, 4.0, 1.5, color);
    fb.stroke_circle(cx, cy + 0.8, 4.2, 1.8, color);
}

pub fn draw_gallery_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_round_rect(cx - 10.0, cy - 8.0, 20.0, 16.0, 3.0, 1.9, color);
    fb.fill_circle(cx - 4.0, cy - 3.0, 2.2, color);
    fb.draw_line(cx - 7.5, cy + 5.5, cx - 1.5, cy - 0.5, 1.8, color);
    fb.draw_line(cx - 1.5, cy - 0.5, cx + 2.0, cy + 3.0, 1.8, color);
    fb.draw_line(cx + 2.0, cy + 3.0, cx + 6.5, cy - 1.5, 1.8, color);
}

pub fn draw_notes_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_round_rect(cx - 8.5, cy - 9.5, 17.0, 19.0, 3.0, 1.9, color);
    fb.draw_line(cx - 4.5, cy - 4.0, cx + 4.5, cy - 4.0, 1.7, color);
    fb.draw_line(cx - 4.5, cy, cx + 4.5, cy, 1.7, color);
    fb.draw_line(cx - 4.5, cy + 4.0, cx + 1.5, cy + 4.0, 1.7, color);
}

pub fn draw_phone_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.draw_line(cx - 7.0, cy - 6.0, cx - 2.0, cy - 8.0, 2.8, color);
    fb.draw_line(cx - 7.0, cy - 6.0, cx - 3.0, cy + 3.0, 2.8, color);
    fb.draw_line(cx - 3.0, cy + 3.0, cx + 6.0, cy + 7.0, 2.8, color);
    fb.draw_line(cx + 6.0, cy + 7.0, cx + 8.0, cy + 2.0, 2.8, color);
}

pub fn draw_messages_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_round_rect(cx - 10.0, cy - 7.5, 20.0, 13.5, 4.0, 1.9, color);
    fb.draw_line(cx - 4.0, cy + 6.0, cx - 7.0, cy + 9.5, 1.9, color);
    fb.draw_line(cx - 7.0, cy + 9.5, cx + 0.5, cy + 6.0, 1.9, color);
    fb.fill_circle(cx - 4.0, cy - 0.8, 1.3, color);
    fb.fill_circle(cx, cy - 0.8, 1.3, color);
    fb.fill_circle(cx + 4.0, cy - 0.8, 1.3, color);
}

pub fn draw_browser_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    // Crisp globe: outer sphere, curved latitude/longitude meridians (no crosshair).
    fb.stroke_circle(cx, cy, 9.8, 1.9, color);
    fb.draw_line(cx - 9.0, cy - 3.0, cx + 9.0, cy - 3.0, 1.3, color);
    fb.draw_line(cx - 9.0, cy + 3.0, cx + 9.0, cy + 3.0, 1.3, color);
    // Curved meridian arcs approximated with smooth segments.
    let segs = 12;
    for side in [-1.0f32, 1.0f32] {
        let mut prev = (cx, cy - 9.6);
        for i in 1..=segs {
            let t = i as f32 / segs as f32;
            let ang = -std::f32::consts::FRAC_PI_2 + t * std::f32::consts::PI;
            let pt = (cx + side * ang.cos() * 4.8, cy + ang.sin() * 9.6);
            fb.draw_line(prev.0, prev.1, pt.0, pt.1, 1.4, color);
            prev = pt;
        }
    }
}

pub fn draw_wifi_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    // Crisp Wi-Fi fan: bottom dot + two upper curved arcs (no concentric full circles).
    let origin_y = cy + 5.2;
    fb.fill_circle(cx, origin_y, 1.7, color);
    for (r, w) in [(5.2f32, 1.7f32), (8.8f32, 1.6f32)] {
        let segs = 10;
        let a0 = -std::f32::consts::FRAC_PI_2 - 0.78;
        let a1 = -std::f32::consts::FRAC_PI_2 + 0.78;
        let mut prev = (cx + a0.cos() * r, origin_y + a0.sin() * r);
        for i in 1..=segs {
            let a = a0 + (a1 - a0) * (i as f32 / segs as f32);
            let pt = (cx + a.cos() * r, origin_y + a.sin() * r);
            fb.draw_line(prev.0, prev.1, pt.0, pt.1, w, color);
            prev = pt;
        }
    }
}

pub fn draw_bt_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.draw_line(cx, cy - 7.0, cx, cy + 7.0, 1.6, color);
    fb.draw_line(cx, cy - 7.0, cx + 4.5, cy - 3.5, 1.6, color);
    fb.draw_line(cx + 4.5, cy - 3.5, cx - 4.0, cy + 3.5, 1.6, color);
    fb.draw_line(cx, cy + 7.0, cx + 4.5, cy + 3.5, 1.6, color);
    fb.draw_line(cx + 4.5, cy + 3.5, cx - 4.0, cy - 3.5, 1.6, color);
}

pub fn draw_plane_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.draw_line(cx, cy - 7.0, cx, cy + 7.0, 2.0, color);
    fb.draw_line(cx - 7.0, cy + 1.0, cx + 7.0, cy + 1.0, 2.0, color);
    fb.draw_line(cx - 3.0, cy + 6.0, cx + 3.0, cy + 6.0, 1.6, color);
}

pub fn draw_gear_icon_sm(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    for i in 0..6 {
        let ang = (i as f32) * std::f32::consts::TAU / 6.0;
        fb.draw_line(
            cx + ang.cos() * 4.5,
            cy + ang.sin() * 4.5,
            cx + ang.cos() * 7.2,
            cy + ang.sin() * 7.2,
            1.8,
            color,
        );
    }
    fb.stroke_circle(cx, cy, 4.2, 1.8, color);
}

pub fn draw_moon_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_circle(cx, cy, 6.2, 2.0, color);
    fb.fill_circle(cx + 2.5, cy - 2.0, 3.8, color);
}

pub fn draw_bolt_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.draw_line(cx + 2.0, cy - 6.5, cx - 3.0, cy + 0.5, 2.0, color);
    fb.draw_line(cx - 3.0, cy + 0.5, cx + 2.5, cy + 0.5, 2.0, color);
    fb.draw_line(cx + 2.5, cy + 0.5, cx - 2.0, cy + 6.5, 2.0, color);
}

pub fn draw_sun_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.fill_circle(cx, cy, 3.6, color);
    for i in 0..8 {
        let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
        fb.draw_line(
            cx + ang.cos() * 5.2,
            cy + ang.sin() * 5.2,
            cx + ang.cos() * 7.2,
            cy + ang.sin() * 7.2,
            1.4,
            color,
        );
    }
}

pub fn draw_speaker_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.fill_round_rect(cx - 6.5, cy - 2.8, 3.8, 5.6, 1.0, color);
    fb.draw_line(cx - 3.0, cy - 2.6, cx + 1.0, cy - 6.2, 1.8, color);
    fb.draw_line(cx - 3.0, cy + 2.6, cx + 1.0, cy + 6.2, 1.8, color);
    fb.draw_line(cx + 1.0, cy - 6.2, cx + 1.0, cy + 6.2, 1.8, color);
    fb.draw_line(cx + 4.0, cy - 2.6, cx + 4.8, cy, 1.5, color);
    fb.draw_line(cx + 4.8, cy, cx + 4.0, cy + 2.6, 1.5, color);
}

pub fn draw_code_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.draw_line(cx - 2.5, cy - 4.0, cx - 6.2, cy, 1.7, color);
    fb.draw_line(cx - 6.2, cy, cx - 2.5, cy + 4.0, 1.7, color);
    fb.draw_line(cx + 2.5, cy - 4.0, cx + 6.2, cy, 1.7, color);
    fb.draw_line(cx + 6.2, cy, cx + 2.5, cy + 4.0, 1.7, color);
    fb.draw_line(cx + 0.8, cy - 5.2, cx - 0.8, cy + 5.2, 1.5, color);
}

pub fn draw_power_icon(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_circle(cx, cy + 0.5, 5.8, 1.7, color);
    fb.draw_line(cx, cy - 6.5, cx, cy - 0.5, 1.9, color);
}

pub fn draw_chevron_right(fb: &mut Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.draw_line(cx - 2.6, cy - 4.6, cx + 2.6, cy, 1.7, color);
    fb.draw_line(cx + 2.6, cy, cx - 2.6, cy + 4.6, 1.7, color);
}
