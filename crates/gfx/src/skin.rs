//! Per-SDK Android era skins, drawn clean-room from scratch.
//!
//! Each supported API level carries its own era look instead of one
//! shared theme: Material 2 (Android 11), Material You (12/12L),
//! themed icons (13), the refined tonal look (14), and the vibrant
//! rounded-square look (15). No Google assets are copied; every shape
//! and wallpaper below is procedural geometry invented for this crate.
//!
//! Other crates program against [`AndroidSkin::for_api`],
//! [`draw_icon_shape`], and [`Framebuffer::fill_skin_wallpaper`].

use std::sync::{Mutex, OnceLock};

use super::Framebuffer;

/// Adaptive-icon mask shape for one era.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconShape {
    Circle,
    Squircle,
    RoundedSquare,
    Teardrop,
}

/// Quick-settings tile layout language for one era.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QsStyle {
    /// Android 11: small compact tiles in a dense grid.
    CompactTiles,
    /// Android 12-13: big two-column pill tiles.
    LargePills,
    /// Android 14-15: tonal pill tiles with softer contrast.
    TonalPills,
}

/// The complete visual identity of one Android release era.
///
/// Colors are `0xAARRGGBB`. `accent_soft` is the tonal container color
/// paired with `accent` (search pill, selected tiles, themed icons).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AndroidSkin {
    pub api: u32,
    pub release: &'static str,
    pub era: &'static str,
    pub accent: u32,
    pub accent_soft: u32,
    pub icon_shape: IconShape,
    pub themed_icons: bool,
    pub qs_style: QsStyle,
    pub notif_radius: f32,
    pub tile_radius: f32,
    pub dock_glass: bool,
    pub glance_big_clock: bool,
    pub status_clock_size: f32,
    pub battery_percent_inside: bool,
    pub nav_pill_width: f32,
}

impl AndroidSkin {
    /// API levels with a dedicated era skin.
    pub const SUPPORTED: [u32; 7] = [30, 31, 32, 33, 34, 35, 36];

