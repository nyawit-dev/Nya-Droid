//! Material 3 Expressive motion engine: cubic-bezier & emphasized easing
//! curves, damped spring physics (interruptible/retargetable), Developer
//! Options animation scales (`0x..10x` + `reduce_motion`), touch ripples,
//! and offscreen layer snapshot slots for compositor-grade Android
//! transitions.
//!
//! Zero-overhead when idle: `Animator::is_animating()` drives event-loop
//! wakeups at 60 Hz only while a transition, spring, or ripple is active,
//! then drops straight back to `Wait` (0% CPU).

use std::time::Instant;

/// Standard Android / Material 3 animation scale steps in Developer Options.
pub const ANIM_SCALE_STEPS: [f32; 7] = [0.0, 0.5, 1.0, 1.5, 2.0, 5.0, 10.0];

/// Advance to the next Developer Options animation scale step.
pub fn next_anim_scale(current: f32) -> f32 {
    let idx = ANIM_SCALE_STEPS
        .iter()
        .position(|&s| (s - current).abs() < 0.05)
        .unwrap_or(2);
    ANIM_SCALE_STEPS[(idx + 1) % ANIM_SCALE_STEPS.len()]
}

/// Format an animation scale cleanly for UI labels (e.g. `"Off"`, `"1x"`, `"0.5x"`).
pub fn format_anim_scale(scale: f32) -> String {
    if scale <= 0.01 {
        "Off".to_owned()
    } else if (scale - scale.round()).abs() < 0.01 {
        format!("{}x", scale.round() as i32)
    } else {
        format!("{scale:.1}x")
    }
}

/// Developer Options animation scale configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationScales {
    pub window: f32,
    pub transition: f32,
    pub animator: f32,
    pub reduce_motion: bool,
}

impl Default for AnimationScales {
    fn default() -> Self {
        Self {
            window: 1.0,
            transition: 1.0,
            animator: 1.0,
            reduce_motion: false,
        }
    }
}

impl AnimationScales {
    pub fn effective_window(self, slow_legacy: bool) -> f32 {
        if self.reduce_motion {
            0.0
        } else if slow_legacy {
            self.window.max(1.0) * 4.0
        } else {
            self.window.max(0.0)
        }
    }

    pub fn effective_transition(self, slow_legacy: bool) -> f32 {
        if self.reduce_motion {
            0.0
        } else if slow_legacy {
            self.transition.max(1.0) * 4.0
        } else {
            self.transition.max(0.0)
        }
    }

    pub fn effective_animator(self, slow_legacy: bool) -> f32 {
        if self.reduce_motion {
            0.0
        } else if slow_legacy {
            self.animator.max(1.0) * 4.0
        } else {
            self.animator.max(0.0)
        }
    }
}

// ---------------------------------------------------------------------------
// Easing curves (Material 3 Expressive + classic AOSP)
// ---------------------------------------------------------------------------

/// Named easing curves matching Material 3 and Android framework interpolators.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Easing {
    Linear,
    /// M3 Standard: `cubic-bezier(0.2, 0.0, 0.0, 1.0)`.
    Standard,
    /// M3 Standard Decelerate: `cubic-bezier(0.0, 0.0, 0.0, 1.0)`.
    StandardDecelerate,
    /// M3 Standard Accelerate: `cubic-bezier(0.3, 0.0, 1.0, 1.0)`.
    StandardAccelerate,
    /// M3 Emphasized two-segment curve (fast takeoff, long gentle landing).
    Emphasized,
    /// M3 Emphasized Decelerate: `cubic-bezier(0.05, 0.7, 0.1, 1.0)`.
    EmphasizedDecelerate,
    /// M3 Emphasized Accelerate: `cubic-bezier(0.3, 0.0, 0.8, 0.15)`.
    EmphasizedAccelerate,
    /// Android `OvershootInterpolator(tension)`.
    Overshoot(f32),
    /// Android `BounceInterpolator`.
    Bounce,
    /// Arbitrary `cubic-bezier(x1, y1, x2, y2)`.
    CubicBezier(f32, f32, f32, f32),
}

