//! Desktop chrome helpers for the simulator window (stage 1 + 2 of the
//! simulator polish plan): desk/toolbar theme, zoom presets, rotation
//! animation, drag-and-drop overlay, punch-hole camera, and soft shadows.
//!
//! Everything here is pure logic plus drawing helpers on top of
//! [`gfx::Framebuffer`]; window/event wiring stays in `main.rs`:
//!
//! ```ignore
//! mod desktop;
//! use desktop::{DesktopTheme, DropOverlay, RotationAnimation, ZoomPreset};
//! ```
//!
//! All coordinates are logical pixels (the framebuffer applies its own
//! HiDPI scale) and all colors are `0xAARRGGBB`, matching `gfx`.

use std::time::{Duration, Instant};

use gfx::Framebuffer;

/// Build an `0xAARRGGBB` color from channels.
pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

/// Return `color` with its alpha channel replaced.
pub const fn with_alpha(color: u32, alpha: u8) -> u32 {
    (color & 0x00ff_ffff) | ((alpha as u32) << 24)
}

/// Axis-aligned rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesktopRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl DesktopRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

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

// ---------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------

/// Color palette for one desktop theme. All values are `0xAARRGGBB`;
/// `panel`, `panel_border`, `button_border`, `shadow`, and `scrim` carry
/// meaningful alpha and are meant to be composited over the desk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopColors {
    /// Desk background (top of the vertical gradient).
    pub desk: u32,
    /// Desk background (bottom of the vertical gradient).
    pub desk_bottom: u32,
    /// Toolbar strip background.
    pub toolbar: u32,
    /// Hairline under the toolbar.
    pub toolbar_border: u32,
    /// Floating panel background (menus, drop overlay).
    pub panel: u32,
    /// Floating panel outline.
    pub panel_border: u32,
    /// Primary text on desk/toolbar/panel.
    pub text_primary: u32,
    /// Secondary/dimmed text.
    pub text_secondary: u32,
    /// Accent for active buttons, drop target, highlights.
    pub accent: u32,
    /// Text drawn on top of `accent`.
    pub accent_text: u32,
    /// Inactive toolbar button background.
    pub button: u32,
    /// Active toolbar button background.
    pub button_active: u32,
    /// Toolbar button outline.
    pub button_border: u32,
    /// Outer device bezel ring.
    pub bezel_outer: u32,
    /// Inner device bezel (between outer ring and screen).
    pub bezel_inner: u32,
    /// Soft shadow color under the device/panels.
    pub shadow: u32,
    /// Dimming layer behind modal overlays.
    pub scrim: u32,
}

/// Light or dark desk surrounding the simulated device. This is the host
/// window chrome only; it is independent of the guest's dark mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesktopTheme {
    #[default]
    Dark,
    Light,
}

impl DesktopTheme {
    /// The opposite theme.
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// Flip this theme in place (toolbar button / shortcut handler).
    pub fn toggle(&mut self) {
        *self = self.toggled();
    }

    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    /// Short label for menus/toasts: `"Dark"` or `"Light"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }

    /// Full palette for this theme. Dark values match the existing
    /// simulator chrome so adopting the theme is not a visual jump.
    pub fn colors(self) -> DesktopColors {
        match self {
            Self::Dark => DesktopColors {
                desk: 0xFF13_151B,
                desk_bottom: 0xFF0D_0F14,
                toolbar: 0xFF1C_1F27,
                toolbar_border: 0xFF2E_3443,
                panel: 0xF51A_1E28,
                panel_border: 0x33FF_FFFF,
                text_primary: 0xFFF1_F5F9,
                text_secondary: 0xFF94_A3B8,
                accent: 0xFF63_66F1,
                accent_text: 0xFFFF_FFFF,
                button: 0xFF2B_313F,
                button_active: 0xFF63_66F1,
                button_border: 0x22FF_FFFF,
                bezel_outer: 0xFF3E_4554,
                bezel_inner: 0xFF0A_0C10,
                shadow: 0x5500_0000,
                scrim: 0x6600_0000,
            },
            Self::Light => DesktopColors {
                desk: 0xFFE8_EBF2,
                desk_bottom: 0xFFD8_DEEA,
                toolbar: 0xFFF7_F8FB,
                toolbar_border: 0xFFD3_D9E4,
                panel: 0xF5FF_FFFF,
                panel_border: 0x220F_172A,
                text_primary: 0xFF17_202E,
                text_secondary: 0xFF5B_6B80,
                accent: 0xFF4F_46E5,
                accent_text: 0xFFFF_FFFF,
                button: 0xFFE2_E7F0,
                button_active: 0xFF4F_46E5,
                button_border: 0x1A0F_172A,
                bezel_outer: 0xFF2B_313F,
                bezel_inner: 0xFF0A_0C10,
                shadow: 0x330F_172A,
                scrim: 0x590F_172A,
            },
        }
    }
}