    /// Skin for `api`, clamped to the supported range: below 30 uses
    /// the Android 11 skin, above 36 uses the Android 16 skin.
    pub fn for_api(api: u32) -> Self {
        match api {
            0..=30 => Self {
                // Android 11, Material 2: blue accent, circle icons,
                // compact QS tiles, no dock glass, classic battery.
                api: 30,
                release: "11",
                era: "Material 2",
                accent: 0xFF1A_73E8,
                accent_soft: 0xFFD3_E3FD,
                icon_shape: IconShape::Circle,
                themed_icons: false,
                qs_style: QsStyle::CompactTiles,
                notif_radius: 16.0,
                tile_radius: 12.0,
                dock_glass: false,
                glance_big_clock: false,
                status_clock_size: 13.0,
                battery_percent_inside: false,
                nav_pill_width: 108.0,
            },
            31 => Self {
                // Android 12, Material You: squircle icons, large QS
                // pills, big glance clock, glass dock appears.
                api: 31,
                release: "12",
                era: "Material You",
                accent: 0xFF5B_7FFF,
                accent_soft: 0xFFE0_E4FF,
                icon_shape: IconShape::Squircle,
                themed_icons: false,
                qs_style: QsStyle::LargePills,
                notif_radius: 28.0,
                tile_radius: 28.0,
                dock_glass: true,
                glance_big_clock: true,
                status_clock_size: 14.0,
                battery_percent_inside: false,
                nav_pill_width: 120.0,
            },
            32 => Self {
                // Android 12L: Material You tuned for large screens,
                // cooler teal-blue accent, slightly tighter radii.
                api: 32,
                release: "12L",
                era: "Material You 12L",
                accent: 0xFF2E_7D9B,
                accent_soft: 0xFFD6_EAF2,
                icon_shape: IconShape::Squircle,
                themed_icons: false,
                qs_style: QsStyle::LargePills,
                notif_radius: 26.0,
                tile_radius: 26.0,
                dock_glass: true,
                glance_big_clock: true,
                status_clock_size: 14.5,
                battery_percent_inside: false,
                nav_pill_width: 128.0,
            },
            33 => Self {
                // Android 13: sage/forest Material You themed icons matching reference.
                api: 33,
                release: "13",
                era: "Material You sage",
                accent: 0xFF0B_5D38,
                accent_soft: 0xFFCF_EAD8,
                icon_shape: IconShape::Squircle,
                themed_icons: true,
                qs_style: QsStyle::LargePills,
                notif_radius: 24.0,
                tile_radius: 24.0,
                dock_glass: true,
                glance_big_clock: true,
                status_clock_size: 14.0,
                battery_percent_inside: false,
                nav_pill_width: 116.0,
            },
            34 => Self {
                // Android 14: refined tonal QS, teardrop icons,
                // battery percent moves inside the pill.
                api: 34,
                release: "14",
                era: "Material You refined",
                accent: 0xFF6C_4AB0,
                accent_soft: 0xFFE8_DEFF,
                icon_shape: IconShape::Teardrop,
                themed_icons: true,
                qs_style: QsStyle::TonalPills,
                notif_radius: 22.0,
                tile_radius: 22.0,
                dock_glass: true,
                glance_big_clock: true,
                status_clock_size: 14.5,
                battery_percent_inside: true,
                nav_pill_width: 104.0,
            },
            35 => Self {
                // Android 15: vibrant accent, rounded-square icons,
                // tighter radii, shorter gesture pill.
                api: 35,
                release: "15",
                era: "Material You vibrant",
                accent: 0xFFC2_187A,
                accent_soft: 0xFFFB_D7EA,
                icon_shape: IconShape::RoundedSquare,
                themed_icons: true,
                qs_style: QsStyle::TonalPills,
                notif_radius: 20.0,
                tile_radius: 20.0,
                dock_glass: true,
                glance_big_clock: true,
                status_clock_size: 15.0,
                battery_percent_inside: true,
                nav_pill_width: 92.0,
            },
            _ => Self {
                // Android 16: Material 3 Expressive sage/forest matching reference images.
                api: 36,
                release: "16",
                era: "Material 3 Expressive",
                accent: 0xFF0A_5734,
                accent_soft: 0xFFCC_E9D6,
                icon_shape: IconShape::RoundedSquare,
                themed_icons: true,
                qs_style: QsStyle::TonalPills,
                notif_radius: 24.0,
                tile_radius: 24.0,
                dock_glass: true,
                glance_big_clock: false,
                status_clock_size: 14.0,
                battery_percent_inside: false,
                nav_pill_width: 112.0,
            },
        }
    }
}

// ---------------------------------------------------------------------------
// Small color helpers shared inside the crate
// ---------------------------------------------------------------------------

pub(crate) fn with_alpha(color: u32, alpha: u8) -> u32 {
    (color & 0x00FF_FFFF) | ((alpha as u32) << 24)
}

/// Linear mix of two `0xAARRGGBB` colors; alpha comes from `a`.
pub(crate) fn mix_argb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let chan = |shift: u32| {
        let ca = ((a >> shift) & 0xff) as f32;
        let cb = ((b >> shift) & 0xff) as f32;
        (ca + (cb - ca) * t).round().clamp(0.0, 255.0) as u32
    };
    (a & 0xFF00_0000) | (chan(16) << 16) | (chan(8) << 8) | chan(0)
}

fn blend_over(src: u32, dst: u32) -> u32 {
    let sa = (src >> 24) & 0xff;
    if sa == 0xff {
        return src;
    }
    if sa == 0 {
        return dst;
    }
    let inv = 255 - sa;
    let chan = |s: u32, d: u32| (s * sa + d * inv + 127) / 255;
    0xFF00_0000
        | (chan((src >> 16) & 0xff, (dst >> 16) & 0xff) << 16)
        | (chan((src >> 8) & 0xff, (dst >> 8) & 0xff) << 8)
        | chan(src & 0xff, dst & 0xff)
}

fn rgb_of(color: u32) -> [f32; 3] {
    [
        ((color >> 16) & 0xff) as f32,
        ((color >> 8) & 0xff) as f32,
        (color & 0xff) as f32,
    ]
}

fn hex(rgb: u32) -> [f32; 3] {
    rgb_of(rgb)
}