impl Easing {
    /// Evaluate the curve at normalized time `t` in `0.0..=1.0`.
    pub fn sample(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        match self {
            Easing::Linear => t,
            Easing::Standard => cubic_bezier(0.2, 0.0, 0.0, 1.0, t),
            Easing::StandardDecelerate => cubic_bezier(0.0, 0.0, 0.0, 1.0, t),
            Easing::StandardAccelerate => cubic_bezier(0.3, 0.0, 1.0, 1.0, t),
            Easing::Emphasized => {
                // M3 Emphasized path splits at (0.1667, 0.4):
                // Seg 1: (0,0) -> (0.05, 0.0), (0.1333, 0.06), (0.1667, 0.4)
                // Seg 2: (0.1667, 0.4) -> (0.2083, 0.82), (0.25, 1.0), (1, 1)
                if t <= 0.166_667 {
                    let u = t / 0.166_667;
                    0.4 * cubic_bezier(0.3, 0.0, 0.8, 0.15, u)
                } else {
                    let u = (t - 0.166_667) / (1.0 - 0.166_667);
                    0.4 + 0.6 * cubic_bezier(0.05, 0.7, 0.1, 1.0, u)
                }
            }
            Easing::EmphasizedDecelerate => cubic_bezier(0.05, 0.7, 0.1, 1.0, t),
            Easing::EmphasizedAccelerate => cubic_bezier(0.3, 0.0, 0.8, 0.15, t),
            Easing::Overshoot(tension) => {
                let s = t - 1.0;
                s * s * ((tension + 1.0) * s + tension) + 1.0
            }
            Easing::Bounce => bounce_out(t),
            Easing::CubicBezier(x1, y1, x2, y2) => cubic_bezier(x1, y1, x2, y2, t),
        }
    }
}

/// Solve `x(u) = target_x` using Newton-Raphson with bisection fallback,
/// then evaluate `y(u)`.
fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, target_x: f32) -> f32 {
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;

    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;

    let sample_x = |u: f32| ((ax * u + bx) * u + cx) * u;
    let sample_dx = |u: f32| (3.0 * ax * u + 2.0 * bx) * u + cx;
    let sample_y = |u: f32| ((ay * u + by) * u + cy) * u;

    let mut u = target_x;
    for _ in 0..8 {
        let err = sample_x(u) - target_x;
        if err.abs() < 1e-5 {
            return sample_y(u);
        }
        let d = sample_dx(u);
        if d.abs() < 1e-6 {
            break;
        }
        u = (u - err / d).clamp(0.0, 1.0);
    }

    // Bisection fallback guarantees convergence on steep curves.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    u = target_x;
    for _ in 0..16 {
        let x = sample_x(u);
        if (x - target_x).abs() < 1e-5 {
            break;
        }
        if x < target_x {
            lo = u;
        } else {
            hi = u;
        }
        u = 0.5 * (lo + hi);
    }
    sample_y(u)
}

fn bounce_out(t: f32) -> f32 {
    const N1: f32 = 7.5625;
    const D1: f32 = 2.75;
    if t < 1.0 / D1 {
        N1 * t * t
    } else if t < 2.0 / D1 {
        let u = t - 1.5 / D1;
        N1 * u * u + 0.75
    } else if t < 2.5 / D1 {
        let u = t - 2.25 / D1;
        N1 * u * u + 0.9375
    } else {
        let u = t - 2.625 / D1;
        N1 * u * u + 0.984375
    }
}

// ---------------------------------------------------------------------------
// Spring physics (interruptible, retargetable, substepped for stability)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping_ratio: f32,
    pub pos_eps: f32,
    pub vel_eps: f32,
}