/// Fill the whole framebuffer with the theme's desk gradient. Call first,
/// before toolbar/device/panels.
pub fn paint_desktop(fb: &mut Framebuffer, theme: DesktopTheme) {
    let c = theme.colors();
    fb.fill_gradient_v(c.desk, c.desk_bottom);
}

/// Paint the toolbar strip background plus its bottom hairline.
/// `width`/`height` are the strip size in logical pixels (origin top-left).
pub fn draw_toolbar_background(fb: &mut Framebuffer, theme: DesktopTheme, width: f32, height: f32) {
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let c = theme.colors();
    fb.fill_rect(0.0, 0.0, width, height, c.toolbar);
    fb.fill_rect(0.0, height - 1.0, width, height, c.toolbar_border);
}

// ---------------------------------------------------------------------------
// Zoom presets
// ---------------------------------------------------------------------------

/// Discrete device zoom levels offered by the simulator window.
/// `Fit` scales the device to the available window area instead of a
/// fixed factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ZoomPreset {
    Fifty,
    SeventyFive,
    Hundred,
    #[default]
    Fit,
}

impl ZoomPreset {
    /// All presets in cycle order (smallest to largest, then Fit).
    pub const ALL: [ZoomPreset; 4] = [
        ZoomPreset::Fifty,
        ZoomPreset::SeventyFive,
        ZoomPreset::Hundred,
        ZoomPreset::Fit,
    ];

    /// Fixed scale factor, or `None` for [`ZoomPreset::Fit`] (which depends
    /// on the window and device size; see [`ZoomPreset::effective_factor`]).
    pub fn factor(self) -> Option<f32> {
        match self {
            Self::Fifty => Some(0.50),
            Self::SeventyFive => Some(0.75),
            Self::Hundred => Some(1.00),
            Self::Fit => None,
        }
    }

    /// Short label for the toolbar/menu/toast: `"50%"`, `"75%"`, `"100%"`,
    /// or `"Fit"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Fifty => "50%",
            Self::SeventyFive => "75%",
            Self::Hundred => "100%",
            Self::Fit => "Fit",
        }
    }

    /// Next preset in cycle order, wrapping from `Fit` back to 50%.
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&p| p == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    /// Previous preset in cycle order, wrapping from 50% back to `Fit`.
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&p| p == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    /// Concrete scale factor for a device of `dev_w`x`dev_h` logical pixels
    /// inside an available area of `avail_w`x`avail_h` (window minus
    /// toolbar/bezel padding). Fixed presets ignore the area.
    pub fn effective_factor(self, avail_w: f32, avail_h: f32, dev_w: f32, dev_h: f32) -> f32 {
        self.factor()
            .unwrap_or_else(|| fit_factor(avail_w, avail_h, dev_w, dev_h))
    }

    /// On-window device size `(w, h)` in logical pixels for this preset.
    pub fn scaled_size(self, avail_w: f32, avail_h: f32, dev_w: f32, dev_h: f32) -> (f32, f32) {
        let f = self.effective_factor(avail_w, avail_h, dev_w, dev_h);
        (dev_w * f, dev_h * f)
    }
}

