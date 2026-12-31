//! Simulated device sensors, environment controls (`Features / I/O`),
//! developer debug overlays, and key=value persistence. Runtime
//! settings live in `settings.conf` per instance — separate from the
//! device definition (`device.conf`, see the `device` crate) — with a
//! read fallback to the legacy `state.conf` name.

use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkMode {
    Wifi,
    FiveG,
    Lte,
    Slow3G,
    Offline,
}

impl NetworkMode {
    pub fn as_str(self) -> &'static str {
        match self {
            NetworkMode::Wifi => "Wi-Fi",
            NetworkMode::FiveG => "5G",
            NetworkMode::Lte => "LTE",
            NetworkMode::Slow3G => "3G",
            NetworkMode::Offline => "Offline",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "5g" | "fiveg" => NetworkMode::FiveG,
            "lte" | "4g" => NetworkMode::Lte,
            "3g" | "slow3g" => NetworkMode::Slow3G,
            "offline" | "none" => NetworkMode::Offline,
            _ => NetworkMode::Wifi,
        }
    }

    pub fn next(self) -> Self {
        match self {
            NetworkMode::Wifi => NetworkMode::FiveG,
            NetworkMode::FiveG => NetworkMode::Lte,
            NetworkMode::Lte => NetworkMode::Slow3G,
            NetworkMode::Slow3G => NetworkMode::Offline,
            NetworkMode::Offline => NetworkMode::Wifi,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavMode {
    Gesture,
    ThreeButton,
}

impl NavMode {
    pub fn as_str(self) -> &'static str {
        match self {
            NavMode::Gesture => "gesture",
            NavMode::ThreeButton => "3button",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "3button" | "buttons" | "three" => NavMode::ThreeButton,
            _ => NavMode::Gesture,
        }
    }
}

pub const GPS_PRESETS: [(&str, f64, f64, i32); 5] = [
    ("Jakarta", -6.2088, 106.8456, 28),
    ("Tokyo", 35.6762, 139.6503, 14),
    ("San Francisco", 37.7749, -122.4194, 17),
    ("London", 51.5072, -0.1276, 11),
    ("Singapore", 1.3521, 103.8198, 30),
];

#[derive(Debug, Clone)]
pub struct SensorState {
    pub battery_pct: u8,
    pub battery_charging: bool,
    pub low_power: bool,
    pub network: NetworkMode,
    pub gps_lat: f64,
    pub gps_lon: f64,
    pub gps_label: String,
    pub weather_c: i32,
    pub bio_enrolled: bool,
    pub bio_should_match: bool,
    pub bio_feedback: Option<(bool, Instant)>,
    pub brightness: f32,
    pub dnd: bool,
    pub muted: bool,
    pub ring_volume: u8,
    pub alarm_volume: u8,
    pub nav_mode: NavMode,
    pub wallpaper_id: u8,
    pub aod_enabled: bool,
    pub show_fps_hud: bool,
    pub show_tap_points: bool,
    pub layout_bounds: bool,
    pub slow_animations: bool,
    pub window_anim_scale: f32,
    pub transition_anim_scale: f32,
    pub animator_duration_scale: f32,
    pub reduce_motion: bool,
    pub override_time: Option<String>,
    pub last_shake: Option<Instant>,
    pub last_tap: Option<(f32, f32, Instant)>,
}

impl Default for SensorState {
    fn default() -> Self {
        Self {
            battery_pct: 84,
            battery_charging: false,
            low_power: false,
            network: NetworkMode::Wifi,
            gps_lat: -6.2088,
            gps_lon: 106.8456,
            gps_label: "Jakarta".to_owned(),
            weather_c: 28,
            bio_enrolled: true,
            bio_should_match: true,
            bio_feedback: None,
            brightness: 1.0,
            dnd: false,
            muted: false,
            ring_volume: 10,
            alarm_volume: 12,
            nav_mode: NavMode::ThreeButton,
            wallpaper_id: 0,
            aod_enabled: false,
            show_fps_hud: false,
            show_tap_points: false,
            layout_bounds: false,
            slow_animations: false,
            window_anim_scale: 1.0,
            transition_anim_scale: 1.0,
            animator_duration_scale: 1.0,
            reduce_motion: false,
            override_time: None,
            last_shake: None,
            last_tap: None,
        }
    }
}

impl SensorState {
    pub fn cycle_gps_preset(&mut self) -> &str {
        let cur = GPS_PRESETS
            .iter()
            .position(|(name, _, _, _)| *name == self.gps_label)
            .unwrap_or(0);
        let (name, lat, lon, temp) = GPS_PRESETS[(cur + 1) % GPS_PRESETS.len()];
        self.gps_label = name.to_owned();
        self.gps_lat = lat;
        self.gps_lon = lon;
        self.weather_c = temp;
        name
    }

    pub fn format_conf(&self, dark_mode: bool, volume_level: u8) -> String {
        let mut out = String::new();
        out.push_str(&format!("dark_mode={dark_mode}\n"));
        out.push_str(&format!("volume_level={volume_level}\n"));
        out.push_str(&format!("battery_pct={}\n", self.battery_pct));
        out.push_str(&format!("battery_charging={}\n", self.battery_charging));
        out.push_str(&format!("low_power={}\n", self.low_power));
        out.push_str(&format!("network={}\n", self.network.as_str()));
        out.push_str(&format!("gps_lat={:.5}\n", self.gps_lat));
        out.push_str(&format!("gps_lon={:.5}\n", self.gps_lon));
        out.push_str(&format!("gps_label={}\n", self.gps_label));
        out.push_str(&format!("weather_c={}\n", self.weather_c));
        out.push_str(&format!("bio_enrolled={}\n", self.bio_enrolled));
        out.push_str(&format!("bio_should_match={}\n", self.bio_should_match));
        out.push_str(&format!("brightness={:.2}\n", self.brightness));
        out.push_str(&format!("dnd={}\n", self.dnd));
        out.push_str(&format!("muted={}\n", self.muted));
        out.push_str(&format!("nav_mode={}\n", self.nav_mode.as_str()));
        out.push_str(&format!("wallpaper_id={}\n", self.wallpaper_id));
        out.push_str(&format!("aod_enabled={}\n", self.aod_enabled));
        out.push_str(&format!("show_fps_hud={}\n", self.show_fps_hud));
        out.push_str(&format!("show_tap_points={}\n", self.show_tap_points));
        out.push_str(&format!("layout_bounds={}\n", self.layout_bounds));
        out.push_str(&format!("slow_animations={}\n", self.slow_animations));
        out.push_str(&format!("window_anim_scale={:.2}\n", self.window_anim_scale));
        out.push_str(&format!(
            "transition_anim_scale={:.2}\n",
            self.transition_anim_scale
        ));
        out.push_str(&format!(
            "animator_duration_scale={:.2}\n",
            self.animator_duration_scale
        ));
        out.push_str(&format!("reduce_motion={}\n", self.reduce_motion));
        if let Some(t) = &self.override_time {
            out.push_str(&format!("override_time={t}\n"));
        }
        out
    }

    pub fn load_from(&mut self, path: &Path) -> (Option<bool>, Option<u8>) {
        let Ok(text) = std::fs::read_to_string(path) else {
            return (None, None);
        };
        let mut dark = None;
        let mut vol = None;
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "dark_mode" => dark = v.parse::<bool>().ok(),
                "volume_level" => vol = v.parse::<u8>().ok().map(|n| n.min(15)),
                "battery_pct" => {
                    if let Ok(n) = v.parse::<u8>() {
                        self.battery_pct = n.min(100);
                    }
                }
                "battery_charging" => {
                    if let Ok(b) = v.parse() {
                        self.battery_charging = b;
                    }
                }
                "low_power" => {
                    if let Ok(b) = v.parse() {
                        self.low_power = b;
                    }
                }
                "network" => self.network = NetworkMode::parse(v),
                "gps_lat" => {
                    if let Ok(f) = v.parse() {
                        self.gps_lat = f;
                    }
                }
                "gps_lon" => {
                    if let Ok(f) = v.parse() {
                        self.gps_lon = f;
                    }
                }
                "gps_label" if !v.is_empty() => self.gps_label = v.to_owned(),
                "weather_c" => {
                    if let Ok(n) = v.parse() {
                        self.weather_c = n;
                    }
                }
                "bio_enrolled" => {
                    if let Ok(b) = v.parse() {
                        self.bio_enrolled = b;
                    }
                }
                "bio_should_match" => {
                    if let Ok(b) = v.parse() {
                        self.bio_should_match = b;
                    }
                }
                "brightness" => {
                    if let Ok(f) = v.parse::<f32>() {
                        self.brightness = f.clamp(0.2, 1.0);
                    }
                }
                "dnd" => {
                    if let Ok(b) = v.parse() {
                        self.dnd = b;
                    }
                }
                "muted" => {
                    if let Ok(b) = v.parse() {
                        self.muted = b;
                    }
                }
                "nav_mode" => self.nav_mode = NavMode::parse(v),
                "wallpaper_id" => {
                    if let Ok(n) = v.parse::<u8>() {
                        self.wallpaper_id = n % 4;
                    }
                }
                "aod_enabled" => {
                    if let Ok(b) = v.parse() {
                        self.aod_enabled = b;
                    }
                }
                "show_fps_hud" => {
                    if let Ok(b) = v.parse() {
                        self.show_fps_hud = b;
                    }
                }
                "show_tap_points" => {
                    if let Ok(b) = v.parse() {
                        self.show_tap_points = b;
                    }
                }
                "layout_bounds" => {
                    if let Ok(b) = v.parse() {
                        self.layout_bounds = b;
                    }
                }
                "slow_animations" => {
                    if let Ok(b) = v.parse() {
                        self.slow_animations = b;
                    }
                }
                "window_anim_scale" => {
                    if let Ok(f) = v.parse::<f32>() {
                        self.window_anim_scale = f.clamp(0.0, 10.0);
                    }
                }
                "transition_anim_scale" => {
                    if let Ok(f) = v.parse::<f32>() {
                        self.transition_anim_scale = f.clamp(0.0, 10.0);
                    }
                }
                "animator_duration_scale" => {
                    if let Ok(f) = v.parse::<f32>() {
                        self.animator_duration_scale = f.clamp(0.0, 10.0);
                    }
                }
                "reduce_motion" => {
                    if let Ok(b) = v.parse() {
                        self.reduce_motion = b;
                    }
                }
                "override_time" => {
                    self.override_time = if v.is_empty() {
                        None
                    } else {
                        Some(v.to_owned())
                    };
                }
                _ => {}
            }
        }
        (dark, vol)
    }

    pub fn save_to(&self, path: &Path, dark_mode: bool, volume_level: u8) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, self.format_conf(dark_mode, volume_level));
    }
}

/// Per-instance runtime settings file name (`settings.conf`), kept
/// separate from the device definition file (`device.conf`).
pub const SETTINGS_FILE: &str = "settings.conf";
/// Legacy settings file name, still read as a fallback for instances
/// created before the device/settings split.
pub const LEGACY_STATE_FILE: &str = "state.conf";

/// Path new settings are written to inside an instance directory.
pub fn settings_path(dir: &Path) -> std::path::PathBuf {
    dir.join(SETTINGS_FILE)
}

/// Existing settings file to *read* from an instance directory:
/// `settings.conf` when present, else the legacy `state.conf`, else
/// the canonical `settings.conf` path (for first-time reads that
/// simply miss).
pub fn existing_settings_path(dir: &Path) -> std::path::PathBuf {
    let settings = dir.join(SETTINGS_FILE);
    if settings.exists() {
        return settings;
    }
    let legacy = dir.join(LEGACY_STATE_FILE);
    if legacy.exists() {
        return legacy;
    }
    settings
}
