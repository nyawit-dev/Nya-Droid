//! Hardware frame catalog and renderer for all 11 Android form factors:
//! Mobile (3), Tablet (2), Foldable (2), Android TV (2), and Car / Auto (2).
//!
//! Each frame matches the exact matte olive-charcoal (`#262E29`) silhouette,
//! corner geometry, camera cutout, hinge crease, stand/pedestal, or HVAC
//! rotary chin bezel shown in the user's 11 reference images.

use crate::Framebuffer;

pub const FRAME_BEZEL: u32 = 0xFF26_2E29;
pub const FRAME_BEZEL_RIM: u32 = 0x22FF_FFFF;
pub const FRAME_SIDE_BTN: u32 = 0xFF56_605A;
pub const FRAME_STAND: u32 = 0xFF6B_7870;
pub const FRAME_FOREST: u32 = 0xFF0B_5D38;
pub const FRAME_MINT: u32 = 0xFFD5_F0DD;
pub const FRAME_BLUSH: u32 = 0xFFF7_D6D6;
pub const FRAME_INK: u32 = 0xFF14_231B;
pub const FRAME_MUTED: u32 = 0xFF5A_6E61;
pub const FRAME_BORDER: u32 = 0xFFC5_D7CB;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameCategory {
    Mobile,
    Tablet,
    Foldable,
    Tv,
    Car,
}

