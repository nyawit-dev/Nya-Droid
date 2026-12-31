//! Input event streams, activity lifecycle state machine, and the
//! system-services snapshot (location / network / clipboard) that the
//! engine forwards into the running application.
//!
//! This module is deliberately pure: it turns shell-level gestures
//! (tap, swipe, key press, home, lock, ...) into the ordered event
//! sequences Android would deliver (`MotionEvent` down/move/up/cancel,
//! `KeyEvent` down/up with repeats, `onCreate`..`onDestroy`), so the
//! sequencing rules can be unit-tested without a VM. `DeviceSession`
//! in `lib.rs` is the only place that materializes these as framework
//! objects and calls into the app.

use crate::sensors::{NetworkMode, SensorState};

// ---------------------------------------------------------------------------
// Touch (android.view.MotionEvent)
// ---------------------------------------------------------------------------

/// `MotionEvent` action codes, matching `android.view.MotionEvent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchAction {
    Down,
    Up,
    Move,
    Cancel,
    /// Mouse-wheel / trackpad scroll (`ACTION_SCROLL`), a standalone
    /// event that is not part of a down..up stream.
    Scroll,
}

impl TouchAction {
    pub fn android_code(self) -> i32 {
        match self {
            TouchAction::Down => 0,
            TouchAction::Up => 1,
            TouchAction::Move => 2,
            TouchAction::Cancel => 3,
            TouchAction::Scroll => 8,
        }
    }
}

/// One `MotionEvent` in a touch stream. Times are milliseconds on the
/// engine's monotonic uptime clock (Android's `SystemClock.uptimeMillis`
/// basis): `down_time_ms` is when the stream's `Down` happened and is
/// identical for every event in the stream, `event_time_ms` is when
/// this event happened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchEvent {
    pub action: TouchAction,
    pub x: f32,
    pub y: f32,
    pub down_time_ms: i64,
    pub event_time_ms: i64,
    pub pointer_id: i32,
    /// Vertical scroll amount; only meaningful for `TouchAction::Scroll`
    /// (`MotionEvent.AXIS_VSCROLL`, negative = scroll down in Android).
    pub vscroll: f32,
}

impl TouchEvent {
    fn new(action: TouchAction, x: f32, y: f32, down_time_ms: i64, event_time_ms: i64) -> Self {
        Self {
            action,
            x,
            y,
            down_time_ms,
            event_time_ms,
            pointer_id: 0,
            vscroll: 0.0,
        }
    }
}

/// Validates and timestamps a single-pointer touch stream.
///
/// Rules (mirroring Android's input dispatcher):
/// - `Down` opens a stream; a second `Down` while a stream is open
///   first cancels the previous stream at its last known position.
/// - `Move`/`Up`/`Cancel` with no open stream are dropped (empty vec),
///   so a stray release can never reach the app as an orphan `Up`.
/// - `Up`/`Cancel` close the stream.
/// - Event times never go backwards within a stream.
#[derive(Debug, Default)]
pub struct TouchTracker {
    active: Option<ActiveTouch>,
}

#[derive(Debug, Clone, Copy)]
struct ActiveTouch {
    down_time_ms: i64,
    last_x: f32,
    last_y: f32,
    last_time_ms: i64,
}