/// Scale factor that fits a `dev_w`x`dev_h` device inside an
/// `avail_w`x`avail_h` area, preserving aspect ratio. Degenerate or
/// non-finite inputs yield `1.0` so callers never divide by zero.
pub fn fit_factor(avail_w: f32, avail_h: f32, dev_w: f32, dev_h: f32) -> f32 {
    if !(avail_w.is_finite() && avail_h.is_finite() && dev_w.is_finite() && dev_h.is_finite())
        || avail_w <= 0.0
        || avail_h <= 0.0
        || dev_w <= 0.0
        || dev_h <= 0.0
    {
        return 1.0;
    }
    (avail_w / dev_w).min(avail_h / dev_h)
}

// ---------------------------------------------------------------------------
// Rotation animation
// ---------------------------------------------------------------------------

/// Default device-rotation animation length.
pub const DEFAULT_ROTATION_DURATION: Duration = Duration::from_millis(320);

/// Cubic ease-in-out over `t` in `0..=1` (inputs are clamped).
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    }
}

/// Visual state of the device at one instant of a rotation animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotationTransform {
    /// Linear progress, `0.0..=1.0`.
    pub progress: f32,
    /// Eased progress, `0.0..=1.0`.
    pub eased: f32,
    /// Uniform scale to apply around the device center. Dips slightly
    /// mid-animation and is exactly `1.0` at both ends.
    pub scale: f32,
    /// Opacity multiplier, `0.0..=1.0`. Dips mid-animation, `1.0` at ends.
    pub alpha: f32,
    /// Quarter-turn sweep in degrees (`0.0` to `90.0`) for callers that
    /// rotate the canvas itself. Callers that swap width/height in layout
    /// should ignore this and use `scale`/`alpha` plus
    /// [`RotationAnimation::swap_ready_at`].
    pub angle_degrees: f32,
}

/// A running (or finished) device-rotation animation.
///
/// With `reduce_motion` set — or a zero duration — the animation is
/// finished immediately: progress is `1.0`, scale/alpha are `1.0`, and the
/// caller should apply the final orientation in the same frame.
#[derive(Debug, Clone, Copy)]
pub struct RotationAnimation {
    started: Instant,
    duration: Duration,
    reduce_motion: bool,
}

impl RotationAnimation {
    /// Start now with [`DEFAULT_ROTATION_DURATION`].
    pub fn start(reduce_motion: bool) -> Self {
        Self::start_with(DEFAULT_ROTATION_DURATION, reduce_motion)
    }

    /// Start now with an explicit duration.
    pub fn start_with(duration: Duration, reduce_motion: bool) -> Self {
        Self::new_at(Instant::now(), duration, reduce_motion)
    }

    /// Start at a known instant (deterministic; used by tests and by
    /// callers that already hold a frame timestamp).
    pub fn new_at(started: Instant, duration: Duration, reduce_motion: bool) -> Self {
        Self {
            started,
            duration,
            reduce_motion,
        }
    }

    /// An already-finished animation (initial state before any rotation).
    pub fn finished() -> Self {
        Self::new_at(Instant::now(), Duration::ZERO, false)
    }

    pub fn duration(&self) -> Duration {
        self.duration
    }

    pub fn reduce_motion(&self) -> bool {
        self.reduce_motion
    }

    /// Linear progress at `now`, `0.0..=1.0`.
    pub fn progress_at(&self, now: Instant) -> f32 {
        if self.reduce_motion || self.duration.is_zero() {
            return 1.0;
        }
        let elapsed = now.saturating_duration_since(self.started);
        (elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)
    }

    /// Linear progress right now.
    pub fn progress(&self) -> f32 {
        self.progress_at(Instant::now())
    }

    /// Eased progress at `now`, `0.0..=1.0`.
    pub fn eased_progress_at(&self, now: Instant) -> f32 {
        ease_in_out_cubic(self.progress_at(now))
    }

    pub fn is_finished_at(&self, now: Instant) -> bool {
        self.progress_at(now) >= 1.0
    }

    pub fn is_finished(&self) -> bool {
        self.is_finished_at(Instant::now())
    }