impl SpringConfig {
    /// Material 3 Expressive spatial fast (tap, icon press, chip, switch).
    pub const SPATIAL_FAST: Self = Self {
        stiffness: 1400.0,
        damping_ratio: 0.9,
        pos_eps: 0.001,
        vel_eps: 0.01,
    };
    /// Material 3 Expressive spatial default (drawer, shade, window, card).
    pub const SPATIAL_DEFAULT: Self = Self {
        stiffness: 700.0,
        damping_ratio: 0.9,
        pos_eps: 0.001,
        vel_eps: 0.01,
    };
    /// Material 3 Expressive spatial slow (full-screen morph, recents settle).
    pub const SPATIAL_SLOW: Self = Self {
        stiffness: 300.0,
        damping_ratio: 0.9,
        pos_eps: 0.001,
        vel_eps: 0.01,
    };
    /// Material 3 Expressive effects fast (critically damped: opacity, color).
    pub const EFFECTS_FAST: Self = Self {
        stiffness: 3800.0,
        damping_ratio: 1.0,
        pos_eps: 0.001,
        vel_eps: 0.01,
    };
    /// Material 3 Expressive effects default (critically damped: fade, scrim).
    pub const EFFECTS_DEFAULT: Self = Self {
        stiffness: 1600.0,
        damping_ratio: 1.0,
        pos_eps: 0.001,
        vel_eps: 0.01,
    };
    /// Material 3 Expressive effects slow (critically damped: theme fade).
    pub const EFFECTS_SLOW: Self = Self {
        stiffness: 800.0,
        damping_ratio: 1.0,
        pos_eps: 0.001,
        vel_eps: 0.01,
    };
}

/// Damped harmonic oscillator with velocity preservation on retarget.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub config: SpringConfig,
}

impl Spring {
    pub fn settled(initial: f32, config: SpringConfig) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            config,
        }
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Change destination while preserving current velocity (seamless reversal).
    pub fn retarget(&mut self, target: f32) {
        self.target = target;
    }

    /// Add an impulse (e.g. pointer fling release velocity in units/sec).
    pub fn add_velocity(&mut self, dv: f32) {
        self.velocity += dv;
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() <= self.config.pos_eps
            && self.velocity.abs() <= self.config.vel_eps
    }

    /// Advance by `dt_s` seconds (scaled by `scale`; `<= 0` snaps instantly).
    pub fn step(&mut self, dt_s: f32, scale: f32) {
        if scale <= 0.001 {
            self.snap(self.target);
            return;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return;
        }
        let total = (dt_s / scale).clamp(0.0, 0.1);
        const MAX_SUBSTEP: f32 = 1.0 / 240.0;
        let k = self.config.stiffness;
        let c = 2.0 * self.config.damping_ratio * k.sqrt();
        let mut remaining = total;
        while remaining > 0.0 {
            let h = remaining.min(MAX_SUBSTEP);
            let accel = -k * (self.value - self.target) - c * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
            remaining -= h;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }
}

// ---------------------------------------------------------------------------
// Time-based transitions (compatible with existing callers + deterministic)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnchorRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}

#[derive(Debug, Clone)]
pub struct Transition {
    started_at: Instant,
    duration_s: f32,
    easing: Easing,
}

impl Transition {
    /// Start a transition using M3 Emphasized Decelerate (backwards compatible).
    pub fn start(duration_ms: u32, slow: bool) -> Self {
        let scale = if slow { 4.0 } else { 1.0 };
        Self::start_with(duration_ms, Easing::EmphasizedDecelerate, scale)
    }

    /// Start a transition with explicit easing curve and scale (`<= 0` = instant).
    pub fn start_with(duration_ms: u32, easing: Easing, scale: f32) -> Self {
        Self::new_at(Instant::now(), duration_ms, easing, scale)
    }