impl TouchTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// Feed one raw pointer sample; returns the events to dispatch to
    /// the app, in order (usually one, two when a `Down` pre-empts an
    /// unfinished stream, zero when the sample is not deliverable).
    pub fn feed(&mut self, action: TouchAction, x: f32, y: f32, now_ms: i64) -> Vec<TouchEvent> {
        match action {
            TouchAction::Down => {
                let mut out = Vec::new();
                if let Some(prev) = self.active.take() {
                    let t = now_ms.max(prev.last_time_ms);
                    out.push(TouchEvent::new(
                        TouchAction::Cancel,
                        prev.last_x,
                        prev.last_y,
                        prev.down_time_ms,
                        t,
                    ));
                }
                self.active = Some(ActiveTouch {
                    down_time_ms: now_ms,
                    last_x: x,
                    last_y: y,
                    last_time_ms: now_ms,
                });
                out.push(TouchEvent::new(action, x, y, now_ms, now_ms));
                out
            }
            TouchAction::Move | TouchAction::Up | TouchAction::Cancel => {
                let Some(prev) = self.active else {
                    return Vec::new();
                };
                let t = now_ms.max(prev.last_time_ms);
                if action == TouchAction::Move {
                    self.active = Some(ActiveTouch {
                        last_x: x,
                        last_y: y,
                        last_time_ms: t,
                        ..prev
                    });
                } else {
                    self.active = None;
                }
                vec![TouchEvent::new(action, x, y, prev.down_time_ms, t)]
            }
            TouchAction::Scroll => vec![TouchEvent {
                vscroll: 0.0,
                ..TouchEvent::new(action, x, y, now_ms, now_ms)
            }],
        }
    }

    /// Cancel any open stream (app backgrounded, lock screen, shade
    /// opened over the app, ...). Returns the `Cancel` to dispatch.
    pub fn cancel(&mut self, now_ms: i64) -> Vec<TouchEvent> {
        match self.active.take() {
            Some(prev) => vec![TouchEvent::new(
                TouchAction::Cancel,
                prev.last_x,
                prev.last_y,
                prev.down_time_ms,
                now_ms.max(prev.last_time_ms),
            )],
            None => Vec::new(),
        }
    }
}

/// Expand a completed swipe gesture into the full event stream the app
/// would have received live: `Down`, evenly interpolated `Move`s, `Up`.
/// `steps` is the number of `Move` events; times are spread evenly over
/// `duration_ms` starting at `start_ms`.
pub fn synthesize_swipe(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    start_ms: i64,
    duration_ms: i64,
    steps: usize,
) -> Vec<TouchEvent> {
    let duration = duration_ms.max(1);
    let mut out = Vec::with_capacity(steps + 2);
    out.push(TouchEvent::new(
        TouchAction::Down,
        x0,
        y0,
        start_ms,
        start_ms,
    ));
    for i in 1..=steps {
        let f = i as f32 / (steps + 1) as f32;
        let t = start_ms + (duration as f32 * f) as i64;
        out.push(TouchEvent::new(
            TouchAction::Move,
            x0 + (x1 - x0) * f,
            y0 + (y1 - y0) * f,
            start_ms,
            t,
        ));
    }
    out.push(TouchEvent::new(
        TouchAction::Up,
        x1,
        y1,
        start_ms,
        start_ms + duration,
    ));
    out
}

/// Sensible swipe duration/move count for a drag of `distance` px, used
/// when the presenter only reports the completed gesture.
pub fn swipe_timing(distance_px: f32) -> (i64, usize) {
    let duration = (distance_px * 0.9).clamp(90.0, 450.0) as i64;
    let steps = ((distance_px / 24.0).ceil() as usize).clamp(2, 24);
    (duration, steps)
}

// ---------------------------------------------------------------------------
// Keys (android.view.KeyEvent)
// ---------------------------------------------------------------------------

pub mod keycode {
    //! `android.view.KeyEvent` key codes used by the engine.
    pub const HOME: i32 = 3;
    pub const BACK: i32 = 4;
    pub const DPAD_UP: i32 = 19;
    pub const DPAD_DOWN: i32 = 20;
    pub const DPAD_LEFT: i32 = 21;
    pub const DPAD_RIGHT: i32 = 22;
    pub const DPAD_CENTER: i32 = 23;
    pub const VOLUME_UP: i32 = 24;
    pub const VOLUME_DOWN: i32 = 25;
    pub const POWER: i32 = 26;
    pub const TAB: i32 = 61;
    pub const SPACE: i32 = 62;
    pub const ENTER: i32 = 66;
    pub const DEL: i32 = 67; // backspace
    pub const ESCAPE: i32 = 111;
    pub const FORWARD_DEL: i32 = 112;
    pub const MOVE_HOME: i32 = 122;
    pub const MOVE_END: i32 = 123;
    pub const MENU: i32 = 82;
    pub const SEARCH: i32 = 84;
    pub const APP_SWITCH: i32 = 187;
}