    /// True once the animation has passed its midpoint: the moment to swap
    /// the device width/height in layout while scale/alpha mask the jump.
    /// Immediately true under reduce-motion.
    pub fn swap_ready_at(&self, now: Instant) -> bool {
        self.eased_progress_at(now) >= 0.5
    }

    /// Full visual transform at `now`.
    pub fn transform_at(&self, now: Instant) -> RotationTransform {
        let progress = self.progress_at(now);
        let eased = ease_in_out_cubic(progress);
        // Sine dip: 0 at both ends, 1 at the midpoint.
        let dip = (eased * std::f32::consts::PI).sin().max(0.0);
        RotationTransform {
            progress,
            eased,
            scale: 1.0 - 0.06 * dip,
            alpha: 1.0 - 0.25 * dip,
            angle_degrees: 90.0 * eased,
        }
    }

    /// Full visual transform right now.
    pub fn transform(&self) -> RotationTransform {
        self.transform_at(Instant::now())
    }

    /// Convenience: just the scale at `now`.
    pub fn scale_at(&self, now: Instant) -> f32 {
        self.transform_at(now).scale
    }

    /// Convenience: just the alpha at `now`.
    pub fn alpha_at(&self, now: Instant) -> f32 {
        self.transform_at(now).alpha
    }
}

// ---------------------------------------------------------------------------
// Drag-and-drop overlay
// ---------------------------------------------------------------------------

/// Visibility state for the drop-target overlay, driven by host window
/// drag events (hovered file / dropped file / drag left). Each handler
/// returns whether the state changed, so the caller only redraws on change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DropOverlay {
    active: bool,
}

impl DropOverlay {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// A drag carrying files entered/hovered the window.
    pub fn on_hover(&mut self) -> bool {
        let changed = !self.active;
        self.active = true;
        changed
    }

    /// The drag left the window without dropping.
    pub fn on_leave(&mut self) -> bool {
        let changed = self.active;
        self.active = false;
        changed
    }

    /// Files were dropped; the overlay hides before install/import runs.
    pub fn on_drop(&mut self) -> bool {
        self.on_leave()
    }
}

/// Geometry of the centered drop panel inside a `win_w`x`win_h` window.
/// Pure, so hit-testing/tests can share it with the drawing code.
pub fn drop_panel_rect(win_w: f32, win_h: f32) -> DesktopRect {
    let w = 440.0f32.min((win_w - 24.0).max(80.0));
    let h = 190.0f32.min((win_h - 24.0).max(80.0));
    DesktopRect::new((win_w - w) * 0.5, (win_h - h) * 0.5, w, h)
}

/// Draw the modal drop overlay: scrim over the whole window plus a floating
/// accent-outlined panel reading "Drop to install / import".
///
/// `hint` is the secondary line (e.g. `"APK, image, text or GPX file"`);
/// pass `None` for that default. Draw last, above device and toolbar.
pub fn draw_drop_overlay(fb: &mut Framebuffer, theme: DesktopTheme, hint: Option<&str>) {
    let c = theme.colors();
    let win_w = fb.logical_width();
    let win_h = fb.logical_height();
    if win_w <= 0.0 || win_h <= 0.0 {
        return;
    }
    fb.fill_rect(0.0, 0.0, win_w, win_h, c.scrim);

    let panel = drop_panel_rect(win_w, win_h);
    draw_soft_shadow(fb, panel, 20.0, 0.9);
    fb.fill_round_rect_alpha(panel.x, panel.y, panel.w, panel.h, 20.0, c.panel);
    fb.stroke_round_rect(panel.x, panel.y, panel.w, panel.h, 20.0, 1.5, c.accent);
    draw_dashed_inset(fb, panel, 10.0, with_alpha(c.accent, 150));

    // Download-into-tray icon.
    let cx = panel.center_x();
    let icon_cy = panel.y + panel.h * 0.30;
    let icon_r = 26.0f32.min(panel.h * 0.16).max(10.0);
    fb.stroke_circle(cx, icon_cy, icon_r, 1.6, with_alpha(c.accent, 170));
    let a = icon_r * 0.52;
    fb.draw_line(cx, icon_cy - a, cx, icon_cy + a * 0.55, 2.4, c.accent);
    fb.draw_line(
        cx - a * 0.55,
        icon_cy + a * 0.05,
        cx,
        icon_cy + a * 0.62,
        2.4,
        c.accent,
    );
    fb.draw_line(
        cx + a * 0.55,
        icon_cy + a * 0.05,
        cx,
        icon_cy + a * 0.62,
        2.4,
        c.accent,
    );
    fb.draw_line(
        cx - a * 0.85,
        icon_cy + a * 0.95,
        cx + a * 0.85,
        icon_cy + a * 0.95,
        2.4,
        c.accent,
    );

    draw_centered_text(
        fb,
        "Drop to install / import",
        cx,
        panel.y + panel.h * 0.64,
        17.0,
        panel.w - 32.0,
        c.text_primary,
    );
    draw_centered_text(
        fb,
        hint.unwrap_or("APK, image, text or GPX file"),
        cx,
        panel.y + panel.h * 0.80,
        11.5,
        panel.w - 32.0,
        c.text_secondary,
    );
}