fn mix_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Rotate hue by `degrees` (YIQ rotation matrix, luminance-preserving).
fn hue_rotate(c: [f32; 3], degrees: f32) -> [f32; 3] {
    if degrees == 0.0 {
        return c;
    }
    let a = degrees.to_radians();
    let (cos, sin) = (a.cos(), a.sin());
    [
        (0.299 + 0.701 * cos + 0.168 * sin) * c[0]
            + (0.587 - 0.587 * cos + 0.330 * sin) * c[1]
            + (0.114 - 0.114 * cos - 0.500 * sin) * c[2],
        (0.299 - 0.299 * cos - 0.328 * sin) * c[0]
            + (0.587 + 0.413 * cos + 0.035 * sin) * c[1]
            + (0.114 - 0.114 * cos + 0.292 * sin) * c[2],
        (0.299 - 0.300 * cos + 1.250 * sin) * c[0]
            + (0.587 - 0.588 * cos - 1.050 * sin) * c[1]
            + (0.114 + 0.886 * cos - 0.203 * sin) * c[2],
    ]
}

// ---------------------------------------------------------------------------
// Icon shapes (SDF anti-aliased, HiDPI aware)
// ---------------------------------------------------------------------------

/// Signed distance to the era icon mask centered at the origin.
/// Negative inside. `r` is the half-size of the mask.
fn icon_shape_sdf(shape: IconShape, dx: f32, dy: f32, r: f32) -> f32 {
    match shape {
        IconShape::Circle => (dx * dx + dy * dy).sqrt() - r,
        IconShape::Squircle => {
            // Superellipse |x|^4 + |y|^4 = r^4, distance approximated
            // from the implicit value (plenty for 1px AA coverage).
            let nx = dx / r;
            let ny = dy / r;
            let nx2 = nx * nx;
            let ny2 = ny * ny;
            // (x^4 + y^4)^(1/4) == sqrt(sqrt(x^4 + y^4)) for x^4+y^4 >= 0;
            // two hardware sqrts instead of a powf per pixel.
            let f = (nx2 * nx2 + ny2 * ny2).sqrt().sqrt();
            (f - 1.0) * r
        }
        IconShape::RoundedSquare => round_box_sdf(dx, dy, r, r * 0.28),
        IconShape::Teardrop => {
            // Three generously rounded corners and one near-sharp
            // corner pointing top-right.
            let corner = if dx > 0.0 && dy < 0.0 {
                r * 0.10
            } else {
                r * 0.88
            };
            round_box_sdf(dx, dy, r, corner)
        }
    }
}

fn round_box_sdf(dx: f32, dy: f32, half: f32, corner: f32) -> f32 {
    let qx = dx.abs() - (half - corner);
    let qy = dy.abs() - (half - corner);
    // Sqrt only needed in the corner squares (exact same distance).
    if qx > 0.0 && qy > 0.0 {
        (qx * qx + qy * qy).sqrt() - corner
    } else {
        qx.max(qy) - corner
    }
}