/// Android key code for a printable character, if one exists
/// (`KEYCODE_A`..=`KEYCODE_Z` are 29..=54, `KEYCODE_0`..=`9` are 7..=16).
pub fn key_code_for_char(ch: char) -> Option<i32> {
    match ch {
        'a'..='z' => Some(29 + (ch as i32 - 'a' as i32)),
        'A'..='Z' => Some(29 + (ch as i32 - 'A' as i32)),
        '0'..='9' => Some(7 + (ch as i32 - '0' as i32)),
        ' ' => Some(keycode::SPACE),
        '\n' | '\r' => Some(keycode::ENTER),
        '\t' => Some(keycode::TAB),
        _ => None,
    }
}

/// `KeyEvent` action codes (`ACTION_DOWN` / `ACTION_UP`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Down,
    Up,
}

impl KeyAction {
    pub fn android_code(self) -> i32 {
        match self {
            KeyAction::Down => 0,
            KeyAction::Up => 1,
        }
    }
}

/// One `KeyEvent`. `unicode_char` is the character the key produces
/// (0 for non-printing keys), `repeat_count` counts auto-repeat downs
/// of a held key, times are uptime milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub action: KeyAction,
    pub key_code: i32,
    pub unicode_char: i32,
    pub repeat_count: i32,
    pub down_time_ms: i64,
    pub event_time_ms: i64,
    pub meta_state: i32,
}

/// Tracks held keys so repeated `Down`s become auto-repeat events with
/// an increasing `repeat_count` and the original `down_time_ms`, and a
/// stray `Up` for a key that is not held is dropped.
#[derive(Debug, Default)]
pub struct KeyTracker {
    held: Vec<(i32, i64, i32)>, // key_code, down_time_ms, repeat_count
}

impl KeyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn down(
        &mut self,
        key_code: i32,
        unicode_char: i32,
        meta_state: i32,
        now_ms: i64,
    ) -> KeyEvent {
        if let Some(entry) = self.held.iter_mut().find(|e| e.0 == key_code) {
            entry.2 += 1;
            return KeyEvent {
                action: KeyAction::Down,
                key_code,
                unicode_char,
                repeat_count: entry.2,
                down_time_ms: entry.1,
                event_time_ms: now_ms.max(entry.1),
                meta_state,
            };
        }
        self.held.push((key_code, now_ms, 0));
        KeyEvent {
            action: KeyAction::Down,
            key_code,
            unicode_char,
            repeat_count: 0,
            down_time_ms: now_ms,
            event_time_ms: now_ms,
            meta_state,
        }
    }

    pub fn up(&mut self, key_code: i32, meta_state: i32, now_ms: i64) -> Option<KeyEvent> {
        let idx = self.held.iter().position(|e| e.0 == key_code)?;
        let (_, down_time_ms, _) = self.held.remove(idx);
        Some(KeyEvent {
            action: KeyAction::Up,
            key_code,
            unicode_char: 0,
            repeat_count: 0,
            down_time_ms,
            event_time_ms: now_ms.max(down_time_ms),
            meta_state,
        })
    }

    /// Forget all held keys (focus lost / app backgrounded); returns the
    /// `Up` events to flush so the app never sees a stuck key.
    pub fn release_all(&mut self, now_ms: i64) -> Vec<KeyEvent> {
        self.held
            .drain(..)
            .map(|(key_code, down_time_ms, _)| KeyEvent {
                action: KeyAction::Up,
                key_code,
                unicode_char: 0,
                repeat_count: 0,
                down_time_ms,
                event_time_ms: now_ms.max(down_time_ms),
                meta_state: 0,
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Activity lifecycle
// ---------------------------------------------------------------------------

/// Lifecycle callbacks the engine can drive, in Android terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleCallback {
    Create,
    Start,
    Restart,
    Resume,
    Pause,
    Stop,
    Destroy,
}

impl LifecycleCallback {
    pub fn method_name(self) -> &'static str {
        match self {
            LifecycleCallback::Create => "onCreate",
            LifecycleCallback::Start => "onStart",
            LifecycleCallback::Restart => "onRestart",
            LifecycleCallback::Resume => "onResume",
            LifecycleCallback::Pause => "onPause",
            LifecycleCallback::Stop => "onStop",
            LifecycleCallback::Destroy => "onDestroy",
        }
    }

    pub fn signature(self) -> &'static str {
        match self {
            LifecycleCallback::Create => "(Landroid/os/Bundle;)V",
            _ => "()V",
        }
    }
}