/// Dashed rectangle inset from `rect` by `inset` logical pixels.
fn draw_dashed_inset(fb: &mut Framebuffer, rect: DesktopRect, inset: f32, color: u32) {
    let x0 = rect.x + inset;
    let y0 = rect.y + inset;
    let x1 = rect.x + rect.w - inset;
    let y1 = rect.y + rect.h - inset;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let dash = 10.0;
    let gap = 7.0;
    let mut x = x0;
    while x < x1 {
        let end = (x + dash).min(x1);
        fb.draw_line(x, y0, end, y0, 1.4, color);
        fb.draw_line(x, y1, end, y1, 1.4, color);
        x += dash + gap;
    }
    let mut y = y0;
    while y < y1 {
        let end = (y + dash).min(y1);
        fb.draw_line(x0, y, x0, end, 1.4, color);
        fb.draw_line(x1, y, x1, end, 1.4, color);
        y += dash + gap;
    }
}

/// Centered text at baseline `y`, shrinking the size until it fits
/// `max_width` (down to a readable floor) instead of overflowing the panel.
fn draw_centered_text(
    fb: &mut Framebuffer,
    text: &str,
    center_x: f32,
    baseline_y: f32,
    size_px: f32,
    max_width: f32,
    color: u32,
) {
    let mut size = size_px;
    while size > 9.0 && fb.measure_text(text, size) > max_width {
        size -= 0.5;
    }
    let w = fb.measure_text(text, size);
    fb.draw_text(text, center_x - w * 0.5, baseline_y, size, color);
}

// ---------------------------------------------------------------------------
// Punch-hole camera and soft shadow
// ---------------------------------------------------------------------------

/// Draw a generic punch-hole front camera centered at (`cx`, `cy`) with the
/// given outer `radius` (logical pixels): dark housing, hairline ring,
/// blue-grey lens, and a small specular highlight. Draw after the screen
/// blit so it sits on top of the guest frame.
pub fn draw_punch_hole_camera(fb: &mut Framebuffer, cx: f32, cy: f32, radius: f32) {
    if radius <= 0.0 || !radius.is_finite() {
        return;
    }
    fb.fill_circle(cx, cy, radius, 0xFF05_070A);
    fb.stroke_circle(cx, cy, (radius - 0.5).max(0.5), 1.0, 0x33FF_FFFF);
    fb.fill_circle(cx, cy, radius * 0.58, 0xFF16_202E);
    fb.fill_circle(cx, cy, radius * 0.30, 0xFF0B_1220);
    fb.fill_circle(
        cx - radius * 0.24,
        cy - radius * 0.24,
        (radius * 0.15).max(0.8),
        0xB3BF_E3FF,
    );
}

