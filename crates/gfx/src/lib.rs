//! NyawitDroid graphics (Fase 3a + 2x HiDPI SDF anti-aliasing upgrade).
//!
//! Two layers:
//! - [`Framebuffer`]: a CPU ARGB canvas supporting optional HiDPI backing
//!   scale (`scale = 2.0` renders 4x physical pixels), signed-distance-field
//!   (SDF) anti-aliased rounded rects/circles/borders/strokes, multi-stop
//!   aurora mesh gradients, vector icons, and fontdue glyph rasterization.
//! - [`GpuPresenter`]: uploads a framebuffer to a wgpu surface with linear
//!   filtering (Metal/Vulkan/DX12 per-OS via wgpu).

use std::sync::OnceLock;

pub mod chrome;
pub mod frames;
pub mod gles;
pub mod home;
pub mod present;
#[cfg(target_os = "windows")]
pub mod present_gdi;
pub mod skin;
pub use gles::{GlesContext, ShaderStage, Vertex2D};
pub use present::GpuPresenter;
#[cfg(target_os = "windows")]
pub use present_gdi::GdiPresenter;

const ARGB: fn(u8, u8, u8, u8) -> u32 =
    |a, r, g, b| ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32;

#[derive(Debug, Clone)]
pub struct Framebuffer {
    /// Physical backing width in pixels.
    pub width: u32,
    /// Physical backing height in pixels.
    pub height: u32,
    /// Logical-to-physical scale factor (1.0 standard, 2.0 HiDPI).
    pub scale: f32,
    /// Row-major 0xAARRGGBB pixels.
    pub pixels: Vec<u32>,
}

impl Framebuffer {
    pub fn new(width: u32, height: u32, bg: u32) -> Self {
        Self::new_hidpi(width, height, 1.0, bg)
    }

    pub fn new_hidpi(logical_w: u32, logical_h: u32, scale: f32, bg: u32) -> Self {
        let s = scale.max(1.0);
        let width = ((logical_w as f32) * s).round().max(1.0) as u32;
        let height = ((logical_h as f32) * s).round().max(1.0) as u32;
        Self {
            width,
            height,
            scale: s,
            pixels: vec![bg; width as usize * height as usize],
        }
    }

    pub fn logical_width(&self) -> f32 {
        self.width as f32 / self.scale
    }

    pub fn logical_height(&self) -> f32 {
        self.height as f32 / self.scale
    }

    pub fn clear(&mut self, color: u32) {
        self.pixels.fill(color);
    }