/// Where the foreground activity sits in its lifecycle. `Paused` and
/// `Started` are only passed through transiently by the engine (it
/// always drives to `Resumed`, `Stopped`, or `Destroyed`), but they
/// are modeled so transition plans stay honest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LifecycleState {
    #[default]
    None,
    Created,
    Started,
    Resumed,
    Paused,
    Stopped,
    Destroyed,
}

/// Plan the callback sequence that moves an activity from `from` to
/// `to`, following Android's ordering:
/// launch `Create→Start→Resume`, home/lock `Pause→Stop`, return
/// `Restart→Start→Resume`, finish `Pause→Stop→Destroy` (or just
/// `Destroy` when already stopped). Returns `None` for transitions
/// Android would never make (e.g. resurrecting a destroyed activity).
pub fn lifecycle_plan(from: LifecycleState, to: LifecycleState) -> Option<Vec<LifecycleCallback>> {
    use LifecycleCallback as C;
    use LifecycleState as S;
    if from == to {
        return Some(Vec::new());
    }
    let plan: &[LifecycleCallback] = match (from, to) {
        (S::None, S::Created) => &[C::Create],
        (S::None, S::Resumed) => &[C::Create, C::Start, C::Resume],
        (S::Created, S::Started) => &[C::Start],
        (S::Created, S::Resumed) => &[C::Start, C::Resume],
        (S::Created, S::Destroyed) => &[C::Destroy],
        (S::Started, S::Resumed) => &[C::Resume],
        (S::Started, S::Stopped) => &[C::Stop],
        (S::Started, S::Destroyed) => &[C::Stop, C::Destroy],
        (S::Resumed, S::Paused) => &[C::Pause],
        (S::Resumed, S::Stopped) => &[C::Pause, C::Stop],
        (S::Resumed, S::Destroyed) => &[C::Pause, C::Stop, C::Destroy],
        (S::Paused, S::Resumed) => &[C::Resume],
        (S::Paused, S::Stopped) => &[C::Stop],
        (S::Paused, S::Destroyed) => &[C::Stop, C::Destroy],
        (S::Stopped, S::Started) => &[C::Restart, C::Start],
        (S::Stopped, S::Resumed) => &[C::Restart, C::Start, C::Resume],
        (S::Stopped, S::Destroyed) => &[C::Destroy],
        _ => return None,
    };
    Some(plan.to_vec())
}

// ---------------------------------------------------------------------------
// System services snapshot (location / network / clipboard)
// ---------------------------------------------------------------------------

/// `ConnectivityManager.TYPE_*` values; `-1` means no network.
pub fn network_type_code(mode: NetworkMode) -> i32 {
    match mode {
        NetworkMode::Wifi => 1,                                           // TYPE_WIFI
        NetworkMode::FiveG | NetworkMode::Lte | NetworkMode::Slow3G => 0, // TYPE_MOBILE
        NetworkMode::Offline => -1,
    }
}

/// Everything the shell knows that the app may read through framework
/// system services. The engine diffs snapshots and only pushes changes
/// into the framework holder, so listeners fire exactly on change.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemServicesSnapshot {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude_m: f64,
    pub accuracy_m: f32,
    /// `LocationManager.GPS_PROVIDER` code understood by the framework
    /// holder: 0 = "gps", 1 = "network".
    pub provider_code: i32,
    pub network_mode: NetworkMode,
    pub network_type: i32,
    pub network_connected: bool,
    pub network_metered: bool,
    pub clipboard: String,
}

impl SystemServicesSnapshot {
    pub fn from_shell(sensors: &SensorState, clipboard: &str) -> Self {
        Self {
            latitude: sensors.gps_lat,
            longitude: sensors.gps_lon,
            altitude_m: 0.0,
            accuracy_m: 5.0,
            provider_code: 0,
            network_mode: sensors.network,
            network_type: network_type_code(sensors.network),
            network_connected: sensors.network != NetworkMode::Offline,
            network_metered: matches!(
                sensors.network,
                NetworkMode::FiveG | NetworkMode::Lte | NetworkMode::Slow3G
            ),
            clipboard: clipboard.to_owned(),
        }
    }