impl FrameCategory {
    pub const ALL: [FrameCategory; 5] = [
        FrameCategory::Mobile,
        FrameCategory::Tablet,
        FrameCategory::Foldable,
        FrameCategory::Tv,
        FrameCategory::Car,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FrameCategory::Mobile => "Mobile",
            FrameCategory::Tablet => "Tablet",
            FrameCategory::Foldable => "Fold",
            FrameCategory::Tv => "TV",
            FrameCategory::Car => "Car",
        }
    }

    pub fn sidebar_label(self) -> &'static str {
        match self {
            FrameCategory::Mobile => "Mobile",
            FrameCategory::Tablet => "Tablet",
            FrameCategory::Foldable => "Foldable",
            FrameCategory::Tv => "Android TV",
            FrameCategory::Car => "Car / Auto",
        }
    }

    pub fn badge_colors(self) -> (u32, u32, u32) {
        // (bg, fg, border)
        match self {
            FrameCategory::Mobile => (FRAME_MINT, FRAME_FOREST, 0),
            FrameCategory::Tablet => (0xFFFF_FFFF, FRAME_INK, FRAME_BORDER),
            FrameCategory::Foldable => (FRAME_FOREST, 0xFFFF_FFFF, 0),
            FrameCategory::Tv => (0xFFFF_FFFF, FRAME_INK, FRAME_BORDER),
            FrameCategory::Car => (FRAME_BLUSH, 0xFF7B_2222, 0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameCutout {
    None,
    PunchHole,
    DualPill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameHinge {
    None,
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameStand {
    None,
    TvLegs,
    MonitorPedestal,
    CarChin,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSpec {
    pub num: u8,
    pub id: &'static str,
    pub name: &'static str,
    pub category: FrameCategory,
    pub res_label: &'static str,
    pub api: u32,
    /// Native display aspect ratio (width, height).
    pub width: u32,
    pub height: u32,
    /// Relative bezel thickness factor (1.0 = ~8px at phone width).
    pub bezel_scale: f32,
    /// Outer corner radius factor relative to the shorter bezel side.
    pub corner_ratio: f32,
    pub cutout: FrameCutout,
    pub hinge: FrameHinge,
    pub stand: FrameStand,
    pub side_buttons: bool,
    pub spec_footer: &'static str,
    pub demo_tag: &'static str,
}

/// All 11 hardware frames requested in the user's reference set.
pub const HARDWARE_FRAMES: [FrameSpec; 11] = [
    FrameSpec {
        num: 1,
        id: "pixel-9-pro",
        name: "Pixel 9 Pro",
        category: FrameCategory::Mobile,
        res_label: "1280×2856",
        api: 36,
        width: 1280,
        height: 2856,
        bezel_scale: 0.95,
        corner_ratio: 0.145,
        cutout: FrameCutout::PunchHole,
        hinge: FrameHinge::None,
        stand: FrameStand::None,
        side_buttons: true,
        spec_footer: "Punch-Hole · 6.3\"",
        demo_tag: "Material You",
    },
    FrameSpec {
        num: 2,
        id: "galaxy-s25-ultra",
        name: "Galaxy S25 Ultra",
        category: FrameCategory::Mobile,
        res_label: "1440×3120",
        api: 35,
        width: 1440,
        height: 3120,
        bezel_scale: 0.58,
        corner_ratio: 0.032,
        cutout: FrameCutout::PunchHole,
        hinge: FrameHinge::None,
        stand: FrameStand::None,
        side_buttons: true,
        spec_footer: "S-Pen · 6.8\" AMOLED",
        demo_tag: "One UI 7",
    },
    FrameSpec {
        num: 3,
        id: "pixel-8a-compact",
        name: "Pixel 8a Compact",
        category: FrameCategory::Mobile,
        res_label: "1080×2400",
        api: 35,
        width: 1080,
        height: 2400,
        bezel_scale: 1.25,
        corner_ratio: 0.14,
        cutout: FrameCutout::PunchHole,
        hinge: FrameHinge::None,
        stand: FrameStand::None,
        side_buttons: true,
        spec_footer: "6.1\" · 430 dpi",
        demo_tag: "Compact 6.1\"",
    },
    FrameSpec {
        num: 4,
        id: "pixel-tablet-11",
        name: "Pixel Tablet 11\"",
        category: FrameCategory::Tablet,
        res_label: "2560×1600",
        api: 35,
        width: 2560,
        height: 1600,
        bezel_scale: 1.05,
        corner_ratio: 0.085,
        cutout: FrameCutout::None,
        hinge: FrameHinge::None,
        stand: FrameStand::None,
        side_buttons: false,
        spec_footer: "10.95\" · Taskbar",
        demo_tag: "Split View",
    },
    FrameSpec {
        num: 5,
        id: "galaxy-tab-s10-ultra",
        name: "Galaxy Tab S10 Ultra",
        category: FrameCategory::Tablet,
        res_label: "2960×1848",
        api: 35,
        width: 2960,
        height: 1848,
        bezel_scale: 0.58,
        corner_ratio: 0.045,
        cutout: FrameCutout::DualPill,
        hinge: FrameHinge::None,
        stand: FrameStand::None,
        side_buttons: false,
        spec_footer: "14.6\" · Ultra-Slim",
        demo_tag: "14.6\" Multi-Window",
    },
    FrameSpec {
        num: 6,
        id: "pixel-fold-2",
        name: "Pixel Fold 2 (Open)",
        category: FrameCategory::Foldable,
        res_label: "2076×2152",
        api: 36,
        width: 2076,
        height: 2152,
        bezel_scale: 0.85,
        corner_ratio: 0.08,
        cutout: FrameCutout::None,
        hinge: FrameHinge::Vertical,
        stand: FrameStand::None,
        side_buttons: false,
        spec_footer: "Engsel Vertikal · 8.0\"",
        demo_tag: "Layar Kiri",
    },
    FrameSpec {
        num: 7,
        id: "galaxy-z-flip-6",
        name: "Galaxy Z Flip 6",
        category: FrameCategory::Foldable,
        res_label: "1080×2640",
        api: 35,
        width: 1080,
        height: 2640,
        bezel_scale: 0.82,
        corner_ratio: 0.145,
        cutout: FrameCutout::PunchHole,
        hinge: FrameHinge::Horizontal,
        stand: FrameStand::None,
        side_buttons: true,
        spec_footer: "Clamshell · 22:9",
        demo_tag: "Flex Mode",
    },
    FrameSpec {
        num: 8,
        id: "android-tv-4k-55",
        name: "Android TV 4K 55\"",
        category: FrameCategory::Tv,
        res_label: "3840×2160",
        api: 34,
        width: 3840,
        height: 2160,
        bezel_scale: 0.48,
        corner_ratio: 0.015,
        cutout: FrameCutout::None,
        hinge: FrameHinge::None,
        stand: FrameStand::TvLegs,
        side_buttons: false,
        spec_footer: "16:9 · D-Pad Remote",
        demo_tag: "Google TV",
    },
    FrameSpec {
        num: 9,
        id: "google-tv-monitor-32",
        name: "Google TV Monitor 32\"",
        category: FrameCategory::Tv,
        res_label: "2560×1440",
        api: 34,
        width: 2560,
        height: 1440,
        bezel_scale: 0.52,
        corner_ratio: 0.018,
        cutout: FrameCutout::None,
        hinge: FrameHinge::None,
        stand: FrameStand::MonitorPedestal,
        side_buttons: false,
        spec_footer: "1440p · Cast Ready",
        demo_tag: "Ambient Mode",
    },
    FrameSpec {
        num: 10,
        id: "automotive-15",
        name: "Automotive 15\"",
        category: FrameCategory::Car,
        res_label: "2200×1200",
        api: 35,
        width: 2200,
        height: 1200,
        bezel_scale: 0.72,
        corner_ratio: 0.085,
        cutout: FrameCutout::None,
        hinge: FrameHinge::None,
        stand: FrameStand::CarChin,
        side_buttons: false,
        spec_footer: "Head Unit · Rotary",
        demo_tag: "12 mnt · Tol",
    },
    FrameSpec {
        num: 11,
        id: "auto-ultrawide-12-3",
        name: "Auto Ultrawide 12.3\"",
        category: FrameCategory::Car,
        res_label: "1920×720",
        api: 35,
        width: 1920,
        height: 720,
        bezel_scale: 0.68,
        corner_ratio: 0.12,
        cutout: FrameCutout::None,
        hinge: FrameHinge::None,
        stand: FrameStand::None,
        side_buttons: false,
        spec_footer: "24:9 · Dashboard",
        demo_tag: "Coolwalk UI",
    },
];

pub fn frame_by_id(id: &str) -> Option<&'static FrameSpec> {
    HARDWARE_FRAMES.iter().find(|f| f.id == id)
}

pub fn frame_by_name(name: &str) -> Option<&'static FrameSpec> {
    let q = name.trim().to_ascii_lowercase();
    HARDWARE_FRAMES
        .iter()
        .find(|f| f.name.to_ascii_lowercase() == q)
        .or_else(|| {
            HARDWARE_FRAMES
                .iter()
                .find(|f| f.name.to_ascii_lowercase().contains(&q) && !q.is_empty())
        })
}

pub fn count_category(cat: FrameCategory) -> usize {
    HARDWARE_FRAMES.iter().filter(|f| f.category == cat).count()
}

/// Geometry of a hardware frame placed inside a bounding box `(bx, by, bw, bh)`.
#[derive(Debug, Clone, Copy)]
pub struct FrameRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct ComputedFrame {
    pub bezel: FrameRect,
    pub screen: FrameRect,
    pub outer_r: f32,
    pub inner_r: f32,
    pub bezel_t: f32,
    pub chin_h: f32,
}

/// Fit `spec` cleanly inside `(box_x, box_y, box_w, box_h)`, leaving space
/// for TV legs, monitor stand, or car chin bezel.
pub fn layout_frame(
    spec: &FrameSpec,
    box_x: f32,
    box_y: f32,
    box_w: f32,
    box_h: f32,
) -> ComputedFrame {
    let stand_extra_h = match spec.stand {
        FrameStand::TvLegs => (box_h * 0.11).clamp(8.0, 26.0),
        FrameStand::MonitorPedestal => (box_h * 0.14).clamp(12.0, 34.0),
        _ => 0.0,
    };
    let chin_extra_h = match spec.stand {
        FrameStand::CarChin => (box_h * 0.14).clamp(16.0, 44.0),
        _ => 0.0,
    };
    let avail_w = (box_w - 8.0).max(24.0);
    let avail_h = (box_h - stand_extra_h - 6.0).max(24.0);
    let aspect = spec.width as f32 / spec.height.max(1) as f32;
    let body_h_for = |sw: f32| sw / aspect + chin_extra_h;
    let (mut bezel_w, mut bezel_h) = if avail_w / avail_h > aspect {
        let h = avail_h;
        let w = (h - chin_extra_h).max(16.0) * aspect;
        (w.min(avail_w), h)
    } else {
        let w = avail_w;
        let h = body_h_for(w);
        if h > avail_h {
            let s = avail_h / h;
            (w * s, avail_h)
        } else {
            (w, h)
        }
    };
    let min_side = bezel_w.min(bezel_h);
    let bezel_t = (min_side * 0.042 * spec.bezel_scale).clamp(2.5, 11.0);
    bezel_w = bezel_w.max(bezel_t * 4.0);
    bezel_h = bezel_h.max(bezel_t * 4.0);

    let bx = box_x + (box_w - bezel_w) * 0.5;
    let by = box_y + (box_h - stand_extra_h - bezel_h) * 0.5;
    let chin_h = match spec.stand {
        FrameStand::CarChin => (bezel_h * 0.16).clamp(14.0, 40.0),
        _ => 0.0,
    };
    let outer_r = (min_side * spec.corner_ratio).clamp(2.0, min_side * 0.28);
    let inner_r = (outer_r - bezel_t * 0.65).max(1.5);
    ComputedFrame {
        bezel: FrameRect {
            x: bx,
            y: by,
            w: bezel_w,
            h: bezel_h,
        },
        screen: FrameRect {
            x: bx + bezel_t,
            y: by + bezel_t,
            w: (bezel_w - bezel_t * 2.0).max(8.0),
            h: (bezel_h - bezel_t * 2.0 - chin_h).max(8.0),
        },
        outer_r,
        inner_r,
        bezel_t,
        chin_h,
    }
}

/// Draw the smooth organic sage-green silk wallpaper strictly clipped to `r` + `radius`
/// using the exact same shader as the real Android 13+ Home screen (zero spill outside bezel).
pub fn draw_sage_silk_screen(fb: &mut Framebuffer, r: FrameRect, radius: f32) {
    let tw = r.w.round().clamp(16.0, 260.0) as u32;
    let th = r.h.round().clamp(16.0, 260.0) as u32;
    let mut tmp = Framebuffer::new(tw, th, 0xFF28_352D);
    let skin = crate::skin::AndroidSkin::for_api(33);
    tmp.fill_skin_wallpaper(true, &skin, 0);
    // Subtle dark vignette overlay inside screen bounds for crisp white label legibility.
    tmp.fill_round_rect_alpha(0.0, 0.0, tw as f32, th as f32, 0.0, 0x260F_1812);
    fb.blit_rounded_scaled(&tmp, r.x, r.y, r.w, r.h, radius);
    fb.stroke_round_rect(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0, radius, 0.8, 0x1F00_0000);
}

fn draw_wifi_mini(fb: &mut Framebuffer, cx: f32, cy: f32, s: f32, color: u32) {
    fb.fill_circle(cx, cy + 2.0 * s, 0.9 * s, color);
    for (r, hd) in [(2.8f32 * s, 45.0f32), (5.0 * s, 44.0)] {
        for i in 0..6 {
            let a0 = (-90.0 - hd + 2.0 * hd * i as f32 / 6.0).to_radians();
            let a1 = (-90.0 - hd + 2.0 * hd * (i + 1) as f32 / 6.0).to_radians();
            fb.draw_line(
                cx + r * a0.cos(),
                cy + 2.0 * s + r * a0.sin(),
                cx + r * a1.cos(),
                cy + 2.0 * s + r * a1.sin(),
                (0.95 * s).max(0.75),
                color,
            );
        }
    }
}

fn draw_battery_mini(fb: &mut Framebuffer, x: f32, y: f32, s: f32, color: u32) {
    fb.fill_round_rect(x, y, 4.0 * s, 6.8 * s, 1.0 * s, color);
    fb.fill_rect(x + 1.0 * s, y - 1.0 * s, x + 3.0 * s, y, color);
}

/// Draw the hardware bezel, shadow, legs/pedestal/chin, cutouts, and hinge creases.
/// If `guest` is `Some(fb)`, it blits that live guest framebuffer inside the screen;
/// otherwise it draws the reference demo screen for that form factor.
pub fn draw_hardware_frame(
    fb: &mut Framebuffer,
    spec: &FrameSpec,
    cf: &ComputedFrame,
    guest: Option<&Framebuffer>,
) {
    let b = cf.bezel;
    let s = cf.screen;

    // 1. Subtle downward drop shadow.
    for &(exp, dy, a) in &[(2.0f32, 4.0f32, 24u8), (5.0, 8.0, 14), (10.0, 13.0, 7)] {
        fb.fill_round_rect_alpha(
            b.x - exp,
            b.y - exp * 0.2 + dy,
            b.w + exp * 2.0,
            b.h + exp * 0.9,
            cf.outer_r + exp,
            ((a as u32) << 24) | 0x0F_1D15,
        );
    }

    // 2. TV legs or Monitor pedestal stand behind/below bezel.
    match spec.stand {
        FrameStand::TvLegs => {
            let lw = (b.w * 0.022).clamp(2.5, 6.5);
            let lh = (b.h * 0.085).clamp(7.0, 20.0);
            let lx1 = b.x + b.w * 0.18;
            let lx2 = b.x + b.w * 0.82 - lw;
            fb.fill_round_rect(lx1, b.y + b.h - 2.0, lw, lh, lw * 0.4, FRAME_STAND);
            fb.fill_round_rect(lx2, b.y + b.h - 2.0, lw, lh, lw * 0.4, FRAME_STAND);
        }
        FrameStand::MonitorPedestal => {
            let neck_w = (b.w * 0.065).clamp(5.0, 18.0);
            let neck_h = (b.h * 0.11).clamp(8.0, 22.0);
            let base_w = (b.w * 0.30).clamp(28.0, 96.0);
            let base_h = (b.h * 0.026).clamp(3.0, 6.5);
            let cx = b.x + b.w * 0.5;
            fb.fill_rect(cx - neck_w * 0.5, b.y + b.h - 1.0, cx + neck_w * 0.5, b.y + b.h + neck_h, FRAME_STAND);
            fb.fill_round_rect(cx - base_w * 0.5, b.y + b.h + neck_h - base_h * 0.5, base_w, base_h, base_h * 0.5, FRAME_STAND);
        }
        _ => {}
    }

    // 3. Hardware side buttons for phones/flip.
    if spec.side_buttons && b.h >= 70.0 {
        let bw = (cf.bezel_t * 0.35).clamp(1.6, 3.2);
        fb.fill_round_rect(b.x + b.w - 0.8, b.y + b.h * 0.21, bw, b.h * 0.08, 1.0, FRAME_SIDE_BTN);
        fb.fill_round_rect(b.x + b.w - 0.8, b.y + b.h * 0.31, bw, b.h * 0.14, 1.0, FRAME_SIDE_BTN);
    }

    // 4. Matte olive-charcoal outer frame (`#262E29`).
    fb.fill_round_rect(b.x, b.y, b.w, b.h, cf.outer_r, FRAME_BEZEL);
    fb.stroke_round_rect(b.x + 0.4, b.y + 0.4, b.w - 0.8, b.h - 0.8, cf.outer_r, 0.8, FRAME_BEZEL_RIM);

    // 5. Screen content (live guest framebuffer OR reference demo preview).
    if let Some(guest_fb) = guest {
        fb.blit_rounded_scaled(guest_fb, s.x, s.y, s.w, s.h, cf.inner_r);
    } else {
        draw_sage_silk_screen(fb, s, cf.inner_r);
        draw_demo_content(fb, spec, s, cf.inner_r);
    }

    // 6. Automotive 15" bottom HVAC/rotary chin bezel (`22°C`, knob, `22°C`).
    if spec.stand == FrameStand::CarChin && cf.chin_h > 8.0 {
        let cy = b.y + b.h - cf.chin_h * 0.52;
        let knob_r = (cf.chin_h * 0.28).clamp(4.0, 12.0);
        fb.fill_circle(b.x + b.w * 0.5, cy, knob_r, 0xFFE6_EFE9);
        fb.stroke_circle(b.x + b.w * 0.5, cy, knob_r, 0.8, 0x550F_1D15);
        let ts = (cf.chin_h * 0.32).clamp(6.0, 10.5);
        fb.draw_text("22°C", b.x + cf.bezel_t + 6.0, cy + ts * 0.35, ts, 0xE6FF_FFFF);
        let tw = fb.measure_text("22°C", ts);
        fb.draw_text("22°C", b.x + b.w - cf.bezel_t - 6.0 - tw, cy + ts * 0.35, ts, 0xE6FF_FFFF);
    }

    // 7. Vertical / Horizontal hinge crease line for Foldables.
    match spec.hinge {
        FrameHinge::Vertical => {
            let hx = b.x + b.w * 0.5;
            fb.fill_rect(hx - 1.5, b.y + 1.0, hx + 1.5, b.y + b.h - 1.0, 0x44FF_FFFF);
            fb.fill_rect(hx - 0.5, b.y + 1.0, hx + 0.5, b.y + b.h - 1.0, 0x5500_0000);
        }
        FrameHinge::Horizontal => {
            let hy = b.y + b.h * 0.5;
            fb.fill_rect(b.x + 1.0, hy - 1.5, b.x + b.w - 1.0, hy + 1.5, 0x44FF_FFFF);
            fb.fill_rect(b.x + 1.0, hy - 0.5, b.x + b.w - 1.0, hy + 0.5, 0x5500_0000);
        }
        FrameHinge::None => {}
    }

    // 8. Camera cutout (Punch-Hole or Galaxy Tab S10 Ultra dual-pill notch).
    match spec.cutout {
        FrameCutout::PunchHole => {
            let r = (s.w * 0.036).clamp(2.2, 5.2);
            let cx = s.x + s.w * 0.5;
            let cy = s.y + (s.h * 0.055).clamp(6.0, 14.0);
            fb.fill_circle(cx, cy, r, 0xFF05_070A);
            fb.stroke_circle(cx, cy, r, 0.6, 0x33FF_FFFF);
        }
        FrameCutout::DualPill => {
            let pw = (s.w * 0.12).clamp(14.0, 32.0);
            let ph = (s.h * 0.045).clamp(4.0, 9.0);
            let px = s.x + (s.w - pw) * 0.5;
            let py = s.y + (s.h * 0.038).clamp(3.0, 8.0);
            fb.fill_round_rect(px, py, pw, ph, ph * 0.5, 0xFF05_070A);
            fb.stroke_round_rect(px, py, pw, ph, ph * 0.5, 0.6, 0x33FF_FFFF);
        }
        FrameCutout::None => {}
    }
}

/// Render crisp form-factor-accurate mini previews matching the 11 reference cards.
fn draw_demo_content(fb: &mut Framebuffer, spec: &FrameSpec, s: FrameRect, inner_r: f32) {
    let ts = (s.w.min(s.h) * 0.088).clamp(6.2, 10.5);
    let icon_s = (s.w.min(s.h) / 96.0).clamp(0.55, 1.0);
    match spec.id {
        "pixel-9-pro" | "galaxy-s25-ultra" | "pixel-8a-compact" => {
            fb.draw_text("21:44", s.x + 8.0, s.y + ts + 5.0, ts, 0xFFFF_FFFF);
            if spec.id == "galaxy-s25-ultra" {
                draw_battery_mini(fb, s.x + s.w - 11.0, s.y + 7.0, icon_s, 0xFFFF_FFFF);
            } else {
                draw_wifi_mini(fb, s.x + s.w - 13.0, s.y + 9.0, icon_s, 0xFFFF_FFFF);
            }
            let tw = fb.measure_text(spec.demo_tag, ts);
            fb.draw_text(spec.demo_tag, s.x + (s.w - tw) * 0.5, s.y + s.h - 14.0, ts, 0xF2FF_FFFF);
            fb.fill_round_rect(s.x + s.w * 0.25, s.y + s.h - 6.0, s.w * 0.5, 2.0, 1.0, 0xCCFF_FFFF);
        }
        "pixel-tablet-11" => {
            fb.draw_text("21:44", s.x + 8.0, s.y + ts + 5.0, ts, 0xFFFF_FFFF);
            draw_wifi_mini(fb, s.x + s.w - 14.0, s.y + 9.0, icon_s, 0xFFFF_FFFF);
            let card_h = (s.h * 0.28).clamp(16.0, 32.0);
            let card_y = s.y + (s.h - card_h) * 0.5;
            let cw = (s.w - 14.0) * 0.5;
            fb.fill_round_rect(s.x + 4.0, card_y, cw, card_h, 5.0, 0xF5FF_FFFF);
            fb.fill_round_rect(s.x + 10.0 + cw, card_y, cw, card_h, 5.0, 0xF5FF_FFFF);
            let lw = fb.measure_text("Panel Kiri", ts * 0.9);
            fb.draw_text("Panel Kiri", s.x + 4.0 + (cw - lw) * 0.5, card_y + card_h * 0.62, ts * 0.9, FRAME_INK);
            let rw = fb.measure_text("Split View", ts * 0.9);
            fb.draw_text("Split View", s.x + 10.0 + cw + (cw - rw) * 0.5, card_y + card_h * 0.62, ts * 0.9, FRAME_INK);
            fb.fill_round_rect(s.x + s.w * 0.28, s.y + s.h - 6.0, s.w * 0.44, 2.0, 1.0, 0xCCFF_FFFF);
        }
        "galaxy-tab-s10-ultra" => {
            fb.draw_text("DeX Mode", s.x + 8.0, s.y + ts + 4.0, ts * 0.92, 0xE6FF_FFFF);
            draw_battery_mini(fb, s.x + s.w - 12.0, s.y + 6.0, icon_s, 0xFFFF_FFFF);
            let tw = fb.measure_text(spec.demo_tag, ts);
            fb.draw_text(spec.demo_tag, s.x + (s.w - tw) * 0.5, s.y + s.h * 0.53, ts, 0xFFFF_FFFF);
            fb.fill_round_rect(s.x + s.w * 0.30, s.y + s.h - 6.0, s.w * 0.40, 2.0, 1.0, 0xCCFF_FFFF);
        }
        "pixel-fold-2" => {
            fb.draw_text("21:44", s.x + 8.0, s.y + ts + 5.0, ts, 0xFFFF_FFFF);
            draw_wifi_mini(fb, s.x + s.w - 13.0, s.y + 9.0, icon_s, 0xFFFF_FFFF);
            fb.draw_text("Layar Kiri", s.x + 8.0, s.y + s.h - 10.0, ts * 0.88, 0xF2FF_FFFF);
            fb.draw_text("Layar Kanan", s.x + s.w * 0.5 + 6.0, s.y + s.h - 10.0, ts * 0.88, 0xF2FF_FFFF);
        }
        "galaxy-z-flip-6" => {
            fb.draw_text("21:44", s.x + 7.0, s.y + ts + 5.0, ts * 0.92, 0xFFFF_FFFF);
            let tw = fb.measure_text(spec.demo_tag, ts * 0.92);
            fb.draw_text(spec.demo_tag, s.x + (s.w - tw) * 0.5, s.y + s.h - 14.0, ts * 0.92, 0xF2FF_FFFF);
            fb.fill_round_rect(s.x + s.w * 0.25, s.y + s.h - 6.0, s.w * 0.5, 2.0, 1.0, 0xCCFF_FFFF);
        }
        "android-tv-4k-55" => {
            fb.draw_text("Google TV", s.x + 8.0, s.y + ts + 5.0, ts, 0xF2FF_FFFF);
            let tw = fb.measure_text("21:44", ts);
            fb.draw_text("21:44", s.x + s.w - tw - 8.0, s.y + ts + 5.0, ts, 0xF2FF_FFFF);
            let gap = 5.0;
            let cw = (s.w - 16.0 - gap * 2.0) / 3.0;
            let ch = (s.h * 0.30).clamp(16.0, 32.0);
            let cy = s.y + s.h * 0.52;
            for (i, lbl) in ["Film", "Serial", "Aplikasi"].iter().enumerate() {
                let cx = s.x + 8.0 + i as f32 * (cw + gap);
                fb.fill_round_rect(cx, cy, cw, ch, 4.0, 0xF5FF_FFFF);
                let lw = fb.measure_text(lbl, ts * 0.88);
                fb.draw_text(lbl, cx + (cw - lw) * 0.5, cy + ch * 0.64, ts * 0.88, FRAME_INK);
            }
        }
        "google-tv-monitor-32" => {
            fb.draw_text("Ambient Mode", s.x + 8.0, s.y + ts + 5.0, ts * 0.92, 0xF2FF_FFFF);
            fb.stroke_round_rect(s.x + s.w - 16.0, s.y + 6.0, 8.0, 6.0, 1.0, 0.9, 0xE6FF_FFFF);
            let cw = fb.measure_text("21:44", ts * 1.4);
            fb.draw_text("21:44", s.x + (s.w - cw) * 0.5, s.y + s.h * 0.66, ts * 1.4, 0xFFFF_FFFF);
        }
        "automotive-15" => {
            let gap = 4.0;
            let m_w = (s.w - 12.0 - gap) * 0.56;
            let r_w = (s.w - 12.0 - gap) * 0.44;
            let ch = s.h - 10.0;
            fb.fill_round_rect(s.x + 6.0, s.y + 5.0, m_w, ch, inner_r.min(5.0), 0xF2FF_FFFF);
            fb.fill_round_rect(s.x + 6.0 + m_w + gap, s.y + 5.0, r_w, ch, inner_r.min(5.0), 0xF2FF_FFFF);
            fb.draw_text("Maps", s.x + 10.0, s.y + ts + 7.0, ts * 0.88, FRAME_FOREST);
            fb.draw_text(spec.demo_tag, s.x + 10.0, s.y + ch - 2.0, ts * 0.78, FRAME_INK);
            fb.draw_text("Media", s.x + 10.0 + m_w + gap, s.y + ts + 7.0, ts * 0.88, FRAME_INK);
            // Tiny play triangle
            let px = s.x + 12.0 + m_w + gap;
            let py = s.y + ch - 5.0;
            fb.draw_line(px, py - 4.0, px, py + 2.0, 1.0, FRAME_FOREST);
            fb.draw_line(px, py - 4.0, px + 4.5, py - 1.0, 1.0, FRAME_FOREST);
            fb.draw_line(px + 4.5, py - 1.0, px, py + 2.0, 1.0, FRAME_FOREST);
        }
        _ => {
            // Auto Ultrawide 12.3" Coolwalk UI + tiny car badge right
            let cr = (s.h * 0.24).clamp(6.0, 14.0);
            fb.fill_circle(s.x + 16.0, s.y + s.h * 0.5, cr, FRAME_FOREST);
            fb.draw_text("A", s.x + 13.0, s.y + s.h * 0.5 + 3.5, ts, 0xFFFF_FFFF);
            fb.draw_text("Coolwalk UI", s.x + 32.0, s.y + s.h * 0.45, ts * 0.92, 0xFFFF_FFFF);
            fb.draw_text("24:9 Panoramic", s.x + 32.0, s.y + s.h * 0.70, ts * 0.78, 0xCCFF_FFFF);
            let rx = s.x + s.w - 16.0;
            let ry = s.y + s.h * 0.5;
            fb.stroke_round_rect(rx - 5.0, ry - 3.0, 10.0, 5.5, 1.6, 1.0, 0xE6FF_FFFF);
            fb.fill_circle(rx - 2.8, ry + 3.2, 1.1, 0xE6FF_FFFF);
            fb.fill_circle(rx + 2.8, ry + 3.2, 1.1, 0xE6FF_FFFF);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_all_11_frames_in_exact_categories() {
        assert_eq!(HARDWARE_FRAMES.len(), 11);
        assert_eq!(count_category(FrameCategory::Mobile), 3);
        assert_eq!(count_category(FrameCategory::Tablet), 2);
        assert_eq!(count_category(FrameCategory::Foldable), 2);
        assert_eq!(count_category(FrameCategory::Tv), 2);
        assert_eq!(count_category(FrameCategory::Car), 2);
    }

    #[test]
    fn render_all_11_frames_contact_sheet() {
        let cols = 4u32;
        let cell_w = 240u32;
        let cell_h = 220u32;
        let mut fb = Framebuffer::new(cols * cell_w, 3 * cell_h, 0xFFFF_FFFF);
        for (i, spec) in HARDWARE_FRAMES.iter().enumerate() {
            let cx = (i as u32 % cols) * cell_w;
            let cy = (i as u32 / cols) * cell_h;
            let cf = layout_frame(spec, cx as f32 + 16.0, cy as f32 + 16.0, cell_w as f32 - 32.0, cell_h as f32 - 54.0);
            draw_hardware_frame(&mut fb, spec, &cf, None);
            let lbl = format!("{}. {}", spec.num, spec.name);
            let tw = fb.measure_text(&lbl, 11.0);
            fb.draw_text(&lbl, cx as f32 + (cell_w as f32 - tw) * 0.5, cy as f32 + cell_h as f32 - 14.0, 11.0, FRAME_INK);
        }
        let target = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/exact-all-11-frames.png");
        std::fs::write(&target, fb.encode_png().expect("png")).expect("write");
    }
}