    /// Deterministic constructor for unit tests.
    pub fn new_at(started_at: Instant, duration_ms: u32, easing: Easing, scale: f32) -> Self {
        let duration_s = if scale <= 0.001 {
            0.0
        } else {
            (duration_ms.max(16) as f32 / 1000.0) * scale
        };
        Self {
            started_at,
            duration_s,
            easing,
        }
    }

    pub fn raw_at(&self, now: Instant) -> f32 {
        if self.duration_s <= 0.0 {
            return 1.0;
        }
        (now.saturating_duration_since(self.started_at).as_secs_f32() / self.duration_s)
            .clamp(0.0, 1.0)
    }

    pub fn raw(&self) -> f32 {
        self.raw_at(Instant::now())
    }

    pub fn eased_at(&self, now: Instant) -> f32 {
        self.easing.sample(self.raw_at(now))
    }

    /// Smooth eased progress in `0.0..=1.0` (may momentarily overshoot for `Overshoot`).
    pub fn eased(&self) -> f32 {
        self.eased_at(Instant::now())
    }

    pub fn is_done_at(&self, now: Instant) -> bool {
        self.raw_at(now) >= 1.0
    }

    pub fn is_done(&self) -> bool {
        self.is_done_at(Instant::now())
    }

    pub fn easing(&self) -> Easing {
        self.easing
    }
}

/// Material 3 ink ripple expanding from a touch point.
#[derive(Debug, Clone)]
pub struct TouchRipple {
    pub x: f32,
    pub y: f32,
    pub max_radius: f32,
    pub started_at: Instant,
    pub duration_s: f32,
    pub color: u32,
}

impl TouchRipple {
    pub fn start(x: f32, y: f32, max_radius: f32, color: u32, scale: f32) -> Self {
        Self {
            x,
            y,
            max_radius: max_radius.max(18.0),
            started_at: Instant::now(),
            duration_s: if scale <= 0.001 { 0.0 } else { 0.36 * scale },
            color,
        }
    }

    /// Current `(radius, alpha)` at `now`, or `None` once finished.
    pub fn state_at(&self, now: Instant) -> Option<(f32, f32)> {
        if self.duration_s <= 0.0 {
            return None;
        }
        let t = (now.saturating_duration_since(self.started_at).as_secs_f32() / self.duration_s)
            .clamp(0.0, 1.0);
        if t >= 1.0 {
            return None;
        }
        let grow = Easing::StandardDecelerate.sample(t);
        let alpha = (1.0 - t) * (1.0 - t) * 0.18;
        Some((self.max_radius * grow, alpha))
    }
}

/// Central animator owned by `DeviceSession`.
pub struct Animator {
    pub app_enter: Option<Transition>,
    pub app_exit: Option<Transition>,
    pub app_anchor: Option<AnchorRect>,
    pub activity_slide: Option<Transition>,
    pub activity_forward: bool,
    pub shade_slide: Option<Transition>,
    pub drawer_slide: Option<Transition>,
    pub unlock_fade: Option<Transition>,
    pub page_slide: Option<Transition>,
    pub page_from_offset: f32,
    pub power_fade: Option<Transition>,
    pub bio_shake: Option<Transition>,
    pub theme_fade: Option<Transition>,
    pub boot_anim: Option<Transition>,
    /// Interactive predictive back gesture preview (0.0..=1.0).
    pub back_peek: f32,
    /// True = left edge drag, false = right edge drag.
    pub back_from_left: bool,
    /// Spring settling predictive back when released.
    pub back_spring: Spring,
    /// Active touch ripples (Material 3 ink feedback).
    pub ripples: Vec<TouchRipple>,
    /// Offscreen snapshots for compositor-grade screen transitions.
    pub snapshot_from: Option<gfx::Framebuffer>,
    pub snapshot_to: Option<gfx::Framebuffer>,
    last_tick: Instant,
}