    /// Which parts changed relative to the previously pushed snapshot.
    pub fn changes_since(&self, prev: Option<&Self>) -> ServiceChanges {
        match prev {
            None => ServiceChanges {
                location: true,
                network: true,
                clipboard: true,
            },
            Some(p) => ServiceChanges {
                location: self.latitude != p.latitude
                    || self.longitude != p.longitude
                    || self.altitude_m != p.altitude_m
                    || self.accuracy_m != p.accuracy_m
                    || self.provider_code != p.provider_code,
                network: self.network_type != p.network_type
                    || self.network_connected != p.network_connected
                    || self.network_metered != p.network_metered
                    || self.network_mode != p.network_mode,
                clipboard: self.clipboard != p.clipboard,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServiceChanges {
    pub location: bool,
    pub network: bool,
    pub clipboard: bool,
}

impl ServiceChanges {
    pub fn any(self) -> bool {
        self.location || self.network || self.clipboard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_stream_down_move_up_shares_down_time() {
        let mut t = TouchTracker::new();
        let down = t.feed(TouchAction::Down, 10.0, 20.0, 1_000);
        let mv = t.feed(TouchAction::Move, 30.0, 45.0, 1_050);
        let up = t.feed(TouchAction::Up, 32.0, 50.0, 1_120);
        assert_eq!(down[0].action, TouchAction::Down);
        assert_eq!(mv[0].action, TouchAction::Move);
        assert_eq!(up[0].action, TouchAction::Up);
        for ev in [&down[0], &mv[0], &up[0]] {
            assert_eq!(ev.down_time_ms, 1_000);
        }
        assert_eq!(mv[0].event_time_ms, 1_050);
        assert_eq!((up[0].x, up[0].y), (32.0, 50.0));
        assert!(!t.is_active());
    }

    #[test]
    fn orphan_move_and_up_are_dropped() {
        let mut t = TouchTracker::new();
        assert!(t.feed(TouchAction::Move, 1.0, 1.0, 10).is_empty());
        assert!(t.feed(TouchAction::Up, 1.0, 1.0, 20).is_empty());
        assert!(t.feed(TouchAction::Cancel, 1.0, 1.0, 30).is_empty());
    }

    #[test]
    fn second_down_cancels_previous_stream_at_last_position() {
        let mut t = TouchTracker::new();
        t.feed(TouchAction::Down, 0.0, 0.0, 100);
        t.feed(TouchAction::Move, 40.0, 60.0, 150);
        let out = t.feed(TouchAction::Down, 200.0, 200.0, 200);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].action, TouchAction::Cancel);
        assert_eq!((out[0].x, out[0].y), (40.0, 60.0));
        assert_eq!(out[0].down_time_ms, 100);
        assert_eq!(out[1].action, TouchAction::Down);
        assert_eq!(out[1].down_time_ms, 200);
    }

    #[test]
    fn cancel_closes_stream_and_times_never_go_backwards() {
        let mut t = TouchTracker::new();
        t.feed(TouchAction::Down, 5.0, 5.0, 500);
        // Clock sample earlier than the down (presenter jitter).
        let mv = t.feed(TouchAction::Move, 6.0, 6.0, 450);
        assert_eq!(mv[0].event_time_ms, 500);
        let cancel = t.cancel(600);
        assert_eq!(cancel[0].action, TouchAction::Cancel);
        assert!(t.cancel(700).is_empty());
        assert!(t.feed(TouchAction::Up, 6.0, 6.0, 800).is_empty());
    }

    #[test]
    fn synthesized_swipe_is_ordered_interpolated_stream() {
        let events = synthesize_swipe(0.0, 400.0, 0.0, 100.0, 2_000, 300, 5);
        assert_eq!(events.len(), 7);
        assert_eq!(events[0].action, TouchAction::Down);
        assert_eq!(events[6].action, TouchAction::Up);
        assert!(events[1..6].iter().all(|e| e.action == TouchAction::Move));
        // Monotonic y and time, shared down time.
        for pair in events.windows(2) {
            assert!(pair[1].y <= pair[0].y);
            assert!(pair[1].event_time_ms > pair[0].event_time_ms);
        }
        assert!(events.iter().all(|e| e.down_time_ms == 2_000));
        assert_eq!(events[6].event_time_ms, 2_300);
        assert_eq!(events[6].y, 100.0);
    }

    #[test]
    fn key_repeat_counts_and_stray_up_dropped() {
        let mut k = KeyTracker::new();
        let d0 = k.down(keycode::DEL, 0, 0, 100);
        let d1 = k.down(keycode::DEL, 0, 0, 550);
        let d2 = k.down(keycode::DEL, 0, 0, 600);
        assert_eq!(
            (d0.repeat_count, d1.repeat_count, d2.repeat_count),
            (0, 1, 2)
        );
        assert_eq!(d2.down_time_ms, 100);
        let up = k.up(keycode::DEL, 0, 650).expect("held key up");
        assert_eq!(up.action, KeyAction::Up);
        assert_eq!(up.down_time_ms, 100);
        assert!(k.up(keycode::DEL, 0, 700).is_none());
    }

    #[test]
    fn release_all_flushes_held_keys() {
        let mut k = KeyTracker::new();
        k.down(29, 'a' as i32, 0, 10);
        k.down(keycode::SPACE, ' ' as i32, 0, 20);
        let ups = k.release_all(30);
        assert_eq!(ups.len(), 2);
        assert!(ups.iter().all(|e| e.action == KeyAction::Up));
        assert!(k.release_all(40).is_empty());
    }

    #[test]
    fn char_key_codes_match_android() {
        assert_eq!(key_code_for_char('a'), Some(29));
        assert_eq!(key_code_for_char('z'), Some(54));
        assert_eq!(key_code_for_char('A'), Some(29));
        assert_eq!(key_code_for_char('0'), Some(7));
        assert_eq!(key_code_for_char('9'), Some(16));
        assert_eq!(key_code_for_char(' '), Some(keycode::SPACE));
        assert_eq!(key_code_for_char('\n'), Some(keycode::ENTER));
        assert_eq!(key_code_for_char('!'), None);
    }

    #[test]
    fn lifecycle_plans_follow_android_order() {
        use LifecycleCallback as C;
        use LifecycleState as S;
        assert_eq!(
            lifecycle_plan(S::None, S::Resumed).unwrap(),
            [C::Create, C::Start, C::Resume]
        );
        assert_eq!(
            lifecycle_plan(S::Resumed, S::Stopped).unwrap(),
            [C::Pause, C::Stop]
        );
        assert_eq!(
            lifecycle_plan(S::Stopped, S::Resumed).unwrap(),
            [C::Restart, C::Start, C::Resume]
        );
        assert_eq!(
            lifecycle_plan(S::Resumed, S::Destroyed).unwrap(),
            [C::Pause, C::Stop, C::Destroy]
        );
        assert_eq!(
            lifecycle_plan(S::Stopped, S::Destroyed).unwrap(),
            [C::Destroy]
        );
        assert_eq!(lifecycle_plan(S::Resumed, S::Resumed).unwrap(), []);
        assert!(lifecycle_plan(S::Destroyed, S::Resumed).is_none());
        assert!(lifecycle_plan(S::None, S::Stopped).is_none());
    }

    #[test]
    fn services_snapshot_maps_shell_state_and_diffs() {
        let mut sensors = SensorState::default();
        let snap = SystemServicesSnapshot::from_shell(&sensors, "hello");
        assert_eq!(snap.network_type, 1); // Wi-Fi
        assert!(snap.network_connected);
        assert!(!snap.network_metered);
        assert_eq!(snap.clipboard, "hello");
        assert_eq!(
            snap.changes_since(None),
            ServiceChanges {
                location: true,
                network: true,
                clipboard: true
            }
        );
        assert!(!snap.changes_since(Some(&snap)).any());

        sensors.network = NetworkMode::Offline;
        sensors.cycle_gps_preset();
        let next = SystemServicesSnapshot::from_shell(&sensors, "hello");
        let changes = next.changes_since(Some(&snap));
        assert!(changes.location);
        assert!(changes.network);
        assert!(!changes.clipboard);
        assert_eq!(next.network_type, -1);
        assert!(!next.network_connected);

        sensors.network = NetworkMode::Lte;
        let lte = SystemServicesSnapshot::from_shell(&sensors, "bye");
        assert_eq!(lte.network_type, 0); // mobile
        assert!(lte.network_metered);
        assert!(lte.changes_since(Some(&next)).clipboard);
    }
}