    #[inline]
    pub fn set_pixel(&mut self, x: i32, y: i32, color: u32) {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            self.pixels[y as usize * self.width as usize + x as usize] = color;
        }
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: u32) {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            let idx = y as usize * self.width as usize + x as usize;
            self.pixels[idx] = blend_over(color, self.pixels[idx]);
        }
    }

    #[inline]
    pub fn get_pixel(&self, x: i32, y: i32) -> u32 {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            self.pixels[y as usize * self.width as usize + x as usize]
        } else {
            0
        }
    }

    pub fn count_pixels_not(&self, color: u32) -> usize {
        self.pixels.iter().filter(|&&p| p != color).count()
    }

    fn clamp_rect_phys(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> (i32, i32, i32, i32) {
        let cx0 = (x0.floor() as i32).max(0);
        let cy0 = (y0.floor() as i32).max(0);
        let cx1 = (x1.ceil() as i32).min(self.width as i32);
        let cy1 = (y1.ceil() as i32).min(self.height as i32);
        (cx0, cy0, cx1, cy1)
    }

    pub fn fill_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: u32) {
        let s = self.scale;
        let (px0, py0, px1, py1) = self.clamp_rect_phys(x0 * s, y0 * s, x1 * s, y1 * s);
        let opaque = (color >> 24) == 0xff;
        for y in py0..py1 {
            let row = y as usize * self.width as usize;
            if opaque {
                self.pixels[row + px0 as usize..row + px1 as usize].fill(color);
            } else {
                for x in px0..px1 {
                    let idx = row + x as usize;
                    self.pixels[idx] = blend_over(color, self.pixels[idx]);
                }
            }
        }
    }

    /// SDF anti-aliased filled rounded rectangle (opaque fast path + alpha support).
    pub fn fill_round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        self.fill_round_rect_alpha(x, y, w, h, radius, color);
    }

    /// SDF anti-aliased filled rounded rectangle with smooth alpha coverage.
    pub fn fill_round_rect_alpha(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: u32,
    ) {
        let s = self.scale;
        let (px, py, pw, ph) = (x * s, y * s, w * s, h * s);
        let r = (radius * s).clamp(0.0, pw.min(ph) * 0.5);
        let base_a = ((color >> 24) & 0xff) as f32 / 255.0;
        let (x0, y0, x1, y1) =
            self.clamp_rect_phys(px - 1.0, py - 1.0, px + pw + 1.0, py + ph + 1.0);
        let cx_mid = px + pw * 0.5;
        let cy_mid = py + ph * 0.5;
        let hx = pw * 0.5 - r;
        let hy = ph * 0.5 - r;
        // Opaque fast path: rows have a contiguous span where coverage is
        // exactly 1 (distance <= -0.5). Fill that span with one slice fill
        // and only run the per-pixel SDF on the thin AA edges/corners.
        let opaque = ((color >> 24) & 0xff) == 0xff;
        let fill_val = (color & 0x00ff_ffff) | 0xff00_0000;

        for iy in y0..y1 {
            let dy = (iy as f32 + 0.5 - cy_mid).abs() - hy;
            let row = iy as usize * self.width as usize;
            // Slice bounds default to an empty span so both edge ranges
            // together cover the whole row when no slice is filled.
            let (mut lo, mut hi) = (x0, x0);
            if opaque {
                let qy_pos = dy.max(0.0);
                let rem = r - 0.5;
                if qy_pos <= rem {
                    let half = hx + (rem * rem - qy_pos * qy_pos).max(0.0).sqrt() - 0.001;
                    if half >= 0.0 {
                        lo = ((cx_mid - half - 0.5).ceil() as i32).clamp(x0, x1);
                        hi = ((cx_mid + half - 0.5).floor() as i32 + 1).clamp(x0, x1);
                        if lo < hi {
                            self.pixels[row + lo as usize..row + hi as usize].fill(fill_val);
                        }
                    }
                }
            }
            for edge in [x0..lo, hi..x1] {
                for ix in edge {
                    let dx = (ix as f32 + 0.5 - cx_mid).abs() - hx;
                    let dist = sdf_round_box(dx, dy, r);
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    let a = (cov * base_a * 255.0).round() as u8;
                    if a == 0 {
                        continue;
                    }
                    let idx = row + ix as usize;
                    self.pixels[idx] = if a == 255 {
                        fill_val
                    } else {
                        blend_over(with_alpha(color, a), self.pixels[idx])
                    };
                }
            }
        }
    }

    /// SDF anti-aliased rounded rectangle outline / hairline specular border.
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_round_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        thickness: f32,
        color: u32,
    ) {
        let s = self.scale;
        let (px, py, pw, ph) = (x * s, y * s, w * s, h * s);
        let r = (radius * s).clamp(0.0, pw.min(ph) * 0.5);
        let half_t = (thickness * s).max(0.5) * 0.5;
        let base_a = ((color >> 24) & 0xff) as f32 / 255.0;
        let pad = half_t + 1.5;
        let (x0, y0, x1, y1) =
            self.clamp_rect_phys(px - pad, py - pad, px + pw + pad, py + ph + pad);
        let cx_mid = px + pw * 0.5;
        let cy_mid = py + ph * 0.5;
        let hx = pw * 0.5 - r;
        let hy = ph * 0.5 - r;

        for iy in y0..y1 {
            let dy = (iy as f32 + 0.5 - cy_mid).abs() - hy;
            let row = iy as usize * self.width as usize;
            for ix in x0..x1 {
                let dx = (ix as f32 + 0.5 - cx_mid).abs() - hx;
                let dist = sdf_round_box(dx, dy, r).abs() - half_t;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let a = (cov * base_a * 255.0).round() as u8;
                if a == 0 {
                    continue;
                }
                let idx = row + ix as usize;
                self.pixels[idx] = blend_over(with_alpha(color, a), self.pixels[idx]);
            }
        }
    }

    /// SDF anti-aliased filled circle.
    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: u32) {
        let s = self.scale;
        let (pcx, pcy, pr) = (cx * s, cy * s, radius * s);
        let base_a = ((color >> 24) & 0xff) as f32 / 255.0;
        let (x0, y0, x1, y1) = self.clamp_rect_phys(
            pcx - pr - 1.5,
            pcy - pr - 1.5,
            pcx + pr + 1.5,
            pcy + pr + 1.5,
        );
        // Opaque fast path: one slice fill per row for the cov == 1 span,
        // per-pixel SDF only on the AA rim.
        let opaque = ((color >> 24) & 0xff) == 0xff;
        let rem = pr - 0.5;
        for iy in y0..y1 {
            let dy = iy as f32 + 0.5 - pcy;
            let row = iy as usize * self.width as usize;
            let (mut lo, mut hi) = (x0, x0);
            if opaque && dy.abs() <= rem {
                let half = (rem * rem - dy * dy).max(0.0).sqrt() - 0.001;
                lo = ((pcx - half - 0.5).ceil() as i32).clamp(x0, x1);
                hi = ((pcx + half - 0.5).floor() as i32 + 1).clamp(x0, x1);
                if lo < hi {
                    self.pixels[row + lo as usize..row + hi as usize].fill(color);
                }
            }
            for edge in [x0..lo, hi..x1] {
                for ix in edge {
                    let dx = ix as f32 + 0.5 - pcx;
                    let dist = (dx * dx + dy * dy).sqrt() - pr;
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    let a = (cov * base_a * 255.0).round() as u8;
                    if a > 0 {
                        let idx = row + ix as usize;
                        self.pixels[idx] = blend_over(with_alpha(color, a), self.pixels[idx]);
                    }
                }
            }
        }
    }

    /// SDF anti-aliased circle stroke (for crisp vector icons).
    pub fn stroke_circle(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: u32) {
        let s = self.scale;
        let (pcx, pcy, pr) = (cx * s, cy * s, radius * s);
        let half_t = (thickness * s).max(0.5) * 0.5;
        let base_a = ((color >> 24) & 0xff) as f32 / 255.0;
        let pad = pr + half_t + 1.5;
        let (x0, y0, x1, y1) = self.clamp_rect_phys(pcx - pad, pcy - pad, pcx + pad, pcy + pad);
        for iy in y0..y1 {
            let dy = iy as f32 + 0.5 - pcy;
            let row = iy as usize * self.width as usize;
            for ix in x0..x1 {
                let dx = ix as f32 + 0.5 - pcx;
                let dist = ((dx * dx + dy * dy).sqrt() - pr).abs() - half_t;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let a = (cov * base_a * 255.0).round() as u8;
                if a > 0 {
                    let idx = row + ix as usize;
                    self.pixels[idx] = blend_over(with_alpha(color, a), self.pixels[idx]);
                }
            }
        }
    }

    /// Anti-aliased line segment (rounded caps) for sharp vector icons.
    pub fn draw_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, color: u32) {
        let s = self.scale;
        let (ax, ay, bx, by) = (x0 * s, y0 * s, x1 * s, y1 * s);
        let half_t = (thickness * s).max(0.5) * 0.5;
        let base_a = ((color >> 24) & 0xff) as f32 / 255.0;
        let pad = half_t + 1.5;
        let (px0, py0, px1, py1) = self.clamp_rect_phys(
            ax.min(bx) - pad,
            ay.min(by) - pad,
            ax.max(bx) + pad,
            ay.max(by) + pad,
        );
        let bax = bx - ax;
        let bay = by - ay;
        let len2 = (bax * bax + bay * bay).max(1e-6);
        for iy in py0..py1 {
            let py = iy as f32 + 0.5;
            let row = iy as usize * self.width as usize;
            for ix in px0..px1 {
                let px = ix as f32 + 0.5;
                let t = (((px - ax) * bax + (py - ay) * bay) / len2).clamp(0.0, 1.0);
                let dx = px - (ax + bax * t);
                let dy = py - (ay + bay * t);
                let dist = (dx * dx + dy * dy).sqrt() - half_t;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let a = (cov * base_a * 255.0).round() as u8;
                if a > 0 {
                    let idx = row + ix as usize;
                    self.pixels[idx] = blend_over(with_alpha(color, a), self.pixels[idx]);
                }
            }
        }
    }

    /// Vertical linear gradient fill over the entire framebuffer.
    pub fn fill_gradient_v(&mut self, top: u32, bottom: u32) {
        let h = self.height.max(1) as f32;
        let ch = |c: u32, shift: u32| ((c >> shift) & 0xff) as f32;
        let (tr, tg, tb) = (ch(top, 16), ch(top, 8), ch(top, 0));
        let (br, bg, bb) = (ch(bottom, 16), ch(bottom, 8), ch(bottom, 0));
        for y in 0..self.height {
            let t = y as f32 / (h - 1.0).max(1.0);
            let r = (tr + (br - tr) * t).round() as u8;
            let g = (tg + (bg - tg) * t).round() as u8;
            let b = (tb + (bb - tb) * t).round() as u8;
            let color = ARGB(0xff, r, g, b);
            let row = y as usize * self.width as usize;
            self.pixels[row..row + self.width as usize].fill(color);
        }
    }

    /// Material 3 Expressive multi-stop Aurora mesh wallpaper with subtle dithering.
    /// Caches the smooth mesh gradient at logical 1x (half-res when HiDPI) to cut
    /// cache RAM by ~4x, then bilinearly upsamples into the backing framebuffer.
    pub fn fill_aurora_wallpaper(&mut self, dark: bool) {
        self.fill_aurora_wallpaper_preset(dark, 0);
    }

    /// Preset-aware Aurora wallpaper (0=Aurora Indigo, 1=Ocean, 2=Sunset, 3=Minimal Slate).
    pub fn fill_aurora_wallpaper_preset(&mut self, dark: bool, preset: u8) {
        use std::sync::Mutex;
        type WallCache = (u32, u32, bool, u8, Vec<u32>);
        static CACHE: OnceLock<Mutex<Option<WallCache>>> = OnceLock::new();
        let mutex = CACHE.get_or_init(|| Mutex::new(None));
        let preset = preset % 4;
        let cw = (self.width as f32 / self.scale).round().max(1.0) as u32;
        let ch = (self.height as f32 / self.scale).round().max(1.0) as u32;
        // Final-size cache: the bilinear upsample below is deterministic for
        // a given (final dims, logical dims, dark, preset), so cache its
        // result and turn later frames into a single memcpy.
        type FinalCache = (u32, u32, u32, u32, bool, u8, Vec<u32>);
        static FINAL_CACHE: OnceLock<Mutex<Option<FinalCache>>> = OnceLock::new();
        let final_mutex = FINAL_CACHE.get_or_init(|| Mutex::new(None));
        {
            if let Ok(fguard) = final_mutex.lock() {
                if let Some((fw, fh, fcw, fch, fd, fp, ref px)) = *fguard {
                    if fw == self.width
                        && fh == self.height
                        && fcw == cw
                        && fch == ch
                        && fd == dark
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
            Some((w, h, d, p, ref px)) if w == cw && h == ch && d == dark && p == preset && px.len() == (cw * ch) as usize
        );
        if !cache_valid {
            let need = (cw * ch) as usize;
            let mut buf = match guard.take() {
                Some((_, _, _, _, mut existing)) => {
                    existing.clear();
                    if existing.capacity() < need {
                        existing.reserve(need - existing.capacity());
                    }
                    existing
                }
                None => Vec::with_capacity(need),
            };
            let w = cw.max(1) as f32;
            let h = ch.max(1) as f32;
            type AuroraOrb = ([f32; 2], f32, [f32; 3]);
            // Base vertical gradient + 3 soft radial color blooms.
            let (base_t, base_b, orb1, orb2, orb3): (
                [f32; 3],
                [f32; 3],
                AuroraOrb,
                AuroraOrb,
                AuroraOrb,
            ) = match (dark, preset) {
                (true, 1) => (
                    [6.0, 18.0, 32.0],
                    [7.0, 36.0, 48.0],
                    ([0.20, 0.22], 0.76, [14.0, 165.0, 233.0]),
                    ([0.82, 0.44], 0.72, [20.0, 184.0, 166.0]),
                    ([0.45, 0.82], 0.68, [56.0, 189.0, 248.0]),
                ),
                (true, 2) => (
                    [26.0, 10.0, 24.0],
                    [42.0, 16.0, 22.0],
                    ([0.24, 0.18], 0.74, [249.0, 115.0, 22.0]),
                    ([0.82, 0.42], 0.68, [236.0, 72.0, 153.0]),
                    ([0.46, 0.82], 0.72, [168.0, 85.0, 247.0]),
                ),
                (true, 3) => (
                    [15.0, 18.0, 24.0],
                    [22.0, 27.0, 36.0],
                    ([0.25, 0.22], 0.70, [71.0, 85.0, 105.0]),
                    ([0.80, 0.45], 0.66, [51.0, 65.0, 85.0]),
                    ([0.48, 0.80], 0.70, [100.0, 116.0, 139.0]),
                ),
                (false, 1) => (
                    [224.0, 242.0, 254.0],
                    [207.0, 250.0, 254.0],
                    ([0.18, 0.16], 0.75, [56.0, 189.0, 248.0]),
                    ([0.85, 0.34], 0.72, [45.0, 212.0, 191.0]),
                    ([0.42, 0.82], 0.74, [96.0, 165.0, 250.0]),
                ),
                (false, 2) => (
                    [255.0, 237.0, 213.0],
                    [252.0, 231.0, 243.0],
                    ([0.20, 0.18], 0.75, [251.0, 146.0, 60.0]),
                    ([0.84, 0.36], 0.70, [244.0, 114.0, 182.0]),
                    ([0.44, 0.82], 0.74, [192.0, 132.0, 252.0]),
                ),
                (false, 3) => (
                    [241.0, 245.0, 249.0],
                    [226.0, 232.0, 240.0],
                    ([0.20, 0.18], 0.75, [148.0, 163.0, 184.0]),
                    ([0.85, 0.36], 0.70, [203.0, 213.0, 225.0]),
                    ([0.42, 0.82], 0.74, [148.0, 163.0, 184.0]),
                ),
                (true, _) => (
                    [10.0, 12.0, 26.0],
                    [11.0, 24.0, 36.0],
                    ([0.22, 0.20], 0.72, [99.0, 102.0, 241.0]), // electric indigo
                    ([0.84, 0.36], 0.68, [6.0, 182.0, 212.0]),  // vivid cyan
                    ([0.45, 0.80], 0.70, [168.0, 85.0, 247.0]), // expressive violet
                ),
                (false, _) => (
                    [235.0, 241.0, 255.0],
                    [226.0, 238.0, 248.0],
                    ([0.18, 0.16], 0.75, [129.0, 140.0, 248.0]), // soft periwinkle
                    ([0.85, 0.34], 0.70, [56.0, 189.0, 248.0]),  // sky cyan
                    ([0.42, 0.82], 0.74, [244.0, 114.0, 182.0]), // warm rose
                ),
            };
            let strength = if dark {
                if preset == 3 {
                    0.35
                } else {
                    0.50
                }
            } else if preset == 3 {
                0.22
            } else {
                0.34
            };
            for y in 0..ch {
                let ny = y as f32 / h;
                let br = base_t[0] + (base_b[0] - base_t[0]) * ny;
                let bg = base_t[1] + (base_b[1] - base_t[1]) * ny;
                let bb = base_t[2] + (base_b[2] - base_t[2]) * ny;
                for x in 0..cw {
                    let nx = x as f32 / w;
                    let mut r = br;
                    let mut g = bg;
                    let mut b = bb;
                    for ([ox, oy], rad, col) in [orb1, orb2, orb3] {
                        let dx = nx - ox;
                        let dy = (ny - oy) * 1.15;
                        let d = ((dx * dx + dy * dy).sqrt() / rad).min(1.0);
                        let fall = (1.0 - d * d).powi(2) * strength;
                        r += (col[0] - r) * fall;
                        g += (col[1] - g) * fall;
                        b += (col[2] - b) * fall;
                    }
                    // Tiny deterministic hash dither (±0.4 LSB) removes 8-bit banding.
                    let n = (((x.wrapping_mul(374761393)) ^ (y.wrapping_mul(668265263))) & 0xff)
                        as f32
                        / 255.0
                        - 0.5;
                    buf.push(ARGB(
                        0xff,
                        (r + n).clamp(0.0, 255.0) as u8,
                        (g + n).clamp(0.0, 255.0) as u8,
                        (b + n).clamp(0.0, 255.0) as u8,
                    ));
                }
            }
            *guard = Some((cw, ch, dark, preset, buf));
        }
        let Some((_, _, _, _, ref src)) = *guard else {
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
        let cw_f = cw as f32;
        let ch_f = ch as f32;
        for y in 0..self.height {
            let fy = ((y as f32 + 0.5) * ch_f / dh - 0.5).clamp(0.0, max_sy as f32);
            let sy0 = fy.floor() as usize;
            let sy1 = (sy0 + 1).min(max_sy);
            let v = fy - sy0 as f32;
            let r0 = sy0 * cw as usize;
            let r1 = sy1 * cw as usize;
            let dst_row = y as usize * self.width as usize;
            for x in 0..self.width {
                let fx = ((x as f32 + 0.5) * cw_f / dw - 0.5).clamp(0.0, max_sx as f32);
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
                preset,
                self.pixels.clone(),
            ));
        }
    }

    /// Blit `src` framebuffer into `self` at logical `(dx, dy)` clipped to
    /// SDF anti-aliased rounded corners (works seamlessly when both share scale).
    pub fn blit_rounded(&mut self, src: &Framebuffer, dx: f32, dy: f32, radius: f32) {
        let s = self.scale;
        let pdx = (dx * s).round() as i32;
        let pdy = (dy * s).round() as i32;
        let r = (radius * s).max(0.0);
        let w = src.width as f32;
        let h = src.height as f32;
        let hx = w * 0.5 - r;
        let hy = h * 0.5 - r;
        let cx_mid = w * 0.5;
        let cy_mid = h * 0.5;

        for sy in 0..src.height {
            let py = pdy + sy as i32;
            if py < 0 || py >= self.height as i32 {
                continue;
            }
            let dy_f = (sy as f32 + 0.5 - cy_mid).abs() - hy;
            let dst_row = py as usize * self.width as usize;
            let src_row = sy as usize * src.width as usize;
            for sx in 0..src.width {
                let px = pdx + sx as i32;
                if px < 0 || px >= self.width as i32 {
                    continue;
                }
                let sp = src.pixels[src_row + sx as usize];
                if r <= 0.0 {
                    self.pixels[dst_row + px as usize] = sp;
                    continue;
                }
                let dx_f = (sx as f32 + 0.5 - cx_mid).abs() - hx;
                let dist = sdf_round_box(dx_f, dy_f, r);
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let idx = dst_row + px as usize;
                self.pixels[idx] = if cov >= 0.999 {
                    sp
                } else {
                    blend_over(
                        with_alpha(sp, (cov * 255.0).round() as u8),
                        self.pixels[idx],
                    )
                };
            }
        }
    }

    /// Bilinear scaled blit of `src` into logical rect `(dx, dy, dw, dh)` with
    /// SDF anti-aliased rounded corners — keeps zoomed/resized simulator screens sharp!
    #[allow(clippy::too_many_arguments)]
    pub fn blit_rounded_scaled(
        &mut self,
        src: &Framebuffer,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
        radius: f32,
    ) {
        if src.width == 0 || src.height == 0 || dw <= 0.0 || dh <= 0.0 {
            return;
        }
        let s = self.scale;
        let (pdx, pdy, pdw, pdh) = (dx * s, dy * s, dw * s, dh * s);
        let r = (radius * s).max(0.0);
        let hx = pdw * 0.5 - r;
        let hy = pdh * 0.5 - r;
        let cx_mid = pdx + pdw * 0.5;
        let cy_mid = pdy + pdh * 0.5;
        let (x0, y0, x1, y1) = self.clamp_rect_phys(pdx, pdy, pdx + pdw, pdy + pdh);
        let sw_m1 = (src.width - 1) as f32;
        let sh_m1 = (src.height - 1) as f32;
        let inv_pdw = sw_m1 / pdw;
        let inv_pdh = sh_m1 / pdh;

        for py in y0..y1 {
            let fy = py as f32 + 0.5;
            let v = ((fy - pdy) * inv_pdh).clamp(0.0, sh_m1);
            let sy0 = v.floor() as u32;
            let sy1 = (sy0 + 1).min(src.height - 1);
            let fv = v - sy0 as f32;
            let dy_f = (fy - cy_mid).abs() - hy;
            let dst_row = py as usize * self.width as usize;
            let r0 = sy0 as usize * src.width as usize;
            let r1 = sy1 as usize * src.width as usize;

            for px in x0..x1 {
                let fx = px as f32 + 0.5;
                let cov = if r > 0.0 {
                    let dx_f = (fx - cx_mid).abs() - hx;
                    (0.5 - sdf_round_box(dx_f, dy_f, r)).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                if cov <= 0.0 {
                    continue;
                }
                let u = ((fx - pdx) * inv_pdw).clamp(0.0, sw_m1);
                let sx0 = u.floor() as u32;
                let sx1 = (sx0 + 1).min(src.width - 1);
                let fu = u - sx0 as f32;

                let p00 = src.pixels[r0 + sx0 as usize];
                let p10 = src.pixels[r0 + sx1 as usize];
                let p01 = src.pixels[r1 + sx0 as usize];
                let p11 = src.pixels[r1 + sx1 as usize];
                let sp = bilerp_argb(p00, p10, p01, p11, fu, fv);

                let idx = dst_row + px as usize;
                self.pixels[idx] = if cov >= 0.999 {
                    sp
                } else {
                    blend_over(
                        with_alpha(sp, (cov * 255.0).round() as u8),
                        self.pixels[idx],
                    )
                };
            }
        }
    }

    /// Bilinear scaled blit of ARGB source pixels (sharp icons).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_bitmap_scaled(
        &mut self,
        src: &[u32],
        sw: u32,
        sh: u32,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
    ) {
        if sw == 0 || sh == 0 || dw <= 0.0 || dh <= 0.0 {
            return;
        }
        let s = self.scale;
        let (pdx, pdy, pdw, pdh) = (dx * s, dy * s, dw * s, dh * s);
        let (x0, y0, x1, y1) = self.clamp_rect_phys(pdx, pdy, pdx + pdw, pdy + pdh);
        for py in y0..y1 {
            let v = ((py as f32 + 0.5 - pdy) / pdh * sh as f32).clamp(0.0, sh as f32 - 1.0);
            let sy = v as u32;
            for px in x0..x1 {
                let u = ((px as f32 + 0.5 - pdx) / pdw * sw as f32).clamp(0.0, sw as f32 - 1.0);
                let sx = u as u32;
                let p = src[sy as usize * sw as usize + sx as usize];
                self.blend_pixel(px, py, p);
            }
        }
    }

    /// Approximate logical text advance width.
    pub fn measure_text(&self, text: &str, size_px: f32) -> f32 {
        let Some(font) = system_font() else {
            return text.chars().count() as f32 * size_px * 0.6;
        };
        let phys = size_px * self.scale;
        text.chars()
            .map(|c| font.metrics(c, phys).advance_width / self.scale)
            .sum()
    }

    /// Crisp HiDPI text rendering with fontdue (automatically rasterized at
    /// `size_px * self.scale` for razor-sharp glyphs!).
    pub fn draw_text(&mut self, text: &str, x: f32, y_baseline: f32, size_px: f32, color: u32) {
        let s = self.scale;
        let Some(font) = system_font() else {
            let mut pen = x;
            for _ in text.chars() {
                self.fill_rect(
                    pen,
                    y_baseline - size_px * 0.75,
                    pen + size_px * 0.5,
                    y_baseline,
                    color,
                );
                pen += size_px * 0.6;
            }
            return;
        };
        let phys_size = size_px * s;
        let mut pen_x = x * s;
        let base_y = y_baseline * s;
        for ch in text.chars() {
            let glyph = rasterize_cached(font, ch, phys_size);
            let origin_x = (pen_x + glyph.xmin as f32).round() as i32;
            let origin_y = (base_y - glyph.ymin as f32 - glyph.height as f32).round() as i32;
            for row in 0..glyph.height {
                let py = origin_y + row as i32;
                if py < 0 || py >= self.height as i32 {
                    continue;
                }
                let fb_row = py as usize * self.width as usize;
                let bm_row = row * glyph.width;
                for col in 0..glyph.width {
                    let alpha = glyph.bitmap[bm_row + col];
                    if alpha == 0 {
                        continue;
                    }
                    let px = origin_x + col as i32;
                    if px < 0 || px >= self.width as i32 {
                        continue;
                    }
                    let idx = fb_row + px as usize;
                    let src = with_alpha(color, alpha);
                    self.pixels[idx] = blend_over(src, self.pixels[idx]);
                }
            }
            pen_x += glyph.advance_width;
        }
    }

    /// Multiply RGB brightness across the framebuffer (`factor` in `0.2..=1.0`).
    pub fn apply_brightness(&mut self, factor: f32) {
        let f = factor.clamp(0.15, 1.0);
        if f >= 0.99 {
            return;
        }
        let scale = (f * 256.0).round() as u32;
        for p in &mut self.pixels {
            let a = *p & 0xFF00_0000;
            let r = (((*p >> 16) & 0xff) * scale) >> 8;
            let g = (((*p >> 8) & 0xff) * scale) >> 8;
            let b = ((*p & 0xff) * scale) >> 8;
            *p = a | (r << 16) | (g << 8) | b;
        }
    }

    /// Blit an offscreen layer framebuffer transformed into logical rect `(dx, dy, dw, dh)`
    /// with anti-aliased SDF rounded corners, layer opacity (`alpha: 0..=1`), and optional
    /// black scrim dimming (`dim: 0..=1`). Core primitive for Android icon-to-window morphs,
    /// predictive back previews, activity push/pop, and rotation crossfades.
    #[allow(clippy::too_many_arguments)]
    pub fn blit_layer_transformed(
        &mut self,
        src: &Framebuffer,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
        corner_radius: f32,
        alpha: f32,
        dim: f32,
    ) {
        if src.width == 0 || src.height == 0 || dw <= 0.0 || dh <= 0.0 || alpha <= 0.002 {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        let dim_keep = 1.0 - dim.clamp(0.0, 1.0);
        let s = self.scale;
        let (px, py, pw, ph) = (dx * s, dy * s, dw * s, dh * s);
        let r = (corner_radius * s).clamp(0.0, pw.min(ph) * 0.5);
        let (x0, y0, x1, y1) = self.clamp_rect_phys(px, py, px + pw, py + ph);
        let cx_mid = px + pw * 0.5;
        let cy_mid = py + ph * 0.5;
        let hx = pw * 0.5 - r;
        let hy = ph * 0.5 - r;
        let sw_max = src.width.saturating_sub(1) as f32;
        let sh_max = src.height.saturating_sub(1) as f32;
        let dim_fp = (dim_keep * 256.0).round() as u32;

        for iy in y0..y1 {
            let fy = iy as f32 + 0.5;
            let dy_sdf = (fy - cy_mid).abs() - hy;
            let v = ((fy - py) / ph).clamp(0.0, 1.0);
            let sy = (v * sh_max).round() as usize;
            let src_row = sy * src.width as usize;
            let dst_row = iy as usize * self.width as usize;
            for ix in x0..x1 {
                let fx = ix as f32 + 0.5;
                let dx_sdf = (fx - cx_mid).abs() - hx;
                let cov = if r <= 0.01 {
                    1.0
                } else {
                    (0.5 - sdf_round_box(dx_sdf, dy_sdf, r)).clamp(0.0, 1.0)
                };
                if cov <= 0.0 {
                    continue;
                }
                let u = ((fx - px) / pw).clamp(0.0, 1.0);
                let sx = (u * sw_max).round() as usize;
                let mut col = src.pixels[src_row + sx] | 0xFF00_0000;
                if dim_fp < 256 {
                    let cr = (((col >> 16) & 0xff) * dim_fp) >> 8;
                    let cg = (((col >> 8) & 0xff) * dim_fp) >> 8;
                    let cb = ((col & 0xff) * dim_fp) >> 8;
                    col = 0xFF00_0000 | (cr << 16) | (cg << 8) | cb;
                }
                let eff_a = cov * alpha;
                let idx = dst_row + ix as usize;
                if eff_a >= 0.995 {
                    self.pixels[idx] = col;
                } else {
                    self.pixels[idx] =
                        blend_over(with_alpha(col, (eff_a * 255.0).round() as u8), self.pixels[idx]);
                }
            }
        }
    }

    /// Blend a translucent black scrim across the entire framebuffer.
    pub fn fill_scrim(&mut self, alpha: f32) {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if a == 0 {
            return;
        }
        let w = self.width as f32 / self.scale;
        let h = self.height as f32 / self.scale;
        self.fill_rect(0.0, 0.0, w, h, (a as u32) << 24);
    }

    /// Draw a Material 3 ink ripple circle centered at `(cx, cy)` (logical px).
    pub fn draw_ripple(&mut self, cx: f32, cy: f32, radius: f32, alpha: f32, color: u32) {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if a == 0 || radius <= 0.5 {
            return;
        }
        self.fill_circle(cx, cy, radius, with_alpha(color, a));
    }

    /// Downscale this framebuffer into a tiny ARGB thumbnail `(w, h, pixels)` for Recents cards.
    pub fn capture_thumbnail(&self, tw: u32, th: u32) -> (u32, u32, Vec<u32>) {
        let tw = tw.max(1);
        let th = th.max(1);
        let mut out = Vec::with_capacity((tw * th) as usize);
        for y in 0..th {
            let sy = ((y as usize) * (self.height as usize) / (th as usize))
                .min(self.height.saturating_sub(1) as usize);
            let row = sy * self.width as usize;
            for x in 0..tw {
                let sx = ((x as usize) * (self.width as usize) / (tw as usize))
                    .min(self.width.saturating_sub(1) as usize);
                out.push(self.pixels[row + sx]);
            }
        }
        (tw, th, out)
    }

    /// Blit a raw ARGB image with aspect-preserving center-crop (`cover` fit),
    /// optional horizontal mirror (selfie camera), zoom factor, and SDF rounded corners.
    #[allow(clippy::too_many_arguments)]
    pub fn blit_cover_rounded(
        &mut self,
        src: &[u32],
        src_w: u32,
        src_h: u32,
        dx: f32,
        dy: f32,
        dw: f32,
        dh: f32,
        radius: f32,
        mirror_x: bool,
        zoom: f32,
    ) {
        if src_w == 0
            || src_h == 0
            || dw <= 0.0
            || dh <= 0.0
            || src.len() < (src_w * src_h) as usize
        {
            return;
        }
        let s = self.scale;
        let (px, py, pw, ph) = (dx * s, dy * s, dw * s, dh * s);
        let r = (radius * s).clamp(0.0, pw.min(ph) * 0.5);
        let (x0, y0, x1, y1) = self.clamp_rect_phys(px, py, px + pw, py + ph);
        let cx_mid = px + pw * 0.5;
        let cy_mid = py + ph * 0.5;
        let hx = pw * 0.5 - r;
        let hy = ph * 0.5 - r;

        let src_aspect = src_w as f32 / src_h as f32;
        let dst_aspect = dw / dh;
        let z = zoom.max(0.5);
        let (mut crop_w, mut crop_h) = if src_aspect > dst_aspect {
            (src_h as f32 * dst_aspect, src_h as f32)
        } else {
            (src_w as f32, src_w as f32 / dst_aspect)
        };
        crop_w = (crop_w / z).clamp(1.0, src_w as f32);
        crop_h = (crop_h / z).clamp(1.0, src_h as f32);
        let sx0 = (src_w as f32 - crop_w) * 0.5;
        let sy0 = (src_h as f32 - crop_h) * 0.5;

        for iy in y0..y1 {
            let fy = iy as f32 + 0.5;
            let dy_sdf = (fy - cy_mid).abs() - hy;
            let v = ((fy - py) / ph).clamp(0.0, 1.0);
            let sy = (sy0 + v * crop_h).min(src_h as f32 - 1.0) as usize;
            let src_row = sy * src_w as usize;
            let dst_row = iy as usize * self.width as usize;
            for ix in x0..x1 {
                let fx = ix as f32 + 0.5;
                let dx_sdf = (fx - cx_mid).abs() - hx;
                let dist = sdf_round_box(dx_sdf, dy_sdf, r);
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let mut u = ((fx - px) / pw).clamp(0.0, 1.0);
                if mirror_x {
                    u = 1.0 - u;
                }
                let sx = (sx0 + u * crop_w).min(src_w as f32 - 1.0) as usize;
                let col = src[src_row + sx] | 0xFF00_0000;
                let idx = dst_row + ix as usize;
                if cov >= 0.995 {
                    self.pixels[idx] = col;
                } else {
                    self.pixels[idx] =
                        blend_over(with_alpha(col, (cov * 255.0) as u8), self.pixels[idx]);
                }
            }
        }
    }

    /// Encode as PNG (RGBA) and return bytes.
    pub fn encode_png(&self) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut out: Vec<u8> = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        let mut data: Vec<u8> = Vec::with_capacity(self.pixels.len() * 4);
        for &p in &self.pixels {
            data.extend_from_slice(&[
                ((p >> 16) & 0xff) as u8,
                ((p >> 8) & 0xff) as u8,
                (p & 0xff) as u8,
                ((p >> 24) & 0xff) as u8,
            ]);
        }
        writer.write_image_data(&data)?;
        writer.finish()?;
        Ok(out)
    }

    /// Encode as PNG (RGBA) and write to `path`.
    pub fn write_png(&self, path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
        let bytes = self.encode_png()?;
        std::fs::write(path, bytes)?;
        Ok(())
    }
}

#[inline]
fn sdf_round_box(dx: f32, dy: f32, r: f32) -> f32 {
    // Only the corner squares (dx > 0 and dy > 0) need the sqrt; everywhere
    // else the distance reduces to a single-axis term (exact same result).
    if dx > 0.0 && dy > 0.0 {
        (dx * dx + dy * dy).sqrt() - r
    } else {
        dx.max(dy) - r
    }
}

#[inline]
fn bilerp_argb(p00: u32, p10: u32, p01: u32, p11: u32, u: f32, v: f32) -> u32 {
    let ch = |shift: u32| -> u8 {
        let c00 = ((p00 >> shift) & 0xff) as f32;
        let c10 = ((p10 >> shift) & 0xff) as f32;
        let c01 = ((p01 >> shift) & 0xff) as f32;
        let c11 = ((p11 >> shift) & 0xff) as f32;
        let top = c00 + (c10 - c00) * u;
        let bot = c01 + (c11 - c01) * u;
        (top + (bot - top) * v).round().clamp(0.0, 255.0) as u8
    };
    ARGB(0xff, ch(16), ch(8), ch(0))
}

#[inline]
fn with_alpha(color: u32, alpha: u8) -> u32 {
    (color & 0x00ff_ffff) | ((alpha as u32) << 24)
}

#[inline]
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
    ARGB(
        0xff,
        chan((src >> 16) & 0xff, (dst >> 16) & 0xff) as u8,
        chan((src >> 8) & 0xff, (dst >> 8) & 0xff) as u8,
        chan(src & 0xff, dst & 0xff) as u8,
    )
}