impl std::fmt::Debug for Animator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Animator")
            .field("animating", &self.is_animating())
            .field("back_peek", &self.back_peek)
            .field("ripples", &self.ripples.len())
            .field("has_snapshot_from", &self.snapshot_from.is_some())
            .field("has_snapshot_to", &self.snapshot_to.is_some())
            .finish()
    }
}

impl Default for Animator {
    fn default() -> Self {
        Self {
            app_enter: None,
            app_exit: None,
            app_anchor: None,
            activity_slide: None,
            activity_forward: true,
            shade_slide: None,
            drawer_slide: None,
            unlock_fade: None,
            page_slide: None,
            page_from_offset: 0.0,
            power_fade: None,
            bio_shake: None,
            theme_fade: None,
            boot_anim: None,
            back_peek: 0.0,
            back_from_left: true,
            back_spring: Spring::settled(0.0, SpringConfig::SPATIAL_DEFAULT),
            ripples: Vec::new(),
            snapshot_from: None,
            snapshot_to: None,
            last_tick: Instant::now(),
        }
    }
}

impl Animator {
    pub fn tick_cleanup(&mut self) {
        self.tick(Instant::now(), AnimationScales::default(), false);
    }

    pub fn tick(&mut self, now: Instant, scales: AnimationScales, slow_legacy: bool) {
        let dt = now
            .saturating_duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        self.last_tick = now;

        for slot in [
            &mut self.app_enter,
            &mut self.app_exit,
            &mut self.activity_slide,
            &mut self.shade_slide,
            &mut self.drawer_slide,
            &mut self.unlock_fade,
            &mut self.power_fade,
            &mut self.bio_shake,
            &mut self.theme_fade,
            &mut self.boot_anim,
        ] {
            if slot.as_ref().is_some_and(|tr| tr.is_done_at(now)) {
                *slot = None;
            }
        }
        if self.page_slide.as_ref().is_some_and(|tr| tr.is_done_at(now)) {
            self.page_slide = None;
            self.page_from_offset = 0.0;
        }
        if self.app_enter.is_none() && self.app_exit.is_none() {
            self.app_anchor = None;
        }
        if !self.back_spring.is_settled() {
            self.back_spring
                .step(dt, scales.effective_transition(slow_legacy));
            self.back_peek = self.back_spring.value.clamp(0.0, 1.0);
        }
        self.ripples.retain(|r| r.state_at(now).is_some());
        if self.app_enter.is_none()
            && self.app_exit.is_none()
            && self.activity_slide.is_none()
            && self.theme_fade.is_none()
            && self.unlock_fade.is_none()
            && self.power_fade.is_none()
            && self.page_slide.is_none()
            && self.back_peek <= 0.001
        {
            self.snapshot_from = None;
            self.snapshot_to = None;
        }
    }

    pub fn spawn_ripple(&mut self, x: f32, y: f32, max_radius: f32, color: u32, scale: f32) {
        if scale <= 0.001 {
            return;
        }
        if self.ripples.len() >= 8 {
            self.ripples.remove(0);
        }
        self.ripples
            .push(TouchRipple::start(x, y, max_radius, color, scale));
    }

    pub fn is_animating(&self) -> bool {
        self.app_enter.is_some()
            || self.app_exit.is_some()
            || self.activity_slide.is_some()
            || self.shade_slide.is_some()
            || self.drawer_slide.is_some()
            || self.unlock_fade.is_some()
            || self.page_slide.is_some()
            || self.power_fade.is_some()
            || self.bio_shake.is_some()
            || self.theme_fade.is_some()
            || self.boot_anim.is_some()
            || !self.ripples.is_empty()
            || !self.back_spring.is_settled()
            || self.back_peek > 0.001
    }

    pub fn app_progress(&self) -> f32 {
        self.app_enter.as_ref().map_or(1.0, Transition::eased)
    }

    pub fn app_exit_progress(&self) -> f32 {
        self.app_exit.as_ref().map_or(1.0, Transition::eased)
    }