/// Draw a soft, layered drop shadow under a rounded rectangle. Draw before
/// the rectangle itself; the shadow spreads ~18 logical pixels and is
/// offset slightly downward. `opacity` is `0.0..=1.0` (clamped).
pub fn draw_soft_shadow(fb: &mut Framebuffer, rect: DesktopRect, radius: f32, opacity: f32) {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    const LAYERS: u32 = 7;
    const SPREAD: f32 = 18.0;
    for i in (0..LAYERS).rev() {
        let t = (i + 1) as f32 / LAYERS as f32; // 1.0 outermost .. ~0.14 innermost
        let expand = SPREAD * t;
        // Alpha peaks near the rect edge and fades outward; stacked layers
        // approximate a blurred falloff.
        let alpha = (opacity * 46.0 * (1.0 - t * 0.72))
            .round()
            .clamp(0.0, 255.0) as u8;
        if alpha == 0 {
            continue;
        }
        fb.fill_round_rect_alpha(
            rect.x - expand,
            rect.y - expand + 4.0 + 5.0 * t,
            rect.w + expand * 2.0,
            rect.h + expand * 2.0,
            radius + expand,
            with_alpha(0xFF00_0000, alpha),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: u32) -> f32 {
        let r = ((color >> 16) & 0xff) as f32;
        let g = ((color >> 8) & 0xff) as f32;
        let b = (color & 0xff) as f32;
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    #[test]
    fn theme_toggle_round_trips() {
        let mut theme = DesktopTheme::default();
        assert_eq!(theme, DesktopTheme::Dark);
        assert!(theme.is_dark());
        theme.toggle();
        assert_eq!(theme, DesktopTheme::Light);
        assert_eq!(theme.label(), "Light");
        theme.toggle();
        assert_eq!(theme, DesktopTheme::Dark);
        assert_eq!(DesktopTheme::Dark.toggled(), DesktopTheme::Light);
    }

    #[test]
    fn theme_palettes_are_distinct_and_readable() {
        let dark = DesktopTheme::Dark.colors();
        let light = DesktopTheme::Light.colors();
        assert_ne!(dark.desk, light.desk);
        assert_ne!(dark.toolbar, light.toolbar);
        // Desk/toolbar/text are opaque; text contrasts with the desk.
        for c in [dark, light] {
            for opaque in [c.desk, c.toolbar, c.text_primary, c.accent] {
                assert_eq!(opaque >> 24, 0xff);
            }
            assert!((luminance(c.text_primary) - luminance(c.desk)).abs() > 100.0);
            assert!((luminance(c.accent_text) - luminance(c.accent)).abs() > 60.0);
        }
        assert!(luminance(dark.desk) < luminance(light.desk));
    }

    #[test]
    fn zoom_presets_cycle_and_label() {
        assert_eq!(ZoomPreset::default(), ZoomPreset::Fit);
        assert_eq!(ZoomPreset::Fifty.factor(), Some(0.5));
        assert_eq!(ZoomPreset::SeventyFive.factor(), Some(0.75));
        assert_eq!(ZoomPreset::Hundred.factor(), Some(1.0));
        assert_eq!(ZoomPreset::Fit.factor(), None);
        let labels: Vec<_> = ZoomPreset::ALL.iter().map(|p| p.label()).collect();
        assert_eq!(labels, ["50%", "75%", "100%", "Fit"]);
        // next walks the whole cycle and wraps; prev is its inverse.
        let mut p = ZoomPreset::Fifty;
        for expected in [
            ZoomPreset::SeventyFive,
            ZoomPreset::Hundred,
            ZoomPreset::Fit,
            ZoomPreset::Fifty,
        ] {
            p = p.next();
            assert_eq!(p, expected);
        }
        for preset in ZoomPreset::ALL {
            assert_eq!(preset.next().prev(), preset);
            assert_eq!(preset.prev().next(), preset);
        }
    }

    #[test]
    fn fit_factor_uses_limiting_dimension() {
        // Height limits: 800/1000 = 0.8 beats width 1000/500 = 2.0.
        assert!((fit_factor(1000.0, 800.0, 500.0, 1000.0) - 0.8).abs() < 1e-6);
        // Width limits.
        assert!((fit_factor(250.0, 900.0, 500.0, 1000.0) - 0.5).abs() < 1e-6);
        // Exact fit.
        assert!((fit_factor(500.0, 1000.0, 500.0, 1000.0) - 1.0).abs() < 1e-6);
        // Degenerate inputs never produce NaN/inf.
        for f in [
            fit_factor(0.0, 800.0, 500.0, 1000.0),
            fit_factor(1000.0, 800.0, 0.0, 1000.0),
            fit_factor(f32::NAN, 800.0, 500.0, 1000.0),
            fit_factor(1000.0, f32::INFINITY, 500.0, 1000.0),
        ] {
            assert_eq!(f, 1.0);
        }
    }

    #[test]
    fn zoom_scaled_size_matches_factor() {
        let (w, h) = ZoomPreset::SeventyFive.scaled_size(2000.0, 2000.0, 412.0, 915.0);
        assert!((w - 309.0).abs() < 1e-4);
        assert!((h - 686.25).abs() < 1e-4);
        // Fit fills the limiting dimension exactly.
        let (w, h) = ZoomPreset::Fit.scaled_size(412.0, 2000.0, 412.0, 915.0);
        assert!((w - 412.0).abs() < 1e-4);
        assert!((h - 915.0).abs() < 1e-4);
    }

    #[test]
    fn easing_endpoints_and_monotonic() {
        assert_eq!(ease_in_out_cubic(0.0), 0.0);
        assert_eq!(ease_in_out_cubic(1.0), 1.0);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(ease_in_out_cubic(-1.0), 0.0);
        assert_eq!(ease_in_out_cubic(2.0), 1.0);
        let mut prev = 0.0;
        for i in 1..=20 {
            let v = ease_in_out_cubic(i as f32 / 20.0);
            assert!(v >= prev, "easing must be monotonic");
            prev = v;
        }
    }

    #[test]
    fn rotation_progress_and_transform() {
        let t0 = Instant::now();
        let anim = RotationAnimation::new_at(t0, Duration::from_millis(400), false);
        assert_eq!(anim.progress_at(t0), 0.0);
        assert!(!anim.is_finished_at(t0));
        assert!(!anim.swap_ready_at(t0));

        let mid = t0 + Duration::from_millis(200);
        assert!((anim.progress_at(mid) - 0.5).abs() < 1e-6);
        assert!(anim.swap_ready_at(mid));
        let tr = anim.transform_at(mid);
        assert!((tr.angle_degrees - 45.0).abs() < 1e-4);
        assert!(tr.scale < 1.0 && tr.scale > 0.9);
        assert!(tr.alpha < 1.0 && tr.alpha > 0.7);

        let end = t0 + Duration::from_millis(400);
        assert_eq!(anim.progress_at(end), 1.0);
        assert!(anim.is_finished_at(end));
        let tr = anim.transform_at(end + Duration::from_secs(5));
        assert_eq!(tr.progress, 1.0);
        assert_eq!(tr.scale, 1.0);
        assert_eq!(tr.alpha, 1.0);
        assert_eq!(tr.angle_degrees, 90.0);
    }

    #[test]
    fn rotation_reduce_motion_and_zero_duration_finish_immediately() {
        let t0 = Instant::now();
        for anim in [
            RotationAnimation::new_at(t0, Duration::from_millis(400), true),
            RotationAnimation::new_at(t0, Duration::ZERO, false),
            RotationAnimation::finished(),
        ] {
            assert_eq!(anim.progress_at(t0), 1.0);
            assert!(anim.is_finished_at(t0));
            assert!(anim.swap_ready_at(t0));
            let tr = anim.transform_at(t0);
            assert_eq!(tr.scale, 1.0);
            assert_eq!(tr.alpha, 1.0);
        }
    }

    #[test]
    fn drop_overlay_state_transitions() {
        let mut overlay = DropOverlay::new();
        assert!(!overlay.is_active());
        assert!(overlay.on_hover());
        assert!(overlay.is_active());
        assert!(!overlay.on_hover(), "repeated hover is not a change");
        assert!(overlay.on_leave());
        assert!(!overlay.is_active());
        assert!(!overlay.on_leave());
        assert!(overlay.on_hover());
        assert!(overlay.on_drop());
        assert!(!overlay.is_active());
    }

    #[test]
    fn drop_panel_is_centered_and_bounded() {
        let panel = drop_panel_rect(1200.0, 900.0);
        assert_eq!((panel.w, panel.h), (440.0, 190.0));
        assert!((panel.center_x() - 600.0).abs() < 1e-6);
        assert!((panel.center_y() - 450.0).abs() < 1e-6);
        // Small windows shrink the panel instead of overflowing.
        let small = drop_panel_rect(320.0, 240.0);
        assert!(small.x >= 0.0 && small.y >= 0.0);
        assert!(small.x + small.w <= 320.0);
        assert!(small.y + small.h <= 240.0);
    }

    #[test]
    fn painting_desktop_and_toolbar_uses_theme_colors() {
        let mut fb = Framebuffer::new(200, 160, 0);
        paint_desktop(&mut fb, DesktopTheme::Dark);
        assert_eq!(fb.get_pixel(100, 0), DesktopTheme::Dark.colors().desk);
        draw_toolbar_background(&mut fb, DesktopTheme::Dark, 200.0, 42.0);
        assert_eq!(fb.get_pixel(100, 10), DesktopTheme::Dark.colors().toolbar);
        assert_eq!(
            fb.get_pixel(100, 41),
            DesktopTheme::Dark.colors().toolbar_border
        );

        let mut fb = Framebuffer::new(200, 160, 0);
        paint_desktop(&mut fb, DesktopTheme::Light);
        assert_eq!(fb.get_pixel(100, 0), DesktopTheme::Light.colors().desk);
    }

    #[test]
    fn drop_overlay_draws_panel_and_accent() {
        let mut fb = Framebuffer::new(640, 480, DesktopTheme::Dark.colors().desk);
        draw_drop_overlay(&mut fb, DesktopTheme::Dark, None);
        let panel = drop_panel_rect(640.0, 480.0);
        // Panel interior differs from the desk; scrim darkens the corners.
        let inside = fb.get_pixel(panel.center_x() as i32, (panel.y + 8.0) as i32);
        assert_ne!(inside, DesktopTheme::Dark.colors().desk);
        assert!(luminance(fb.get_pixel(2, 2)) < luminance(DesktopTheme::Dark.colors().desk));
        // Accent outline is present somewhere on the panel edge row.
        let accent = DesktopTheme::Dark.colors().accent;
        let row = panel.y as i32;
        assert!((0..640).any(|x| fb.get_pixel(x, row) == accent));
    }

    #[test]
    fn punch_hole_camera_is_dark_with_lens() {
        let mut fb = Framebuffer::new(120, 80, 0xFFFF_FFFF);
        draw_punch_hole_camera(&mut fb, 60.0, 40.0, 12.0);
        assert!(
            luminance(fb.get_pixel(60, 40)) < 40.0,
            "lens center is dark"
        );
        assert!(luminance(fb.get_pixel(60, 30)) < 40.0, "housing is dark");
        assert_eq!(fb.get_pixel(5, 5), 0xFFFF_FFFF, "outside stays untouched");
        // Degenerate radius is a no-op, not a panic.
        draw_punch_hole_camera(&mut fb, 60.0, 40.0, 0.0);
        draw_punch_hole_camera(&mut fb, 60.0, 40.0, f32::NAN);
    }

    #[test]
    fn soft_shadow_darkens_below_rect_only() {
        let desk = DesktopTheme::Light.colors().desk;
        let mut fb = Framebuffer::new(240, 200, desk);
        let rect = DesktopRect::new(60.0, 40.0, 120.0, 100.0);
        draw_soft_shadow(&mut fb, rect, 16.0, 1.0);
        // Just below the rect the shadow darkens the desk...
        assert!(luminance(fb.get_pixel(120, 146)) < luminance(desk));
        // ...far away it does not reach.
        assert_eq!(fb.get_pixel(4, 4), desk);
        assert_eq!(fb.get_pixel(236, 196), desk);
        // Zero opacity is a no-op.
        let mut fb = Framebuffer::new(240, 200, desk);
        draw_soft_shadow(&mut fb, rect, 16.0, 0.0);
        assert_eq!(fb.count_pixels_not(desk), 0);
    }
}