/// A rasterized glyph kept for reuse: `draw_text` runs every frame, and
/// re-rasterizing (plus reallocating) every glyph every frame was a major
/// cost on the launcher home screen.
struct CachedGlyph {
    xmin: i32,
    ymin: i32,
    width: usize,
    height: usize,
    advance_width: f32,
    bitmap: Vec<u8>,
}

fn rasterize_cached(
    font: &fontdue::Font,
    ch: char,
    phys_size: f32,
) -> std::sync::Arc<CachedGlyph> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    static CACHE: OnceLock<Mutex<HashMap<(char, u32), Arc<CachedGlyph>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (ch, phys_size.to_bits());
    if let Ok(mut guard) = cache.lock() {
        if let Some(hit) = guard.get(&key) {
            return Arc::clone(hit);
        }
        let (metrics, bitmap) = font.rasterize(ch, phys_size);
        let glyph = Arc::new(CachedGlyph {
            xmin: metrics.xmin,
            ymin: metrics.ymin,
            width: metrics.width,
            height: metrics.height,
            advance_width: metrics.advance_width,
            bitmap,
        });
        if guard.len() > 8192 {
            guard.clear();
        }
        guard.insert(key, Arc::clone(&glyph));
        return glyph;
    }
    let (metrics, bitmap) = font.rasterize(ch, phys_size);
    Arc::new(CachedGlyph {
        xmin: metrics.xmin,
        ymin: metrics.ymin,
        width: metrics.width,
        height: metrics.height,
        advance_width: metrics.advance_width,
        bitmap,
    })
}