    pub fn activity_progress(&self) -> f32 {
        self.activity_slide.as_ref().map_or(1.0, Transition::eased)
    }

    pub fn unlock_progress(&self) -> f32 {
        self.unlock_fade.as_ref().map_or(1.0, Transition::eased)
    }

    pub fn shade_progress(&self) -> f32 {
        self.shade_slide.as_ref().map_or(1.0, Transition::eased)
    }

    pub fn drawer_progress(&self) -> f32 {
        self.drawer_slide.as_ref().map_or(1.0, Transition::eased)
    }

    pub fn page_offset_norm(&self) -> f32 {
        match &self.page_slide {
            Some(tr) => self.page_from_offset * (1.0 - tr.eased()),
            None => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_endpoints_and_characteristics() {
        let curves = [
            Easing::Linear,
            Easing::Standard,
            Easing::StandardDecelerate,
            Easing::StandardAccelerate,
            Easing::Emphasized,
            Easing::EmphasizedDecelerate,
            Easing::EmphasizedAccelerate,
            Easing::Overshoot(1.6),
            Easing::Bounce,
        ];
        for e in curves {
            assert_eq!(e.sample(0.0), 0.0, "{e:?} at 0");
            assert_eq!(e.sample(1.0), 1.0, "{e:?} at 1");
            assert!(e.sample(0.5) > 0.0, "{e:?} at 0.5");
        }
        // Decelerate moves faster early than accelerate.
        assert!(Easing::EmphasizedDecelerate.sample(0.2) > Easing::EmphasizedAccelerate.sample(0.2));
        // Overshoot briefly exceeds 1.0 before landing at 1.0.
        assert!(Easing::Overshoot(2.0).sample(0.7) > 1.0);
    }

    #[test]
    fn spring_converges_and_retargets_with_velocity() {
        let mut s = Spring::settled(0.0, SpringConfig::SPATIAL_DEFAULT);
        s.retarget(1.0);
        // Sample at ~100ms (mid-flight) before the snappy M3 spring settles.
        for _ in 0..6 {
            s.step(1.0 / 60.0, 1.0);
        }
        assert!(
            s.value > 0.3 && s.value < 1.0 && s.velocity > 0.0,
            "expected mid-flight state, got value={} velocity={}",
            s.value,
            s.velocity
        );
        // Reverse mid-flight: velocity should decelerate immediately.
        let v_before = s.velocity;
        s.retarget(0.0);
        s.step(1.0 / 60.0, 1.0);
        assert!(s.velocity < v_before);
        for _ in 0..120 {
            s.step(1.0 / 60.0, 1.0);
        }
        assert!(s.is_settled());
        assert!((s.value - 0.0).abs() <= 0.002);
    }

    #[test]
    fn transition_scale_zero_and_deterministic_clock() {
        let t0 = Instant::now();
        let instant = Transition::new_at(t0, 300, Easing::Standard, 0.0);
        assert!(instant.is_done_at(t0));
        assert_eq!(instant.eased_at(t0), 1.0);

        let tr = Transition::new_at(t0, 400, Easing::Linear, 1.0);
        assert_eq!(tr.raw_at(t0), 0.0);
        assert!((tr.raw_at(t0 + std::time::Duration::from_millis(200)) - 0.5).abs() < 0.01);
        assert!(tr.is_done_at(t0 + std::time::Duration::from_millis(400)));
    }

    #[test]
    fn anim_scale_steps_cycle_and_format() {
        assert_eq!(next_anim_scale(0.0), 0.5);
        assert_eq!(next_anim_scale(1.0), 1.5);
        assert_eq!(next_anim_scale(10.0), 0.0);
        assert_eq!(format_anim_scale(0.0), "Off");
        assert_eq!(format_anim_scale(0.5), "0.5x");
        assert_eq!(format_anim_scale(2.0), "2x");
    }
}
