//! Lightweight event-driven animation engine (zero allocation, 60 Hz only
//! while a transition is running, then drops straight back to Wait/0% CPU).

use std::time::Instant;

#[derive(Debug, Clone)]
pub struct Transition {
    started_at: Instant,
    duration_s: f32,
}

impl Transition {
    pub fn start(duration_ms: u32, slow: bool) -> Self {
        let mult = if slow { 4.0 } else { 1.0 };
        Self {
            started_at: Instant::now(),
            duration_s: (duration_ms.max(16) as f32 / 1000.0) * mult,
        }
    }

    pub fn raw(&self) -> f32 {
        (self.started_at.elapsed().as_secs_f32() / self.duration_s).clamp(0.0, 1.0)
    }

    /// Smooth Material 3 emphasized decelerate curve.
    pub fn eased(&self) -> f32 {
        let t = self.raw();
        1.0 - (1.0 - t).powi(3)
    }

    pub fn is_done(&self) -> bool {
        self.raw() >= 1.0
    }
}

#[derive(Debug, Default)]
pub struct Animator {
    pub app_enter: Option<Transition>,
    pub shade_slide: Option<Transition>,
    pub drawer_slide: Option<Transition>,
    pub unlock_fade: Option<Transition>,
    pub page_slide: Option<Transition>,
    pub page_from_offset: f32,
    /// Interactive predictive back gesture preview (0.0..=1.0).
    pub back_peek: f32,
    /// True = left edge drag, false = right edge drag.
    pub back_from_left: bool,
}

impl Animator {
    pub fn tick_cleanup(&mut self) {
        if self.app_enter.as_ref().is_some_and(Transition::is_done) {
            self.app_enter = None;
        }
        if self.shade_slide.as_ref().is_some_and(Transition::is_done) {
            self.shade_slide = None;
        }
        if self.drawer_slide.as_ref().is_some_and(Transition::is_done) {
            self.drawer_slide = None;
        }
        if self.unlock_fade.as_ref().is_some_and(Transition::is_done) {
            self.unlock_fade = None;
        }
        if self.page_slide.as_ref().is_some_and(Transition::is_done) {
            self.page_slide = None;
            self.page_from_offset = 0.0;
        }
    }

    pub fn is_animating(&self) -> bool {
        self.app_enter.is_some()
            || self.shade_slide.is_some()
            || self.drawer_slide.is_some()
            || self.unlock_fade.is_some()
            || self.page_slide.is_some()
            || self.back_peek > 0.001
    }

    pub fn app_progress(&self) -> f32 {
        self.app_enter.as_ref().map_or(1.0, Transition::eased)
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