fn system_font() -> Option<&'static fontdue::Font> {
    static FONT: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    FONT.get_or_init(|| {
        // Fast direct-load path avoids scanning hundreds of system fonts (saves ~40 MB RAM).
        let direct_candidates: &[&str] = &[
            #[cfg(target_os = "windows")]
            r"C:\Windows\Fonts\segoeui.ttf",
            #[cfg(target_os = "windows")]
            r"C:\Windows\Fonts\arial.ttf",
            #[cfg(target_os = "macos")]
            "/System/Library/Fonts/SFNS.ttf",
            #[cfg(target_os = "macos")]
            "/System/Library/Fonts/Helvetica.ttc",
            #[cfg(target_os = "linux")]
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            #[cfg(target_os = "linux")]
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ];
        for path in direct_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                if let Ok(font) = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
                {
                    return Some(font);
                }
            }
        }
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let query = fontdb::Query {
            families: &[
                fontdb::Family::Name("Segoe UI"),
                fontdb::Family::Name("SF Pro Text"),
                fontdb::Family::Name("Inter"),
                fontdb::Family::SansSerif,
            ],
            ..Default::default()
        };
        let id = db.query(&query)?;
        let (src, index) = db.face_source(id)?;
        let bytes: Vec<u8> = match src {
            fontdb::Source::Binary(b) => (*b).as_ref().to_vec(),
            fontdb::Source::File(p) => std::fs::read(p).ok()?,
            fontdb::Source::SharedFile(_, b) => (*b).as_ref().to_vec(),
        };
        fontdue::Font::from_bytes(
            bytes,
            fontdue::FontSettings {
                collection_index: index,
                ..Default::default()
            },
        )
        .ok()
    })
    .as_ref()
}