/// Fill the era icon mask at (`cx`, `cy`) with half-size `r` in `color`.
/// Callers paint the glyph on top; themed-icon eras typically pass
/// `skin.accent_soft` here and `skin.accent` for the glyph.
pub fn draw_icon_shape(
    fb: &mut Framebuffer,
    cx: f32,
    cy: f32,
    r: f32,
    color: u32,
    skin: &AndroidSkin,
) {
    if r <= 0.0 {
        return;
    }
    let s = fb.scale;
    let (pcx, pcy, pr) = (cx * s, cy * s, r * s);
    let base_a = ((color >> 24) & 0xff) as f32 / 255.0;
    if base_a <= 0.0 {
        return;
    }
    let x0 = ((pcx - pr - 1.5).floor() as i32).max(0);
    let y0 = ((pcy - pr - 1.5).floor() as i32).max(0);
    let x1 = ((pcx + pr + 1.5).ceil() as i32).min(fb.width as i32);
    let y1 = ((pcy + pr + 1.5).ceil() as i32).min(fb.height as i32);
    for iy in y0..y1 {
        let dy = iy as f32 + 0.5 - pcy;
        let row = iy as usize * fb.width as usize;
        for ix in x0..x1 {
            let dx = ix as f32 + 0.5 - pcx;
            let dist = icon_shape_sdf(skin.icon_shape, dx, dy, pr);
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let a = (cov * base_a * 255.0).round() as u8;
            if a > 0 {
                let idx = row + ix as usize;
                fb.pixels[idx] = blend_over(with_alpha(color, a), fb.pixels[idx]);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Procedural era wallpapers (cached like the aurora wallpaper)
// ---------------------------------------------------------------------------

/// [base_top, base_bottom, shape_a, shape_b, shape_c] per era/theme.
fn era_palette(api: u32, dark: bool) -> [[f32; 3]; 5] {
    match (api, dark) {
        (30, true) => [
            hex(0x0B2A4A),
            hex(0x06283D),
            hex(0x1A73E8),
            hex(0x00ACC1),
            hex(0x4FC3F7),
        ],
        (30, false) => [
            hex(0xDCEEFF),
            hex(0xC8F0EE),
            hex(0x4285F4),
            hex(0x00ACC1),
            hex(0x90CAF9),
        ],
        (31, true) => [
            hex(0x1C1B2E),
            hex(0x232038),
            hex(0x8E7CC3),
            hex(0x7FB3D5),
            hex(0xC39BD3),
        ],
        (31, false) => [
            hex(0xF3EFFF),
            hex(0xE8F0FE),
            hex(0xC5B3F0),
            hex(0xA8C8F0),
            hex(0xF0C6E0),
        ],
        (32, true) => [
            hex(0x14202B),
            hex(0x1B2A33),
            hex(0x6FA8B8),
            hex(0x87B5A2),
            hex(0x7C9CC4),
        ],
        (32, false) => [
            hex(0xEAF4F4),
            hex(0xE3EEF7),
            hex(0xA9D6D0),
            hex(0xB7DDBE),
            hex(0xAECDF0),
        ],
        (33, true) => [
            // Organic sage-green silk wallpaper matching user reference image 2
            hex(0x28352D),
            hex(0x1E2922),
            hex(0x52695B),
            hex(0x88A090),
            hex(0x3D5245),
        ],
        (33, false) => [
            // Organic sage-green silk wallpaper (light host / guest theme)
            hex(0x314037),
            hex(0x232F28),
            hex(0x6C8274),
            hex(0xA6B8AA),
            hex(0x475A4E),
        ],
        (34, true) => [
            hex(0x160E2E),
            hex(0x241243),
            hex(0x6C4AB0),
            hex(0x9D7BFF),
            hex(0x4A2E8F),
        ],
        (34, false) => [
            hex(0xEFE9FF),
            hex(0xE3D9FF),
            hex(0xB39DDB),
            hex(0x9575CD),
            hex(0xD1C4E9),
        ],
        (35, true) => [
            hex(0x2E0E24),
            hex(0x3D1230),
            hex(0xC2187A),
            hex(0xFF7043),
            hex(0x7C4DFF),
        ],
        (35, false) => [
            hex(0xFFF0F5),
            hex(0xFFE8E0),
            hex(0xF06292),
            hex(0xFFAB91),
            hex(0xBA68C8),
        ],
        (_, true) => [
            // Android 16 Material 3 Expressive sage silk (deep forest organic wave).
            hex(0x24332A),
            hex(0x18241D),
            hex(0x4C6656),
            hex(0x8AA493),
            hex(0x364D3E),
        ],
        (_, false) => [
            // Android 16 sage silk (light theme, white text remains crisp).
            hex(0x2E3F35),
            hex(0x202D25),
            hex(0x647E6E),
            hex(0xA2B9AA),
            hex(0x42574A),
        ],
    }
}

/// One wallpaper pixel. `nx`/`ny` are 0..1 across the screen,
/// `aspect` is height/width so circles stay round on tall phones.
fn wallpaper_shade(
    api: u32,
    dark: bool,
    nx: f32,
    ny: f32,
    aspect: f32,
    pal: &[[f32; 3]; 5],
) -> [f32; 3] {
    let mut c = mix_rgb(pal[0], pal[1], ny);
    // Aspect-corrected point, origin at screen center.
    let px = nx - 0.5;
    let py = (ny - 0.5) * aspect;
    let dist = |cx: f32, cy: f32| {
        let dx = px - cx;
        let dy = py - cy;
        (dx * dx + dy * dy).sqrt()
    };
    match api {
        30 => {
            // Geometric blue/teal: diagonal split + hard bands.
            let diag = smoothstep(0.55, 0.75, nx * 0.7 + ny * 0.6);
            c = mix_rgb(c, pal[3], diag * 0.55);
            let band = (0.5 + 0.5 * ((nx * 5.0 + ny * 3.0) * std::f32::consts::PI).sin()).powi(3);
            c = mix_rgb(c, pal[2], band * 0.45);
            let tri = smoothstep(0.9, 1.15, nx + ny * 1.4);
            c = mix_rgb(c, pal[4], tri * 0.35);
        }
        31 | 32 => {
            // Material You pastel blobs; 12L shifts them outward.
            let spread = if api == 32 { 0.10 } else { 0.0 };
            let strength = if dark { 0.55 } else { 0.75 };
            let blobs = [
                (-0.28 - spread, -0.55, 0.85, pal[2]),
                (0.34 + spread, -0.05, 0.75, pal[3]),
                (-0.10, 0.62, 0.80, pal[4]),
            ];
            for (cx, cy, rad, col) in blobs {
                let d = (dist(cx, cy) / rad).min(1.0);
                let fall = (1.0 - d * d).powi(2) * strength;
                c = mix_rgb(c, col, fall);
            }
        }
        33 => {
            // Tonal waves flowing down the screen.
            let wave =
                0.5 + 0.5 * ((ny * 4.5 + (nx * 3.1).sin() * 0.55) * std::f32::consts::PI).sin();
            c = mix_rgb(c, pal[2], wave.powi(2) * 0.55);
            let wave2 = 0.5
                + 0.5 * ((ny * 2.2 - (nx * 2.3).cos() * 0.7 + 0.4) * std::f32::consts::PI).sin();
            c = mix_rgb(c, pal[3], wave2.powi(3) * 0.40);
            c = mix_rgb(c, pal[4], smoothstep(0.75, 1.0, ny) * 0.30);
        }
        34 => {
            // Deep violet concentric rings around an upper glow.
            let d = dist(0.0, -0.45);
            let ring = smoothstep(0.30, 0.95, 0.5 + 0.5 * (d * 30.0 - 1.2).sin());
            c = mix_rgb(c, pal[2], ring * 0.55);
            let glow = (-d * d * 3.5).exp();
            c = mix_rgb(c, pal[3], glow * 0.55);
            c = mix_rgb(c, pal[4], smoothstep(0.65, 1.0, ny) * 0.35);
        }
        _ => {
            // Vibrant overlapping shapes with near-hard edges.
            let shapes = [
                (-0.30, -0.62, 0.52, pal[2], 0.85),
                (0.38, -0.18, 0.44, pal[3], 0.80),
                (-0.18, 0.42, 0.58, pal[4], 0.75),
                (0.34, 0.78, 0.40, pal[2], 0.70),
            ];
            for (cx, cy, rad, col, alpha) in shapes {
                let edge = smoothstep(rad, rad - 0.035, dist(cx, cy));
                c = mix_rgb(c, col, edge * alpha);
            }
            let slash = smoothstep(0.02, 0.0, (nx * 0.8 + ny - 0.95).abs());
            c = mix_rgb(c, pal[3], slash * 0.5);
        }
    }
    c
}

fn bilerp_argb(p00: u32, p10: u32, p01: u32, p11: u32, u: f32, v: f32) -> u32 {
    let chan = |shift: u32| -> u32 {
        let c00 = ((p00 >> shift) & 0xff) as f32;
        let c10 = ((p10 >> shift) & 0xff) as f32;
        let c01 = ((p01 >> shift) & 0xff) as f32;
        let c11 = ((p11 >> shift) & 0xff) as f32;
        let top = c00 + (c10 - c00) * u;
        let bot = c01 + (c11 - c01) * u;
        (top + (bot - top) * v).round().clamp(0.0, 255.0) as u32
    };
    0xFF00_0000 | (chan(16) << 16) | (chan(8) << 8) | chan(0)
}

impl Framebuffer {
    /// Fill with the era wallpaper for `skin`: geometric blue/teal
    /// (11), pastel Material You blobs (12/12L), tonal waves (13),
    /// deep violet rings (14), vibrant shapes (15). `preset` (0-3)
    /// rotates the palette hue. Cached at logical resolution and
    /// bilinearly upsampled, exactly like the aurora wallpaper.
    pub fn fill_skin_wallpaper(&mut self, dark: bool, skin: &AndroidSkin, preset: u8) {
        type WallCache = (u32, u32, bool, u32, u32, u8, Vec<u32>);
        static CACHE: OnceLock<Mutex<Option<WallCache>>> = OnceLock::new();
        let mutex = CACHE.get_or_init(|| Mutex::new(None));
        let preset = preset % 4;
        let api = skin.api.clamp(30, 36);
        let cw = (self.width as f32 / self.scale).round().max(1.0) as u32;
        let ch = (self.height as f32 / self.scale).round().max(1.0) as u32;
        // Final-size cache: skip the per-frame bilinear upsample entirely
        // once this exact (final dims, logical dims, era, accent, preset)
        // wallpaper has been rendered — later frames are one memcpy.
        type FinalCache = (u32, u32, u32, u32, bool, u32, u32, u8, Vec<u32>);
        static FINAL_CACHE: OnceLock<Mutex<Option<FinalCache>>> = OnceLock::new();
        let final_mutex = FINAL_CACHE.get_or_init(|| Mutex::new(None));
        {
            if let Ok(fguard) = final_mutex.lock() {
                if let Some((fw, fh, fcw, fch, fd, fa, facc, fp, ref px)) = *fguard {
                    if fw == self.width
                        && fh == self.height
                        && fcw == cw
                        && fch == ch
                        && fd == dark
                        && fa == api
                        && facc == skin.accent
                        && fp == preset
                        && px.len() == self.pixels.len()
                    {
                        self.pixels.copy_from_slice(px);
                        return;
                    }
                }
            }
        }
        let mut guard = match mutex.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let cache_valid = matches!(
            *guard,
            Some((w, h, d, a, accent, p, ref px))
                if w == cw && h == ch && d == dark && a == api
                    && accent == skin.accent && p == preset
                    && px.len() == (cw * ch) as usize
        );
        if !cache_valid {
            let need = (cw * ch) as usize;
            let mut buf = match guard.take() {
                Some((_, _, _, _, _, _, mut existing)) => {
                    existing.clear();
                    if existing.capacity() < need {
                        existing.reserve(need - existing.capacity());
                    }
                    existing
                }
                None => Vec::with_capacity(need),
            };
            let mut pal = era_palette(api, dark);
            // Tie the main shape color to the skin accent, then let
            // the preset rotate the whole palette.
            pal[2] = mix_rgb(pal[2], rgb_of(skin.accent), 0.30);
            let hue = preset as f32 * 55.0;
            for col in pal.iter_mut() {
                *col = hue_rotate(*col, hue);
            }
            let w = cw.max(1) as f32;
            let h = ch.max(1) as f32;
            let aspect = h / w;
            for y in 0..ch {
                let ny = y as f32 / h;
                for x in 0..cw {
                    let nx = x as f32 / w;
                    let c = wallpaper_shade(api, dark, nx, ny, aspect, &pal);
                    // Tiny deterministic dither removes 8-bit banding.
                    let n = (((x.wrapping_mul(374761393)) ^ (y.wrapping_mul(668265263))) & 0xff)
                        as f32
                        / 255.0
                        - 0.5;
                    buf.push(
                        0xFF00_0000
                            | (((c[0] + n).clamp(0.0, 255.0) as u32) << 16)
                            | (((c[1] + n).clamp(0.0, 255.0) as u32) << 8)
                            | ((c[2] + n).clamp(0.0, 255.0) as u32),
                    );
                }
            }
            *guard = Some((cw, ch, dark, api, skin.accent, preset, buf));
        }
        let Some((_, _, _, _, _, _, ref src)) = *guard else {
            return;
        };
        if cw == self.width && ch == self.height {
            self.pixels.copy_from_slice(src);
            if let Ok(mut fguard) = final_mutex.lock() {
                *fguard = Some((
                    self.width,
                    self.height,
                    cw,
                    ch,
                    dark,
                    api,
                    skin.accent,
                    preset,
                    self.pixels.clone(),
                ));
            }
            return;
        }
        let max_sx = (cw - 1) as usize;
        let max_sy = (ch - 1) as usize;
        let dw = self.width.max(1) as f32;
        let dh = self.height.max(1) as f32;
        for y in 0..self.height {
            let fy = ((y as f32 + 0.5) * ch as f32 / dh - 0.5).clamp(0.0, max_sy as f32);
            let sy0 = fy.floor() as usize;
            let sy1 = (sy0 + 1).min(max_sy);
            let v = fy - sy0 as f32;
            let r0 = sy0 * cw as usize;
            let r1 = sy1 * cw as usize;
            let dst_row = y as usize * self.width as usize;
            for x in 0..self.width {
                let fx = ((x as f32 + 0.5) * cw as f32 / dw - 0.5).clamp(0.0, max_sx as f32);
                let sx0 = fx.floor() as usize;
                let sx1 = (sx0 + 1).min(max_sx);
                let u = fx - sx0 as f32;
                self.pixels[dst_row + x as usize] = bilerp_argb(
                    src[r0 + sx0],
                    src[r0 + sx1],
                    src[r1 + sx0],
                    src[r1 + sx1],
                    u,
                    v,
                );
            }
        }
        if let Ok(mut fguard) = final_mutex.lock() {
            *fguard = Some((
                self.width,
                self.height,
                cw,
                ch,
                dark,
                api,
                skin.accent,
                preset,
                self.pixels.clone(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_range_and_clamping() {
        assert_eq!(AndroidSkin::SUPPORTED, [30, 31, 32, 33, 34, 35, 36]);
        assert_eq!(AndroidSkin::for_api(0).api, 30);
        assert_eq!(AndroidSkin::for_api(29).api, 30);
        assert_eq!(AndroidSkin::for_api(36).api, 36);
        assert_eq!(AndroidSkin::for_api(999).api, 36);
        for api in AndroidSkin::SUPPORTED {
            assert_eq!(AndroidSkin::for_api(api).api, api);
        }
    }

    #[test]
    fn every_api_skin_is_distinct() {
        let skins: Vec<AndroidSkin> = AndroidSkin::SUPPORTED
            .iter()
            .map(|&api| AndroidSkin::for_api(api))
            .collect();
        for i in 0..skins.len() {
            for j in (i + 1)..skins.len() {
                let (a, b) = (skins[i], skins[j]);
                assert_ne!(a.accent, b.accent, "accent {} vs {}", a.api, b.api);
                assert_ne!(a.accent_soft, b.accent_soft, "soft {} vs {}", a.api, b.api);
                assert_ne!(a.era, b.era, "era {} vs {}", a.api, b.api);
                assert_ne!(a.release, b.release);
                assert!(
                    (a.nav_pill_width - b.nav_pill_width).abs() > 0.01,
                    "nav pill {} vs {}",
                    a.api,
                    b.api
                );
                assert!(
                    a.icon_shape != b.icon_shape
                        || (a.notif_radius - b.notif_radius).abs() > 0.01
                        || (a.tile_radius - b.tile_radius).abs() > 0.01,
                    "shape/radius {} vs {}",
                    a.api,
                    b.api
                );
            }
        }
    }

    #[test]
    fn era_contracts() {
        let s30 = AndroidSkin::for_api(30);
        assert_eq!(s30.icon_shape, IconShape::Circle);
        assert_eq!(s30.qs_style, QsStyle::CompactTiles);
        assert!(!s30.dock_glass);
        assert!(!s30.themed_icons);
        assert!(!s30.glance_big_clock);
        for api in [31, 32] {
            let s = AndroidSkin::for_api(api);
            assert_eq!(s.qs_style, QsStyle::LargePills, "api {api}");
            assert!(s.glance_big_clock, "api {api}");
            assert!(s.dock_glass, "api {api}");
        }
        assert!(AndroidSkin::for_api(33).themed_icons);
        assert_eq!(
            AndroidSkin::for_api(35).icon_shape,
            IconShape::RoundedSquare
        );
        assert!(AndroidSkin::for_api(34).battery_percent_inside);
        assert!(AndroidSkin::for_api(35).battery_percent_inside);
        assert!(!AndroidSkin::for_api(33).battery_percent_inside);
    }

    #[test]
    fn wallpaper_differs_between_eras() {
        let renders: Vec<Vec<u32>> = AndroidSkin::SUPPORTED
            .iter()
            .map(|&api| {
                let mut fb = Framebuffer::new(96, 160, 0xFF00_0000);
                fb.fill_skin_wallpaper(true, &AndroidSkin::for_api(api), 0);
                fb.pixels
            })
            .collect();
        for i in 0..renders.len() {
            for j in (i + 1)..renders.len() {
                let differing = renders[i]
                    .iter()
                    .zip(renders[j].iter())
                    .filter(|(a, b)| a != b)
                    .count();
                assert!(
                    differing > renders[i].len() / 5,
                    "wallpaper {} vs {}: only {differing} differing pixels",
                    AndroidSkin::SUPPORTED[i],
                    AndroidSkin::SUPPORTED[j]
                );
            }
        }
        // Light theme renders too and differs from dark.
        let mut light = Framebuffer::new(96, 160, 0xFF00_0000);
        light.fill_skin_wallpaper(false, &AndroidSkin::for_api(31), 0);
        assert_ne!(light.pixels, renders[1]);
    }

    #[test]
    fn wallpaper_preset_shifts_palette() {
        let skin = AndroidSkin::for_api(33);
        let mut a = Framebuffer::new(96, 160, 0xFF00_0000);
        a.fill_skin_wallpaper(true, &skin, 0);
        let mut b = Framebuffer::new(96, 160, 0xFF00_0000);
        b.fill_skin_wallpaper(true, &skin, 1);
        let differing = a
            .pixels
            .iter()
            .zip(b.pixels.iter())
            .filter(|(x, y)| x != y)
            .count();
        assert!(differing > a.pixels.len() / 2, "preset diff {differing}");
        // Preset wraps modulo 4.
        let mut c = Framebuffer::new(96, 160, 0xFF00_0000);
        c.fill_skin_wallpaper(true, &skin, 4);
        assert_eq!(a.pixels, c.pixels);
    }

    #[test]
    fn icon_shape_draws_for_every_era() {
        for api in AndroidSkin::SUPPORTED {
            let skin = AndroidSkin::for_api(api);
            let mut fb = Framebuffer::new(80, 80, 0xFF10_1826);
            draw_icon_shape(&mut fb, 40.0, 40.0, 26.0, 0xFF63_66F1, &skin);
            assert_eq!(fb.get_pixel(40, 40), 0xFF63_66F1, "api {api} center");
            assert_eq!(fb.get_pixel(2, 2), 0xFF10_1826, "api {api} corner");
            let painted = fb.count_pixels_not(0xFF10_1826);
            assert!(painted > 1000, "api {api} painted {painted}");
        }
    }

    #[test]
    fn icon_shapes_are_visibly_different() {
        let render = |api: u32| {
            let mut fb = Framebuffer::new(80, 80, 0xFF10_1826);
            draw_icon_shape(
                &mut fb,
                40.0,
                40.0,
                26.0,
                0xFF63_66F1,
                &AndroidSkin::for_api(api),
            );
            fb.pixels
        };
        let circle = render(30);
        let squircle = render(31);
        let teardrop = render(34);
        let rounded = render(35);
        let diff = |a: &[u32], b: &[u32]| a.iter().zip(b.iter()).filter(|(x, y)| x != y).count();
        assert!(diff(&circle, &squircle) > 50, "circle vs squircle");
        assert!(diff(&circle, &rounded) > 50, "circle vs rounded square");
        assert!(diff(&squircle, &teardrop) > 50, "squircle vs teardrop");
        assert!(diff(&teardrop, &rounded) > 50, "teardrop vs rounded square");
    }
}