/// Linearly interpolate between two `0xAARRGGBB` colors (`t` clamped to `0.0..=1.0`).
pub fn lerp_argb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |shift: u32| -> u32 {
        let ca = ((a >> shift) & 0xff) as f32;
        let cb = ((b >> shift) & 0xff) as f32;
        (ca + (cb - ca) * t).round().clamp(0.0, 255.0) as u32
    };
    (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Decode a PNG byte slice into `(width, height, ARGB pixels)`.
pub fn decode_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u32>)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..info.buffer_size()];
    let pixels: Vec<u32> = match info.color_type {
        png::ColorType::Rgba => data
            .chunks_exact(4)
            .map(|c| ARGB(c[3], c[0], c[1], c[2]))
            .collect(),
        png::ColorType::Rgb => data
            .chunks_exact(3)
            .map(|c| ARGB(0xff, c[0], c[1], c[2]))
            .collect(),
        png::ColorType::GrayscaleAlpha => data
            .chunks_exact(2)
            .map(|c| ARGB(c[1], c[0], c[0], c[0]))
            .collect(),
        png::ColorType::Grayscale => data.iter().map(|&g| ARGB(0xff, g, g, g)).collect(),
        _ => return None,
    };
    Some((info.width, info.height, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_and_round_rect() {
        let mut fb = Framebuffer::new(40, 40, 0xFF00_0000);
        fb.fill_round_rect(4.0, 4.0, 32.0, 32.0, 8.0, 0xFFFF_0000);
        assert_eq!(fb.get_pixel(20, 20), 0xFFFF_0000);
        assert_eq!(fb.get_pixel(4, 4), 0xFF00_0000);
        assert_eq!(fb.get_pixel(35, 35), 0xFF00_0000);
    }

    #[test]
    fn text_draws_pixels() {
        let mut fb = Framebuffer::new(120, 40, 0xFFFF_FFFF);
        fb.draw_text("Hi", 4.0, 28.0, 16.0, 0xFF00_0000);
        assert!(fb.count_pixels_not(0xFFFF_FFFF) > 0);
    }

    #[test]
    fn png_roundtrip_and_decode() {
        let mut fb = Framebuffer::new_hidpi(8, 8, 2.0, 0xFF11_2233);
        assert_eq!((fb.width, fb.height), (16, 16));
        fb.fill_rect(0.0, 0.0, 4.0, 4.0, 0xFFAA_BBCC);
        let bytes = fb.encode_png().expect("encode");
        let (w, h, px) = decode_png(&bytes).expect("decode");
        assert_eq!((w, h), (16, 16));
        assert_eq!(px[0], 0xFFAA_BBCC);
        assert_eq!(px[16 * 16 - 1], 0xFF11_2233);
    }

    #[test]
    fn lerp_argb_endpoints_and_midpoint() {
        assert_eq!(lerp_argb(0xFF00_0000, 0xFFFF_FFFF, 0.0), 0xFF00_0000);
        assert_eq!(lerp_argb(0xFF00_0000, 0xFFFF_FFFF, 1.0), 0xFFFF_FFFF);
        let mid = lerp_argb(0xFF00_0000, 0xFFFF_FFFF, 0.5);
        assert_eq!((mid >> 16) & 0xff, 128);
        assert_eq!((mid >> 8) & 0xff, 128);
        assert_eq!(mid & 0xff, 128);
    }

    #[test]
    fn blit_layer_transformed_rounds_corners_and_dims() {
        let src = Framebuffer::new(40, 40, 0xFFFF_FFFF);
        let mut dst = Framebuffer::new(80, 80, 0xFF00_0000);
        dst.blit_layer_transformed(&src, 10.0, 10.0, 60.0, 60.0, 14.0, 1.0, 0.5);
        // Outside rounded corner remains untouched black.
        assert_eq!(dst.get_pixel(10, 10), 0xFF00_0000);
        // Center is white dimmed by 50% (~127).
        let center = dst.get_pixel(40, 40);
        let r = (center >> 16) & 0xff;
        assert!((120..=136).contains(&r), "expected dimmed ~128, got {r}");
    }
}
