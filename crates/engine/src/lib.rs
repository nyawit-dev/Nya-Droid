//! NyawitDroid device engine: mini ActivityManager, Material 3 Expressive
//! launcher, full system apps, 2-stage Notification Shade & Quick Settings,
//! animations, sensors/I/O simulation, and keyboard/scroll/touch input.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub mod anim;
pub mod app_state;
pub mod icons;
pub mod render_apps;
pub mod script;
pub mod sensors;
pub mod shade;
pub mod timeutil;
pub mod webcam;

use anim::{Animator, Transition};
use app_state::{
    eval_math_expr, AlarmItem, ClockTab, ContextMenu, NoteItem, SettingsPage, SystemAppsState,
};
use icons::*;
use render_apps::*;
use sensors::{NavMode, SensorState};
use shade::{ShadeStage, ShadeState};
use timeutil::LocalClock;

#[derive(Debug)]
pub enum EngineError {
    Apk(apk::ApkError),
    Vm(vm::VmError),
    Dex(dex::DexError),
    Io(std::io::Error),
    Message(String),
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineError::Apk(e) => write!(f, "{e}"),
            EngineError::Vm(e) => write!(f, "{e}"),
            EngineError::Dex(e) => write!(f, "{e}"),
            EngineError::Io(e) => write!(f, "I/O: {e}"),
            EngineError::Message(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for EngineError {}
impl From<apk::ApkError> for EngineError {
    fn from(e: apk::ApkError) -> Self {
        EngineError::Apk(e)
    }
}
impl From<vm::VmError> for EngineError {
    fn from(e: vm::VmError) -> Self {
        EngineError::Vm(e)
    }
}
impl From<dex::DexError> for EngineError {
    fn from(e: dex::DexError) -> Self {
        EngineError::Dex(e)
    }
}
impl From<std::io::Error> for EngineError {
    fn from(e: std::io::Error) -> Self {
        EngineError::Io(e)
    }
}

type Result<T> = std::result::Result<T, EngineError>;

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub info: apk::ApkInfo,
    pub apk_bytes: Vec<u8>,
}

/// List installed APKs in `<instance_dir>/apps/*.apk` (empty if none).
pub fn list_installed_apps(instance_dir: &Path) -> Result<Vec<InstalledApp>> {
    let apps_dir = instance_dir.join("apps");
    let mut paths: Vec<PathBuf> = Vec::new();
    match std::fs::read_dir(&apps_dir) {
        Ok(rd) => {
            for entry in rd {
                let entry = entry?;
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "apk") {
                    paths.push(path);
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    }
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let bytes = std::fs::read(&path)?;
        if let Ok(archive) = apk::ApkArchive::parse(&bytes) {
            out.push(InstalledApp {
                info: archive.info.clone(),
                apk_bytes: bytes,
            });
        }
    }
    Ok(out)
}

/// Copy `apk_path` into the instance apps dir and return its info.
pub fn install_apk(instance_dir: &Path, apk_path: &Path) -> Result<apk::ApkInfo> {
    let bytes = std::fs::read(apk_path)?;
    let archive = apk::ApkArchive::parse(&bytes)?;
    let apps_dir = instance_dir.join("apps");
    std::fs::create_dir_all(&apps_dir)?;
    let file_name = apk_path
        .file_name()
        .map(|n| n.to_owned())
        .unwrap_or_else(|| std::ffi::OsString::from("app.apk"));
    std::fs::write(apps_dir.join(file_name), &bytes)?;
    Ok(archive.info)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavAction {
    Back,
    Home,
    Recents,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemScreen {
    None,
    Settings,
    About,
    Calc,
    Clock,
    Files,
    Camera,
    Gallery,
    Notes,
    Phone,
    Messages,
    Browser,
}

const DOCK_H: f32 = 76.0;
const LAUNCHER_COLS: u32 = 3;
const LAUNCHER_CELL_H: f32 = 118.0;

pub struct DeviceSession<W: Write> {
    vm: vm::Vm<W>,
    width: u32,
    height: u32,
    render_scale: f32,
    instance_dir: Option<PathBuf>,
    activity_class: Option<String>,
    activity_handle: Option<u64>,
    launcher_mode: bool,
    show_recents: bool,
    system_screen: SystemScreen,
    locked: bool,
    volume_level: u8,
    volume_hud_at: Option<Instant>,
    quick_settings: bool,
    qs_wifi: bool,
    qs_bt: bool,
    qs_airplane: bool,
    calc_expr: String,
    cam_front: bool,
    cam_flash: bool,
    cam_zoom_idx: u8,
    cam_mode_idx: u8,
    cam_photo_count: u32,
    cam_shutter_flash: Option<Instant>,
    webcam_enabled: bool,
    webcam: Option<webcam::WebcamCapture>,
    dark_mode: bool,
    device_name: String,
    api_level: u32,
    toast: Option<(String, Instant)>,
    recents: Vec<String>,
    installed: Vec<InstalledApp>,
    icons: HashMap<String, Option<(u32, u32, Vec<u32>)>>,
    native_libs: Vec<LoadedNativeLib>,

    // Upgrades (Fase A–E)
    pub anim: Animator,
    pub sensors: SensorState,
    pub shade: ShadeState,
    pub apps: SystemAppsState,
    last_minute: u32,
    pending_thumb_capture: Option<(String, String)>,
}

impl<W: Write> DeviceSession<W> {
    pub fn new(
        framework_dex: Option<dex::DexFile>,
        installed: Vec<InstalledApp>,
        width: u32,
        height: u32,
        out: W,
    ) -> Self {
        let dexes: Vec<dex::DexFile> = framework_dex.into_iter().collect();
        let mut icons: HashMap<String, Option<(u32, u32, Vec<u32>)>> = HashMap::new();
        for app in &installed {
            let decoded = apk::ApkArchive::parse(&app.apk_bytes)
                .ok()
                .and_then(|archive| {
                    let icon_path = archive.info.application_icon.clone()?;
                    let bytes = archive.read_entry(&icon_path).ok().flatten()?;
                    gfx::decode_png(&bytes)
                });
            icons.insert(app.info.package.clone(), decoded);
        }
        Self {
            vm: vm::Vm::new_with_dexes(dexes, out),
            width,
            height,
            render_scale: 1.0,
            instance_dir: None,
            activity_class: None,
            activity_handle: None,
            launcher_mode: true,
            show_recents: false,
            system_screen: SystemScreen::None,
            locked: false,
            volume_level: 9,
            volume_hud_at: None,
            quick_settings: false,
            qs_wifi: true,
            qs_bt: false,
            qs_airplane: false,
            calc_expr: "0".to_owned(),
            cam_front: false,
            cam_flash: false,
            cam_zoom_idx: 1,
            cam_mode_idx: 1,
            cam_photo_count: 0,
            cam_shutter_flash: None,
            webcam_enabled: false,
            webcam: None,
            dark_mode: true,
            device_name: "Pixel 7".to_owned(),
            api_level: 33,
            toast: None,
            recents: Vec::new(),
            installed,
            icons,
            native_libs: Vec::new(),
            anim: Animator::default(),
            sensors: SensorState::default(),
            shade: ShadeState::default(),
            apps: SystemAppsState::default(),
            last_minute: LocalClock::now().minute,
            pending_thumb_capture: None,
        }
    }

    pub fn set_instance_dir(&mut self, dir: PathBuf) {
        let state_path = dir.join("state.conf");
        let (dark, vol) = self.sensors.load_from(&state_path);
        if let Some(d) = dark {
            self.dark_mode = d;
        }
        if let Some(v) = vol {
            self.volume_level = v;
        }
        self.apps.load_notes(&dir);
        self.apps.refresh_gallery(&dir);
        self.instance_dir = Some(dir);
    }

    pub fn save_state(&self) {
        if let Some(dir) = &self.instance_dir {
            self.sensors
                .save_to(&dir.join("state.conf"), self.dark_mode, self.volume_level);
            self.apps.save_notes(dir);
        }
    }

    pub fn vm(&mut self) -> &mut vm::Vm<W> {
        &mut self.vm
    }

    pub fn is_launcher(&self) -> bool {
        self.launcher_mode && self.system_screen == SystemScreen::None
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn render_scale(&self) -> f32 {
        self.render_scale
    }

    pub fn set_render_scale(&mut self, scale: f32) {
        self.render_scale = scale.clamp(1.0, 3.0);
    }

    pub fn is_dark_mode(&self) -> bool {
        self.dark_mode
    }

    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    pub fn api_level(&self) -> u32 {
        self.api_level
    }

    pub fn set_device_info(&mut self, name: impl Into<String>, api_level: u32) {
        self.device_name = name.into();
        self.api_level = api_level;
    }

    pub fn set_size(&mut self, width: u32, height: u32) {
        self.width = width.max(240);
        self.height = height.max(320);
    }

    fn chime(&self, freq: f32, ms: u32) {
        if !self.sensors.muted && self.volume_level > 0 {
            audio::play_ui_chime(freq, ms, (self.volume_level as f32 / 15.0) * 0.45);
        }
    }

    pub fn toggle_dark_mode(&mut self) {
        self.dark_mode = !self.dark_mode;
        self.save_state();
        self.show_toast(if self.dark_mode {
            "Dark Mode"
        } else {
            "Light Mode"
        });
    }

    pub fn toggle_orientation(&mut self) -> (u32, u32) {
        std::mem::swap(&mut self.width, &mut self.height);
        self.show_toast(if self.width > self.height {
            "Landscape"
        } else {
            "Portrait"
        });
        (self.width, self.height)
    }

    pub fn toggle_nav_mode(&mut self) {
        self.sensors.nav_mode = match self.sensors.nav_mode {
            NavMode::Gesture => NavMode::ThreeButton,
            NavMode::ThreeButton => NavMode::Gesture,
        };
        self.save_state();
        self.show_toast(match self.sensors.nav_mode {
            NavMode::Gesture => "Gesture Nav",
            NavMode::ThreeButton => "3-Button Nav",
        });
    }

    pub fn cycle_wallpaper(&mut self) {
        self.sensors.wallpaper_id = (self.sensors.wallpaper_id + 1) % 4;
        self.save_state();
        let name = ["Aurora", "Ocean", "Sunset", "Slate"][self.sensors.wallpaper_id as usize];
        self.show_toast(format!("Wallpaper: {name}"));
    }

    pub fn cycle_gps_preset(&mut self) {
        let name = self.sensors.cycle_gps_preset().to_owned();
        self.save_state();
        self.show_toast(format!("GPS: {name}"));
    }

    pub fn cycle_network(&mut self) {
        self.sensors.network = self.sensors.network.next();
        self.qs_airplane = self.sensors.network == sensors::NetworkMode::Offline;
        self.save_state();
        self.show_toast(format!("Network: {}", self.sensors.network.as_str()));
    }

    pub fn toggle_charging(&mut self) {
        self.sensors.battery_charging = !self.sensors.battery_charging;
        self.save_state();
        self.show_toast(if self.sensors.battery_charging {
            "Charging"
        } else {
            "Discharging"
        });
    }

    pub fn set_battery_pct(&mut self, pct: u8) {
        self.sensors.battery_pct = pct.min(100);
        self.save_state();
        self.show_toast(format!("Battery: {}%", self.sensors.battery_pct));
    }

    pub fn trigger_bio(&mut self, matched: bool) {
        if !self.sensors.bio_enrolled {
            self.show_toast("Fingerprint not enrolled");
            return;
        }
        self.sensors.bio_feedback = Some((matched, Instant::now()));
        if matched && self.locked {
            self.locked = false;
            self.anim.unlock_fade = Some(Transition::start(220, self.sensors.slow_animations));
            self.chime(880.0, 90);
            self.show_toast("Biometric Match");
        } else {
            self.chime(220.0, 120);
            self.show_toast("Fingerprint Not Recognized");
        }
    }

    pub fn shake(&mut self) {
        self.sensors.last_shake = Some(Instant::now());
        self.chime(520.0, 60);
        self.show_toast("Device Shaken");
    }

    pub fn push_notification(&mut self, app: &str, title: &str, body: &str) {
        if !self.sensors.dnd {
            self.chime(740.0, 110);
        }
        let now = LocalClock::now().hh_mm();
        self.shade.push(app, title, body, &now, 0xFF6366F1);
    }

    pub fn open_url(&mut self, uri: &str) {
        let trimmed = uri.trim();
        if trimmed.is_empty() {
            return;
        }
        self.apps.browser_url = trimmed.to_owned();
        if !self.apps.browser_history.contains(&self.apps.browser_url) {
            self.apps
                .browser_history
                .push(self.apps.browser_url.clone());
        }
        self.open_browser();
        self.show_toast(format!("Opened {trimmed}"));
    }

    pub fn set_webcam_enabled(&mut self, enabled: bool) {
        self.webcam_enabled = enabled;
        if !enabled {
            self.webcam = None;
        }
    }

    pub fn needs_webcam_tick(&self) -> bool {
        self.system_screen == SystemScreen::Camera && self.webcam.is_some()
    }

    fn stop_webcam_if_not_camera(&mut self) {
        if self.system_screen != SystemScreen::Camera && self.webcam.is_some() {
            self.webcam = None;
        }
    }

    fn enter_system_screen(&mut self, screen: SystemScreen, title: &str, id: &str) {
        self.capture_current_recent();
        self.system_screen = screen;
        self.stop_webcam_if_not_camera();
        self.launcher_mode = false;
        self.show_recents = false;
        self.quick_settings = false;
        self.shade.stage = ShadeStage::Closed;
        self.apps.drawer_open = false;
        self.apps.search_active = false;
        self.apps.context_menu = None;
        self.anim.app_enter = Some(Transition::start(220, self.sensors.slow_animations));
        self.pending_thumb_capture = Some((id.to_owned(), title.to_owned()));
    }

    fn capture_current_recent(&mut self) {
        let (id, title) = match self.system_screen {
            SystemScreen::Settings => ("sys:settings", "Settings"),
            SystemScreen::About => ("sys:about", "About"),
            SystemScreen::Calc => ("sys:calc", "Calculator"),
            SystemScreen::Clock => ("sys:clock", "Clock"),
            SystemScreen::Files => ("sys:files", "Files"),
            SystemScreen::Camera => ("sys:camera", "Camera"),
            SystemScreen::Gallery => ("sys:gallery", "Gallery"),
            SystemScreen::Notes => ("sys:notes", "Notes"),
            SystemScreen::Phone => ("sys:phone", "Phone"),
            SystemScreen::Messages => ("sys:messages", "Messages"),
            SystemScreen::Browser => ("sys:browser", "Browser"),
            SystemScreen::None => return,
        };
        let thumb = self
            .vm
            .framebuffer()
            .map(|fb| fb.capture_thumbnail(72, 148));
        self.apps.upsert_recent(id, title, thumb);
    }

    pub fn open_settings(&mut self) {
        self.apps.settings_page = SettingsPage::Root;
        self.apps.settings_scroll = 0.0;
        self.enter_system_screen(SystemScreen::Settings, "Settings", "sys:settings");
    }

    pub fn open_about(&mut self) {
        self.enter_system_screen(SystemScreen::About, "About", "sys:about");
    }

    pub fn open_calc(&mut self) {
        self.enter_system_screen(SystemScreen::Calc, "Calculator", "sys:calc");
    }

    pub fn open_clock(&mut self) {
        self.enter_system_screen(SystemScreen::Clock, "Clock", "sys:clock");
    }

    pub fn open_files(&mut self) {
        self.apps.files_scroll = 0.0;
        self.enter_system_screen(SystemScreen::Files, "Files", "sys:files");
    }

    pub fn open_camera(&mut self) {
        if self.webcam_enabled && self.webcam.is_none() {
            self.webcam = Some(webcam::WebcamCapture::start());
        }
        self.enter_system_screen(SystemScreen::Camera, "Camera", "sys:camera");
    }

    pub fn open_gallery(&mut self) {
        if let Some(dir) = self.instance_dir.clone() {
            self.apps.refresh_gallery(&dir);
        }
        self.apps.gallery_selected = None;
        self.apps.gallery_preview = None;
        self.enter_system_screen(SystemScreen::Gallery, "Gallery", "sys:gallery");
    }

    pub fn open_notes(&mut self) {
        self.apps.note_editing = None;
        self.enter_system_screen(SystemScreen::Notes, "Notes", "sys:notes");
    }

    pub fn open_phone(&mut self) {
        self.enter_system_screen(SystemScreen::Phone, "Phone", "sys:phone");
    }

    pub fn open_messages(&mut self) {
        self.enter_system_screen(SystemScreen::Messages, "Messages", "sys:messages");
    }

    pub fn open_browser(&mut self) {
        self.apps.browser_editing = false;
        self.enter_system_screen(SystemScreen::Browser, "Browser", "sys:browser");
    }

    pub fn open_target_id(&mut self, id: &str) {
        match id {
            "sys:settings" => self.open_settings(),
            "sys:about" => self.open_about(),
            "sys:calc" => self.open_calc(),
            "sys:clock" => self.open_clock(),
            "sys:files" => self.open_files(),
            "sys:camera" => self.open_camera(),
            "sys:gallery" => self.open_gallery(),
            "sys:notes" => self.open_notes(),
            "sys:phone" => self.open_phone(),
            "sys:messages" => self.open_messages(),
            "sys:browser" => self.open_browser(),
            other if other.starts_with("apk:") => {
                let pkg = &other[4..];
                let _ = self.launch_package(pkg);
            }
            _ => {}
        }
    }

    pub fn toggle_power_lock(&mut self) {
        self.locked = !self.locked;
        if self.locked {
            self.webcam = None;
        }
        self.quick_settings = false;
        self.shade.stage = ShadeStage::Closed;
        self.apps.drawer_open = false;
        self.apps.context_menu = None;
    }

    pub fn volume_up(&mut self) {
        self.volume_level = (self.volume_level + 1).min(15);
        self.volume_hud_at = Some(Instant::now());
        self.chime(660.0, 35);
    }

    pub fn volume_down(&mut self) {
        self.volume_level = self.volume_level.saturating_sub(1);
        self.volume_hud_at = Some(Instant::now());
        self.chime(440.0, 35);
    }

    pub fn take_camera_shutter_saved(&mut self) -> Option<u32> {
        let elapsed = self.cam_shutter_flash?.elapsed().as_secs_f32();
        if elapsed < 0.08 {
            Some(self.cam_photo_count)
        } else {
            None
        }
    }

    /// Returns a clean PNG of the live webcam frame (mirrored if Front) when
    /// active, or falls back to the rendered simulator screen.
    pub fn capture_photo_png(&mut self) -> Result<Vec<u8>> {
        if let Some(frame) = self.webcam.as_ref().and_then(|wc| wc.latest_frame()) {
            let mut fb = gfx::Framebuffer::new(frame.width, frame.height, 0xFF00_0000);
            fb.blit_cover_rounded(
                &frame.pixels,
                frame.width,
                frame.height,
                0.0,
                0.0,
                frame.width as f32,
                frame.height as f32,
                0.0,
                self.cam_front,
                [1.0, 1.15, 2.0][self.cam_zoom_idx.min(2) as usize],
            );
            return fb
                .encode_png()
                .map_err(|e| EngineError::Message(format!("png encode: {e}")));
        }
        self.screenshot_png()
    }

    pub fn toggle_quick_settings(&mut self) {
        if self.shade.stage == ShadeStage::Closed {
            self.shade.stage = ShadeStage::QuickSettings;
            self.quick_settings = true;
            self.anim.shade_slide = Some(Transition::start(220, self.sensors.slow_animations));
        } else {
            self.shade.stage = ShadeStage::Closed;
            self.quick_settings = false;
        }
    }

    pub fn open_notifications_shade(&mut self) {
        self.shade.stage = ShadeStage::Notifications;
        self.quick_settings = true;
        self.anim.shade_slide = Some(Transition::start(200, self.sensors.slow_animations));
    }

    pub fn has_active_toast(&self) -> bool {
        let toast_active = matches!(&self.toast, Some((_, at)) if at.elapsed().as_secs_f32() < 2.2);
        let vol_active =
            matches!(&self.volume_hud_at, Some(at) if at.elapsed().as_secs_f32() < 2.0);
        let flash_active =
            matches!(&self.cam_shutter_flash, Some(at) if at.elapsed().as_secs_f32() < 0.25);
        let tap_active =
            matches!(&self.sensors.last_tap, Some((_, _, at)) if at.elapsed().as_secs_f32() < 0.45);
        let bio_active =
            matches!(&self.sensors.bio_feedback, Some((_, at)) if at.elapsed().as_secs_f32() < 1.0);
        toast_active
            || vol_active
            || flash_active
            || tap_active
            || bio_active
            || self.shade.has_active_heads_up()
            || self.anim.is_animating()
            || self.apps.has_live_tick()
            || self.system_screen == SystemScreen::Clock
    }

    /// True when a high-frequency (60 Hz) redraw is needed (animations/stopwatch).
    pub fn needs_animation_tick(&self) -> bool {
        self.anim.is_animating() || self.apps.has_live_tick()
    }

    /// True when wall-clock minute rolled over since last draw.
    pub fn minute_changed(&mut self) -> bool {
        let m = LocalClock::now().minute;
        if m != self.last_minute {
            self.last_minute = m;
            true
        } else {
            false
        }
    }

    /// Poll `<instance_dir>/inbox/` for live CLI commands (`nyctl push`, `openurl`, `reload`).
    pub fn poll_inbox(&mut self) -> bool {
        let Some(dir) = self.instance_dir.clone() else {
            return false;
        };
        let inbox = dir.join("inbox");
        let mut changed = false;

        let notif_file = inbox.join("notifications.queue");
        if let Ok(text) = std::fs::read_to_string(&notif_file) {
            let _ = std::fs::remove_file(&notif_file);
            for line in text.lines() {
                let parts: Vec<&str> = line.splitn(3, '|').collect();
                if parts.len() == 3 {
                    self.push_notification(parts[0], parts[1], parts[2]);
                    changed = true;
                }
            }
        }
        let url_file = inbox.join("openurl.queue");
        if let Ok(text) = std::fs::read_to_string(&url_file) {
            let _ = std::fs::remove_file(&url_file);
            if let Some(last) = text.lines().last() {
                if !last.trim().is_empty() {
                    self.open_url(last.trim());
                    changed = true;
                }
            }
        }
        let reload_flag = inbox.join("reload_state.flag");
        if reload_flag.exists() {
            let _ = std::fs::remove_file(&reload_flag);
            let (d, v) = self.sensors.load_from(&dir.join("state.conf"));
            if let Some(dm) = d {
                self.dark_mode = dm;
            }
            if let Some(vl) = v {
                self.volume_level = vl;
            }
            changed = true;
        }
        changed
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub fn activity_class(&self) -> Option<&str> {
        self.activity_class.as_deref()
    }

    pub fn recents(&self) -> &[String] {
        &self.recents
    }

    pub fn installed(&self) -> &[InstalledApp] {
        &self.installed
    }

    pub fn native_libs(&self) -> &[LoadedNativeLib] {
        &self.native_libs
    }

    pub fn installed_packages(&self) -> Vec<String> {
        self.installed
            .iter()
            .map(|a| a.info.package.clone())
            .collect()
    }

    pub fn add_installed(&mut self, app: InstalledApp) {
        self.installed
            .retain(|a| a.info.package != app.info.package);
        let decoded = apk::ApkArchive::parse(&app.apk_bytes)
            .ok()
            .and_then(|archive| {
                let icon_path = archive.info.application_icon.clone()?;
                let bytes = archive.read_entry(&icon_path).ok().flatten()?;
                gfx::decode_png(&bytes)
            });
        self.icons.insert(app.info.package.clone(), decoded);
        self.installed.push(app);
    }

    pub fn uninstall_package(&mut self, pkg: &str) {
        self.installed.retain(|a| a.info.package != pkg);
        self.icons.remove(pkg);
        self.apps
            .recent_cards
            .retain(|c| c.id != format!("apk:{pkg}"));
        if let Some(dir) = &self.instance_dir {
            let apps_dir = dir.join("apps");
            if let Ok(rd) = std::fs::read_dir(apps_dir) {
                for entry in rd.flatten() {
                    if let Ok(bytes) = std::fs::read(entry.path()) {
                        if let Ok(arc) = apk::ApkArchive::parse(&bytes) {
                            if arc.info.package == pkg {
                                let _ = std::fs::remove_file(entry.path());
                            }
                        }
                    }
                }
            }
        }
        self.show_toast(format!("Uninstalled {pkg}"));
    }

    pub fn current_activity(&self) -> Option<&str> {
        self.activity_class.as_deref()
    }

    pub fn launch_package(&mut self, package: &str) -> Result<String> {
        let bytes = self
            .installed
            .iter()
            .find(|a| a.info.package == package)
            .map(|a| a.apk_bytes.clone())
            .ok_or_else(|| EngineError::Message(format!("package not installed: {package}")))?;
        self.launch_apk(bytes)
    }

    pub fn screenshot_png(&mut self) -> Result<Vec<u8>> {
        self.draw_frame()?;
        let fb = self
            .vm
            .framebuffer()
            .ok_or_else(|| EngineError::Message("no framebuffer after draw".into()))?;
        fb.encode_png()
            .map_err(|e| EngineError::Message(format!("png encode: {e}")))
    }

    pub fn launch_apk(&mut self, apk_bytes: Vec<u8>) -> Result<String> {
        let archive = apk::ApkArchive::parse(&apk_bytes)?;
        self.native_libs = load_apk_native_libs(&apk_bytes)?;
        self.vm.load_native_libs_from_apk(&apk_bytes);
        for lib in &self.native_libs {
            if let Err(e) = self.vm.call_jni_on_load(&lib.name, 0x1234, 0) {
                eprintln!("[ndk] JNI_OnLoad for {} not invoked: {e}", lib.name);
            }
        }
        let activity_name = archive
            .info
            .launchable_activity
            .clone()
            .ok_or_else(|| EngineError::Message("APK has no launchable activity".to_owned()))?;
        let activity_class = if activity_name.starts_with('L') {
            activity_name.clone()
        } else {
            format!("L{};", activity_name.replace('.', "/"))
        };
        for dex_name in archive.info.dex_files.clone() {
            let Some(bytes) = archive.read_entry(&dex_name)? else {
                return Err(EngineError::Message(format!("missing entry {dex_name}")));
            };
            self.vm.add_dex(dex::DexFile::parse(&bytes)?);
        }
        self.vm.set_apk_archive(archive);

        let act = self.vm.instantiate(&activity_class)?;
        let act_ref = match act {
            vm::Value::Ref(r) => r,
            _ => {
                return Err(EngineError::Message(
                    "activity instantiate failed".to_owned(),
                ))
            }
        };
        let act_handle = self.vm.pin_root(act_ref);
        let init_res = (|| -> Result<()> {
            let a = vm::Value::Ref(self.vm.get_root(act_handle));
            self.vm.call_virtual(a, "<init>", "()V", &[a])?;
            let a = vm::Value::Ref(self.vm.get_root(act_handle));
            self.vm.call_virtual(
                a,
                "onCreate",
                "(Landroid/os/Bundle;)V",
                &[a, vm::Value::Ref(0)],
            )?;
            let a = vm::Value::Ref(self.vm.get_root(act_handle));
            self.vm.call_virtual(a, "onResume", "()V", &[a])?;
            Ok(())
        })();
        if let Err(e) = init_res {
            self.vm.unpin_root(act_handle);
            return Err(e);
        }

        if let Some(prev) = self.activity_handle.replace(act_handle) {
            self.vm.unpin_root(prev);
        }
        self.activity_class = Some(activity_class);
        self.launcher_mode = false;
        self.show_recents = false;
        self.system_screen = SystemScreen::None;
        self.apps.drawer_open = false;
        self.anim.app_enter = Some(Transition::start(220, self.sensors.slow_animations));
        if !self.recents.contains(&activity_name) {
            self.recents.push(activity_name.clone());
        }
        self.apps
            .upsert_recent(&format!("apk:{activity_name}"), &activity_name, None);
        Ok(activity_name)
    }

    // -----------------------------------------------------------------------
    // Input APIs (Keyboard, Scroll, Long-Press, Pinch, Clipboard, Back Peek)
    // -----------------------------------------------------------------------

    pub fn text_input(&mut self, ch: char) {
        if self.locked {
            return;
        }
        if self.system_screen == SystemScreen::Notes && self.apps.note_editing.is_some() {
            if self.apps.note_draft.len() < 400 {
                self.apps.note_draft.push(ch);
            }
        } else if self.system_screen == SystemScreen::Messages {
            if self.apps.msg_draft.len() < 120 {
                self.apps.msg_draft.push(ch);
            }
        } else if self.system_screen == SystemScreen::Browser && self.apps.browser_editing {
            if self.apps.browser_url.len() < 120 {
                self.apps.browser_url.push(ch);
            }
        } else if self.system_screen == SystemScreen::Calc {
            if ch.is_ascii_digit() || matches!(ch, '+' | '-' | '*' | '/' | '.' | '%') {
                if self.calc_expr == "0" && ch.is_ascii_digit() {
                    self.calc_expr = ch.to_string();
                } else if self.calc_expr.len() < 18 {
                    self.calc_expr.push(ch);
                }
            }
        } else if self.system_screen == SystemScreen::Phone {
            if (ch.is_ascii_digit() || ch == '*' || ch == '#' || ch == '+')
                && self.apps.dial_number.len() < 18
            {
                self.apps.dial_number.push(ch);
            }
        } else if (self.launcher_mode || self.apps.drawer_open)
            && (self.apps.search_active || self.apps.drawer_open)
            && self.apps.search_query.len() < 40
        {
            self.apps.search_query.push(ch);
        }
    }

    pub fn backspace(&mut self) {
        if self.system_screen == SystemScreen::Notes && self.apps.note_editing.is_some() {
            self.apps.note_draft.pop();
        } else if self.system_screen == SystemScreen::Messages {
            self.apps.msg_draft.pop();
        } else if self.system_screen == SystemScreen::Browser && self.apps.browser_editing {
            self.apps.browser_url.pop();
        } else if self.system_screen == SystemScreen::Calc {
            self.calc_expr.pop();
            if self.calc_expr.is_empty() {
                self.calc_expr = "0".to_owned();
            }
        } else if self.system_screen == SystemScreen::Phone {
            self.apps.dial_number.pop();
        } else if self.apps.search_active || self.apps.drawer_open {
            self.apps.search_query.pop();
        }
    }

    pub fn submit_enter(&mut self) {
        if self.system_screen == SystemScreen::Calc {
            let expr = self.calc_expr.clone();
            let res = eval_math_expr(&expr);
            self.apps.calc_history.push(format!("{expr} = {res}"));
            if self.apps.calc_history.len() > 6 {
                self.apps.calc_history.remove(0);
            }
            self.calc_expr = res;
        } else if self.system_screen == SystemScreen::Messages {
            self.send_message();
        } else if self.system_screen == SystemScreen::Browser && self.apps.browser_editing {
            self.apps.browser_editing = false;
            self.show_toast("Loaded page");
        } else if self.system_screen == SystemScreen::Notes && self.apps.note_editing.is_some() {
            self.apps.note_draft.push('\n');
        } else if self.apps.search_active && self.apps.search_query.starts_with('=') {
            let res = eval_math_expr(&self.apps.search_query[1..]);
            self.show_toast(format!("= {res}"));
        }
    }

    pub fn send_message(&mut self) {
        let txt = self.apps.msg_draft.trim().to_owned();
        if txt.is_empty() {
            return;
        }
        let now = LocalClock::now().hh_mm();
        self.apps.messages.push(app_state::ChatMessage {
            from_me: true,
            text: txt.clone(),
            time: now.clone(),
        });
        self.apps.msg_draft.clear();
        self.chime(620.0, 60);
        // Simulate friendly reply notification
        self.apps.messages.push(app_state::ChatMessage {
            from_me: false,
            text: format!("Got it: \"{txt}\""),
            time: now,
        });
    }

    pub fn scroll(&mut self, delta_y: f32) {
        if self.apps.drawer_open {
            self.apps.drawer_scroll = (self.apps.drawer_scroll - delta_y * 28.0).clamp(0.0, 420.0);
        } else if self.system_screen == SystemScreen::Settings {
            self.apps.settings_scroll =
                (self.apps.settings_scroll - delta_y * 24.0).clamp(0.0, 180.0);
        } else if self.system_screen == SystemScreen::Files {
            self.apps.files_scroll = (self.apps.files_scroll - delta_y * 24.0).clamp(0.0, 260.0);
        }
    }

    pub fn pinch(&mut self, scale_delta: f32) {
        if self.system_screen == SystemScreen::Gallery && self.apps.gallery_selected.is_some() {
            self.apps.gallery_zoom = (self.apps.gallery_zoom + scale_delta).clamp(0.5, 3.0);
        } else if self.system_screen == SystemScreen::Camera {
            if scale_delta > 0.08 {
                self.cam_zoom_idx = (self.cam_zoom_idx + 1).min(2);
            } else if scale_delta < -0.08 {
                self.cam_zoom_idx = self.cam_zoom_idx.saturating_sub(1);
            }
        }
    }

    pub fn paste_clipboard(&mut self, text: &str) {
        self.apps.clipboard = text.to_owned();
        for ch in text.chars() {
            if ch != '\r' && ch != '\n' {
                self.text_input(ch);
            }
        }
        self.show_toast("Pasted");
    }

    pub fn copy_clipboard(&self) -> String {
        if self.system_screen == SystemScreen::Calc {
            self.calc_expr.clone()
        } else if self.system_screen == SystemScreen::Notes && self.apps.note_editing.is_some() {
            self.apps.note_draft.clone()
        } else if self.system_screen == SystemScreen::Browser {
            self.apps.browser_url.clone()
        } else {
            self.apps.clipboard.clone()
        }
    }

    pub fn set_back_peek(&mut self, amount: f32, from_left: bool) {
        self.anim.back_peek = amount.clamp(0.0, 1.0);
        self.anim.back_from_left = from_left;
    }

    pub fn long_press(&mut self, x: f32, y: f32) {
        if self.locked || !self.launcher_mode || self.show_recents {
            return;
        }
        if let Some(idx) = self.launcher_hit(x, y) {
            let app = &self.installed[idx];
            let lbl = app
                .info
                .application_label
                .clone()
                .unwrap_or_else(|| app.info.package.clone());
            self.apps.context_menu = Some(ContextMenu {
                app_label: lbl,
                target_id: format!("apk:{}", app.info.package),
                x,
                y,
                is_apk: true,
            });
            return;
        }
        // Check built-in icon grid
        let (w, h) = (self.width as f32, self.height as f32);
        let g_cols: usize = if w > h { 4 } else { LAUNCHER_COLS as usize };
        let grid_top = if w > h { 98.0 } else { 116.0 };
        if self.installed.is_empty() && y >= grid_top && y < grid_top + 290.0 {
            let col = (x / (w / g_cols as f32).max(1.0)) as usize;
            let row = ((y - grid_top) / 96.0) as usize;
            let items: [(&str, &str); 7] = [
                ("Clock", "sys:clock"),
                ("Calc", "sys:calc"),
                ("Notes", "sys:notes"),
                ("Gallery", "sys:gallery"),
                ("Phone", "sys:phone"),
                ("Messages", "sys:messages"),
                ("Browser", "sys:browser"),
            ];
            if let Some(&(lbl, id)) = items.get(row * g_cols + col) {
                self.apps.context_menu = Some(ContextMenu {
                    app_label: lbl.to_owned(),
                    target_id: id.to_owned(),
                    x,
                    y,
                    is_apk: false,
                });
            }
        }
    }

    // -----------------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------------

    pub fn draw_frame(&mut self) -> Result<&gfx::Framebuffer> {
        self.anim.tick_cleanup();
        let clock = LocalClock::now();

        if self.locked {
            self.draw_lock_screen(&clock);
        } else {
            match self.system_screen {
                SystemScreen::Settings => self.draw_settings_frame(&clock),
                SystemScreen::About => self.draw_about_frame(&clock),
                SystemScreen::Calc => self.draw_calc_frame(&clock),
                SystemScreen::Clock => self.draw_clock_frame(&clock),
                SystemScreen::Files => self.draw_files_frame(&clock),
                SystemScreen::Camera => self.draw_camera_frame(&clock),
                SystemScreen::Gallery => self.draw_gallery_frame(&clock),
                SystemScreen::Notes => self.draw_notes_frame(&clock),
                SystemScreen::Phone => self.draw_phone_frame(&clock),
                SystemScreen::Messages => self.draw_messages_frame(&clock),
                SystemScreen::Browser => self.draw_browser_frame(&clock),
                SystemScreen::None => {
                    if self.launcher_mode {
                        self.draw_launcher_frame(&clock);
                    } else {
                        self.draw_activity_frame(&clock)?;
                    }
                }
            }
            if self.apps.drawer_open {
                let p = self.anim.drawer_progress();
                let (w, h) = (self.width as f32, self.height as f32);
                let dark = self.dark_mode;
                if let Some(fb) = self.vm.framebuffer_mut() {
                    draw_app_drawer(fb, w, h, dark, &self.apps, &self.installed, p);
                }
            }
            if self.quick_settings || self.shade.stage != ShadeStage::Closed {
                if self.shade.stage == ShadeStage::Closed {
                    self.shade.stage = ShadeStage::QuickSettings;
                }
                let t = self.anim.shade_progress();
                let (w, h) = (self.width as f32, self.height as f32);
                let dark = self.dark_mode;
                if let Some(fb) = self.vm.framebuffer_mut() {
                    draw_shade_overlay(
                        fb,
                        w,
                        h,
                        dark,
                        self.qs_wifi,
                        self.qs_bt,
                        self.qs_airplane,
                        &self.sensors,
                        &self.shade,
                        &clock,
                        t,
                    );
                }
            } else if self.shade.has_active_heads_up() {
                let w = self.width as f32;
                let dark = self.dark_mode;
                if let Some(fb) = self.vm.framebuffer_mut() {
                    draw_heads_up(fb, w, dark, &self.shade);
                }
            }
            if self.apps.context_menu.is_some() {
                let (w, h) = (self.width as f32, self.height as f32);
                let dark = self.dark_mode;
                if let Some(fb) = self.vm.framebuffer_mut() {
                    draw_context_menu(fb, w, h, dark, &self.apps);
                }
            }
        }

        // Predictive back chevron indicator
        if self.anim.back_peek > 0.02 {
            let (w, h) = (self.width as f32, self.height as f32);
            let p = self.anim.back_peek;
            let from_left = self.anim.back_from_left;
            if let Some(fb) = self.vm.framebuffer_mut() {
                let cx = if from_left {
                    20.0 + p * 26.0
                } else {
                    w - 20.0 - p * 26.0
                };
                let cy = h * 0.5;
                fb.fill_round_rect_alpha(cx - 14.0, cy - 26.0, 28.0, 52.0, 14.0, 0xCC111318);
                let dir = if from_left { -1.0 } else { 1.0 };
                fb.draw_line(
                    cx - dir * 4.0,
                    cy - 7.0,
                    cx + dir * 4.0,
                    cy,
                    2.2,
                    0xFFFFFFFF,
                );
                fb.draw_line(
                    cx + dir * 4.0,
                    cy,
                    cx - dir * 4.0,
                    cy + 7.0,
                    2.2,
                    0xFFFFFFFF,
                );
            }
        }

        self.draw_volume_hud();
        self.draw_toast_overlay();
        {
            let (w, h) = (self.width as f32, self.height as f32);
            let screen = self.system_screen;
            if let Some(fb) = self.vm.framebuffer_mut() {
                draw_debug_overlays(fb, w, h, &self.sensors, screen);
                fb.apply_brightness(self.sensors.brightness);
            }
        }

        // Save one downscaled thumbnail after first frame of a newly opened system app.
        if let Some((id, title)) = self.pending_thumb_capture.take() {
            if let Some(fb) = self.vm.framebuffer() {
                let thumb = fb.capture_thumbnail(72, 148);
                self.apps.upsert_recent(&id, &title, Some(thumb));
            }
        }

        Ok(self.vm.framebuffer().expect("frame drawn"))
    }

    fn draw_lock_screen(&mut self, clock: &LocalClock) {
        let dark = self.dark_mode;
        let (w, h) = (self.width as f32, self.height as f32);
        let aod = self.sensors.aod_enabled;
        let fg = if dark || aod { 0xFFFFFFFF } else { 0xFF0F172A };
        let fg_muted = if dark || aod { 0xCCFFFFFF } else { 0xAA0F172A };
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, 0xFF080A12);
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };
        if aod {
            fb.clear(0xFF05060A);
        } else {
            fb.fill_aurora_wallpaper_preset(dark, self.sensors.wallpaper_id);
        }
        draw_status_bar_ex(
            fb,
            w,
            true,
            dark || aod,
            &self.device_name,
            &self.sensors,
            clock,
        );

        let time_str = self
            .sensors
            .override_time
            .clone()
            .unwrap_or_else(|| clock.hh_mm());
        let t_sz = if w > h { 54.0 } else { 80.0 };
        let tw = fb.measure_text(&time_str, t_sz);
        fb.draw_text(&time_str, (w - tw) * 0.5, h * 0.30, t_sz, fg);
        let dt = format!(
            "{} · {}°C {}",
            clock.short_date(),
            self.sensors.weather_c,
            self.sensors.gps_label
        );
        let dw = fb.measure_text(&dt, 13.5);
        fb.draw_text(&dt, (w - dw) * 0.5, h * 0.30 + 30.0, 13.5, fg_muted);

        // Lock screen notification preview pill
        if !self.shade.items.is_empty() && !aod {
            let n = &self.shade.items[0];
            fb.fill_round_rect_alpha(
                24.0,
                h * 0.48,
                w - 48.0,
                50.0,
                18.0,
                if dark { 0x44181C26 } else { 0x66FFFFFF },
            );
            fb.draw_text(&n.title, 42.0, h * 0.48 + 21.0, 12.0, fg);
            fb.draw_text(&n.body, 42.0, h * 0.48 + 38.0, 10.5, fg_muted);
        }

        // Under-display fingerprint unlock ring (shows bio match/fail feedback!)
        let fpx = w * 0.5;
        let fpy = h - 92.0;
        let ring_col = match &self.sensors.bio_feedback {
            Some((ok, at)) if at.elapsed().as_secs_f32() < 1.0 => {
                if *ok {
                    0xFF22C55E
                } else {
                    0xFFEF4444
                }
            }
            _ => {
                if dark || aod {
                    0x88FFFFFF
                } else {
                    0x660F172A
                }
            }
        };
        fb.fill_circle(
            fpx,
            fpy,
            29.0,
            if dark || aod { 0x33FFFFFF } else { 0x440F172A },
        );
        fb.stroke_circle(fpx, fpy, 29.0, 1.8, ring_col);
        fb.stroke_circle(fpx, fpy, 15.0, 1.6, fg);
        fb.stroke_circle(fpx, fpy, 9.0, 1.4, fg_muted);
        fb.fill_circle(fpx, fpy, 3.0, fg);

        let hint = "Swipe up or tap fingerprint to unlock";
        let hw = fb.measure_text(hint, 11.5);
        fb.draw_text(hint, (w - hw) * 0.5, h - 38.0, 11.5, fg_muted);
        fb.fill_round_rect_alpha(w * 0.5 - 48.0, h - 10.0, 96.0, 4.0, 2.0, fg_muted);
    }

    fn draw_volume_hud(&mut self) {
        let active = matches!(&self.volume_hud_at, Some(at) if at.elapsed().as_secs_f32() < 2.0);
        if !active {
            self.volume_hud_at = None;
            return;
        }
        let vol = self.volume_level as f32 / 15.0;
        let (w, h) = (self.width as f32, self.height as f32);
        let dark = self.dark_mode;
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };
        let px = w - 54.0;
        let py = (h - 190.0) * 0.5;
        fb.fill_round_rect_alpha(
            px,
            py,
            40.0,
            190.0,
            20.0,
            if dark { 0xEE181C26 } else { 0xEEF1F5F9 },
        );
        fb.stroke_round_rect(
            px,
            py,
            40.0,
            190.0,
            20.0,
            1.0,
            if dark { 0x33FFFFFF } else { 0x22000000 },
        );
        let tx = px + 14.0;
        let ty = py + 16.0;
        let th = 122.0;
        fb.fill_round_rect(
            tx,
            ty,
            12.0,
            th,
            6.0,
            if dark { 0xFF2D3548 } else { 0xFFCBD5E1 },
        );
        let fh = (th * vol).max(8.0);
        fb.fill_round_rect(tx, ty + th - fh, 12.0, fh, 6.0, 0xFF6366F1);
        let pct = format!("{}", self.volume_level);
        let pw = fb.measure_text(&pct, 12.0);
        fb.draw_text(
            &pct,
            px + (40.0 - pw) * 0.5,
            py + 166.0,
            12.0,
            if dark { 0xFFFFFFFF } else { 0xFF0F172A },
        );
    }

    fn draw_toast_overlay(&mut self) {
        let active = match &self.toast {
            Some((msg, at)) if at.elapsed().as_secs_f32() < 2.2 => Some(msg.clone()),
            _ => None,
        };
        if active.is_none() {
            self.toast = None;
            return;
        }
        let msg = active.unwrap();
        let w = self.width as f32;
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };
        // Avoid overlapping both bottom controls (shutter/fingerprint) and Camera top pills.
        let tw = fb.measure_text(&msg, 11.5);
        let pw = (tw + 26.0).min(w - 28.0);
        let px = (w - pw) * 0.5;
        let py = if self.system_screen == SystemScreen::Camera {
            STATUS_BAR_H + 56.0
        } else {
            STATUS_BAR_H + 10.0
        };
        fb.fill_round_rect_alpha(px, py, pw, 26.0, 13.0, 0xE611_1318);
        fb.stroke_round_rect(px, py, pw, 26.0, 13.0, 0.8, 0x33FFFFFF);
        fb.draw_text(&msg, (w - tw) * 0.5, py + 17.0, 11.5, 0xFFFF_FFFF);
    }

    fn draw_camera_frame(&mut self, clock: &LocalClock) {
        let (w, h) = (self.width as f32, self.height as f32);
        let front = self.cam_front;
        let flash = self.cam_flash;
        let zoom_idx = self.cam_zoom_idx;
        let mode_idx = self.cam_mode_idx;
        let grid_on = self.apps.cam_grid;
        let timer_s = self.apps.cam_timer_s;
        let rec = self.apps.cam_recording;
        let shutter_flash =
            matches!(&self.cam_shutter_flash, Some(at) if at.elapsed().as_secs_f32() < 0.16);
        let lens_label = if front { "Front" } else { "Rear" };

        let live_frame = self.webcam.as_ref().and_then(|wc| wc.latest_frame());
        let cam_status = match &self.webcam {
            Some(wc) if live_frame.is_some() => "LIVE",
            Some(wc) if wc.last_error().is_some() => "FALLBACK",
            Some(_) => "OPENING...",
            None => "SIM",
        };
        let cam_err = self.webcam.as_ref().and_then(|wc| wc.last_error());
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, 0xFF090B10);
        if let Some(fb) = self.vm.framebuffer_mut() {
            let vf_top = STATUS_BAR_H + 46.0;
            let vf_bot = h - 146.0;
            let vf_h = (vf_bot - vf_top).max(120.0);
            let zscale = [0.78f32, 1.0, 1.38][zoom_idx.min(2) as usize];
            if let Some(ref frame) = live_frame {
                fb.blit_cover_rounded(
                    &frame.pixels,
                    frame.width,
                    frame.height,
                    10.0,
                    vf_top,
                    w - 20.0,
                    vf_h,
                    22.0,
                    front,
                    [1.0, 1.15, 2.0][zoom_idx.min(2) as usize],
                );
            } else {
                fb.fill_round_rect(
                    10.0,
                    vf_top,
                    w - 20.0,
                    vf_h,
                    22.0,
                    if front { 0xFF1F2937 } else { 0xFF0F2A38 },
                );
                fb.fill_circle(
                    w * 0.5,
                    vf_top + vf_h * 0.46,
                    vf_h * 0.25 * zscale,
                    if front { 0x33F472B6 } else { 0x4438BDF8 },
                );
                fb.fill_circle(
                    w * 0.36,
                    vf_top + vf_h * 0.62,
                    vf_h * 0.18 * zscale,
                    if front { 0x33818CF8 } else { 0x4410B981 },
                );
                if let Some(err) = cam_err {
                    fb.draw_text(&err, 22.0, vf_top + 44.0, 10.0, 0xFFFCA5A5);
                }
            }
            if grid_on {
                let x1 = 10.0 + (w - 20.0) / 3.0;
                let x2 = 10.0 + (w - 20.0) * 2.0 / 3.0;
                let y1 = vf_top + vf_h / 3.0;
                let y2 = vf_top + vf_h * 2.0 / 3.0;
                fb.fill_rect(x1, vf_top, x1 + 1.0, vf_bot, 0x26FFFFFF);
                fb.fill_rect(x2, vf_top, x2 + 1.0, vf_bot, 0x26FFFFFF);
                fb.fill_rect(10.0, y1, w - 10.0, y1 + 1.0, 0x26FFFFFF);
                fb.fill_rect(10.0, y2, w - 10.0, y2 + 1.0, 0x26FFFFFF);
            }
            fb.stroke_circle(w * 0.5, vf_top + vf_h * 0.5, 22.0, 1.4, 0xAAFFFFFF);
            fb.draw_text(
                &format!(
                    "Pixel Camera · {lens_label} · {} · {cam_status}",
                    ["0.5x", "1x", "2x"][zoom_idx as usize]
                ),
                22.0,
                vf_top + 24.0,
                11.0,
                0xDDFFFFFF,
            );
            if rec {
                fb.fill_circle(w - 64.0, vf_top + 20.0, 5.0, 0xFFEF4444);
                fb.draw_text("REC", w - 54.0, vf_top + 24.0, 11.0, 0xFFEF4444);
            }
            // Top bar: Flash | Grid | Timer
            let fl = if flash { "Flash ON" } else { "Flash OFF" };
            fb.fill_round_rect(
                14.0,
                STATUS_BAR_H + 10.0,
                82.0,
                26.0,
                13.0,
                if flash { 0xFFF59E0B } else { 0xFF1E2430 },
            );
            fb.draw_text(
                fl,
                24.0,
                STATUS_BAR_H + 27.0,
                10.5,
                if flash { 0xFF111318 } else { 0xFFFFFFFF },
            );
            fb.fill_round_rect(
                104.0,
                STATUS_BAR_H + 10.0,
                62.0,
                26.0,
                13.0,
                if grid_on { 0xFF334155 } else { 0xFF1E2430 },
            );
            fb.draw_text("Grid", 122.0, STATUS_BAR_H + 27.0, 10.5, 0xFFFFFFFF);
            let tl = if timer_s == 0 {
                "Timer"
            } else {
                &format!("{}s", timer_s)
            };
            fb.fill_round_rect(
                174.0,
                STATUS_BAR_H + 10.0,
                62.0,
                26.0,
                13.0,
                if timer_s > 0 { 0xFF6366F1 } else { 0xFF1E2430 },
            );
            fb.draw_text(tl, 190.0, STATUS_BAR_H + 27.0, 10.5, 0xFFFFFFFF);

            // Zoom pills
            let z_w = 128.0;
            let zx = (w - z_w) * 0.5;
            let zy = vf_bot - 40.0;
            fb.fill_round_rect_alpha(zx, zy, z_w, 28.0, 14.0, 0x99000000);
            for (i, zlbl) in ["0.5x", "1x", "2x"].iter().enumerate() {
                let bx = zx + 4.0 + i as f32 * 40.0;
                if i as u8 == zoom_idx {
                    fb.fill_circle(bx + 20.0, zy + 14.0, 12.0, 0xFF334155);
                }
                let tw = fb.measure_text(zlbl, 10.5);
                fb.draw_text(
                    zlbl,
                    bx + 20.0 - tw * 0.5,
                    zy + 18.0,
                    10.5,
                    if i as u8 == zoom_idx {
                        0xFFFBBF24
                    } else {
                        0xFFFFFFFF
                    },
                );
            }
            for (i, m) in ["Portrait", "Photo", "Video"].iter().enumerate() {
                let mx = w * (0.25 + i as f32 * 0.25);
                let mw = fb.measure_text(m, 12.0);
                fb.draw_text(
                    m,
                    mx - mw * 0.5,
                    h - 122.0,
                    12.0,
                    if i as u8 == mode_idx {
                        0xFFFBBF24
                    } else {
                        0xAAFFFFFF
                    },
                );
            }
            let sy = h - 72.0;
            // Gallery shortcut circle (left)
            fb.fill_circle(58.0, sy, 20.0, 0xFF0284C7);
            draw_gallery_icon(fb, 58.0, sy, 0xFFFFFFFF);
            // Shutter button (center)
            fb.stroke_circle(w * 0.5, sy, 30.0, 3.0, 0xFFFFFFFF);
            fb.fill_circle(
                w * 0.5,
                sy,
                23.0,
                if mode_idx == 2 {
                    0xFFEF4444
                } else {
                    0xFFFFFFFF
                },
            );
            // Flip lens circle (right)
            fb.fill_circle(w - 58.0, sy, 20.0, 0xFF1F2937);
            fb.stroke_circle(w - 58.0, sy, 8.0, 1.8, 0xFFFFFFFF);
            if shutter_flash {
                fb.fill_rect(0.0, 0.0, w, h, 0xCCFFFFFF);
            }
        }
        self.draw_system_bars(clock);
    }

    fn draw_calc_frame(&mut self, clock: &LocalClock) {
        let (bg, btn_num, _, _, fg, muted) = palette(self.dark_mode);
        let btn_op = if self.dark_mode {
            0xFF312E81
        } else {
            0xFFE0E7FF
        };
        let expr = self.calc_expr.clone();
        let last_hist = self.apps.calc_history.last().cloned();
        let (w, h) = (self.width as f32, self.height as f32);
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            fb.draw_text("Calculator", 18.0, STATUS_BAR_H + 34.0, 20.0, fg);
            let disp_h = 110.0;
            let disp_y = STATUS_BAR_H + 52.0;
            fb.fill_round_rect(14.0, disp_y, w - 28.0, disp_h, 24.0, btn_num);
            if let Some(hist) = last_hist {
                let hw = fb.measure_text(&hist, 12.0);
                fb.draw_text(&hist, w - 28.0 - hw, disp_y + 30.0, 12.0, muted);
            }
            let ew = fb.measure_text(&expr, 40.0);
            fb.draw_text(&expr, w - 28.0 - ew, disp_y + 82.0, 40.0, fg);

            let keys: [&str; 16] = [
                "7", "8", "9", "/", "4", "5", "6", "*", "1", "2", "3", "-", "C", "0", "=", "+",
            ];
            let grid_y = disp_y + disp_h + 16.0;
            let grid_h = (h - NAV_BAR_H - 14.0 - grid_y).max(200.0);
            let gap = 10.0;
            let cw = (w - 28.0 - gap * 3.0) / 4.0;
            let ch = (grid_h - gap * 3.0) / 4.0;
            for (i, k) in keys.iter().enumerate() {
                let col = (i % 4) as f32;
                let row = (i / 4) as f32;
                let bx = 14.0 + col * (cw + gap);
                let by = grid_y + row * (ch + gap);
                let is_op = matches!(*k, "/" | "*" | "-" | "+" | "C");
                let is_eq = *k == "=";
                let bcol = if is_eq {
                    0xFF63_66F1
                } else if is_op {
                    btn_op
                } else {
                    btn_num
                };
                fb.fill_round_rect(bx, by, cw, ch, 22.0, bcol);
                let kw = fb.measure_text(k, 22.0);
                fb.draw_text(
                    k,
                    bx + (cw - kw) * 0.5,
                    by + ch * 0.5 + 8.0,
                    22.0,
                    if is_eq { 0xFFFFFFFF } else { fg },
                );
            }
        }
        self.draw_system_bars(clock);
    }

    fn draw_clock_frame(&mut self, clock: &LocalClock) {
        let (bg, _, _, _, _, _) = palette(self.dark_mode);
        let (w, h) = (self.width as f32, self.height as f32);
        let dark = self.dark_mode;
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            draw_clock_tabs(fb, w, h, dark, &self.apps, clock);
        }
        self.draw_system_bars(clock);
    }

    fn draw_gallery_frame(&mut self, clock: &LocalClock) {
        let (bg, _, _, _, _, _) = palette(self.dark_mode);
        let (w, h) = (self.width as f32, self.height as f32);
        let dark = self.dark_mode;
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            draw_gallery_app(fb, w, h, dark, &self.apps);
        }
        self.draw_system_bars(clock);
    }

    fn draw_notes_frame(&mut self, clock: &LocalClock) {
        let (bg, _, _, _, _, _) = palette(self.dark_mode);
        let (w, h) = (self.width as f32, self.height as f32);
        let dark = self.dark_mode;
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            draw_notes_app(fb, w, h, dark, &self.apps);
        }
        self.draw_system_bars(clock);
    }

    fn draw_phone_frame(&mut self, clock: &LocalClock) {
        let (bg, _, _, _, _, _) = palette(self.dark_mode);
        let (w, h) = (self.width as f32, self.height as f32);
        let dark = self.dark_mode;
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            draw_phone_app(fb, w, h, dark, &self.apps);
        }
        self.draw_system_bars(clock);
    }

    fn draw_messages_frame(&mut self, clock: &LocalClock) {
        let (bg, _, _, _, _, _) = palette(self.dark_mode);
        let (w, h) = (self.width as f32, self.height as f32);
        let dark = self.dark_mode;
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            draw_messages_app(fb, w, h, dark, &self.apps);
        }
        self.draw_system_bars(clock);
    }

    fn draw_browser_frame(&mut self, clock: &LocalClock) {
        let (bg, _, _, _, _, _) = palette(self.dark_mode);
        let (w, h) = (self.width as f32, self.height as f32);
        let dark = self.dark_mode;
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            draw_browser_app(fb, w, h, dark, &self.apps);
        }
        self.draw_system_bars(clock);
    }

    fn draw_files_frame(&mut self, clock: &LocalClock) {
        let (bg, card, border, _, fg, muted) = palette(self.dark_mode);
        let w = self.width as f32;
        let apps: Vec<(String, String)> = self
            .installed
            .iter()
            .map(|a| {
                (
                    a.info
                        .application_label
                        .clone()
                        .unwrap_or_else(|| a.info.package.clone()),
                    a.info.package.clone(),
                )
            })
            .collect();
        let shots = self.apps.gallery_entries.len();
        let notes = self.apps.notes.len();

        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            fb.draw_text("Files & Storage", 18.0, STATUS_BAR_H + 38.0, 24.0, fg);
            let y1 = STATUS_BAR_H + 58.0 - self.apps.files_scroll;
            fb.fill_round_rect(14.0, y1, w - 28.0, 118.0, 20.0, card);
            fb.stroke_round_rect(14.0, y1, w - 28.0, 118.0, 20.0, 1.0, border);
            fb.draw_text("Quick Folders", 28.0, y1 + 26.0, 13.0, fg);
            fb.draw_text(
                &format!("• Screenshots / Photos ({shots})"),
                28.0,
                y1 + 52.0,
                12.0,
                0xFF0EA5E9,
            );
            fb.draw_text(
                &format!("• Notes / Data ({notes})"),
                28.0,
                y1 + 76.0,
                12.0,
                0xFFEAB308,
            );
            fb.draw_text(
                &format!("• Installed APKs ({})", apps.len()),
                28.0,
                y1 + 100.0,
                12.0,
                0xFF10B981,
            );

            let y2 = y1 + 134.0;
            let card_h = (64.0 + apps.len().max(1) as f32 * 44.0).min(260.0);
            fb.fill_round_rect(14.0, y2, w - 28.0, card_h, 20.0, card);
            fb.stroke_round_rect(14.0, y2, w - 28.0, card_h, 20.0, 1.0, border);
            fb.draw_text(
                &format!("Installed APKs ({})", apps.len()),
                28.0,
                y2 + 26.0,
                13.0,
                fg,
            );
            if apps.is_empty() {
                fb.draw_text(
                    "Drag & drop .apk / .png / .txt here",
                    28.0,
                    y2 + 56.0,
                    12.0,
                    0xFF6366F1,
                );
            } else {
                for (i, (label, pkg)) in apps.iter().take(5).enumerate() {
                    let ry = y2 + 44.0 + i as f32 * 44.0;
                    fb.fill_round_rect(26.0, ry, 28.0, 28.0, 9.0, 0xFF0EA5E9);
                    fb.draw_text(label, 64.0, ry + 14.0, 12.5, fg);
                    fb.draw_text(pkg, 64.0, ry + 28.0, 10.0, muted);
                }
            }
        }
        self.draw_system_bars(clock);
    }

    fn draw_settings_frame(&mut self, clock: &LocalClock) {
        let (bg, _, _, _, _, _) = palette(self.dark_mode);
        let w = self.width as f32;
        let dark = self.dark_mode;
        let dev_name = self.device_name.clone();
        let api = self.api_level;
        let res = (self.width, self.height);
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            draw_settings_hierarchical(fb, w, dark, &dev_name, api, &self.sensors, &self.apps, res);
        }
        self.draw_system_bars(clock);
    }

    fn draw_about_frame(&mut self, clock: &LocalClock) {
        let (bg, card, border, _, fg, muted) = palette(self.dark_mode);
        let w = self.width as f32;
        let app_count = self.installed.len();
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            fb.draw_text("About Device", 18.0, STATUS_BAR_H + 38.0, 24.0, fg);
            let y1 = STATUS_BAR_H + 58.0;
            fb.fill_round_rect(14.0, y1, w - 28.0, 174.0, 22.0, card);
            fb.stroke_round_rect(14.0, y1, w - 28.0, 174.0, 22.0, 1.0, border);
            fb.fill_round_rect(30.0, y1 + 16.0, 38.0, 38.0, 12.0, 0xFF0D9488);
            draw_info_icon(fb, 49.0, y1 + 35.0, 0xFFFFFFFF);
            fb.draw_text("NyawitDroid Simulator", 78.0, y1 + 34.0, 16.0, fg);
            fb.draw_text(
                "Material 3 Expressive · HiDPI",
                78.0,
                y1 + 52.0,
                11.5,
                muted,
            );
            fb.draw_text(
                &format!("Device: {} · API {}", self.device_name, self.api_level),
                30.0,
                y1 + 82.0,
                12.0,
                fg,
            );
            fb.draw_text(
                &format!(
                    "GPS: {} ({:.3}, {:.3})",
                    self.sensors.gps_label, self.sensors.gps_lat, self.sensors.gps_lon
                ),
                30.0,
                y1 + 104.0,
                11.5,
                muted,
            );
            fb.draw_text(
                &format!(
                    "Network: {} · Battery: {}%{}",
                    self.sensors.network.as_str(),
                    self.sensors.battery_pct,
                    if self.sensors.battery_charging {
                        " (Charging)"
                    } else {
                        ""
                    }
                ),
                30.0,
                y1 + 124.0,
                11.5,
                muted,
            );
            fb.draw_text(
                &format!(
                    "Installed APKs: {app_count} · Notes: {}",
                    self.apps.notes.len()
                ),
                30.0,
                y1 + 144.0,
                11.5,
                muted,
            );
            fb.draw_text(
                "Drop .apk / .png / .txt onto window",
                30.0,
                y1 + 164.0,
                11.0,
                0xFF6366F1,
            );
        }
        self.draw_system_bars(clock);
    }

    fn draw_activity_frame(&mut self, clock: &LocalClock) -> Result<()> {
        let content_top = STATUS_BAR_H as i32;
        let content_bottom = (self.height as f32 - NAV_BAR_H).max(STATUS_BAR_H) as i32;
        let content_h = (content_bottom - content_top).max(0);
        let bg = if self.dark_mode {
            0xFF14161D
        } else {
            0xFFFFFFFF
        };
        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(act_h) = self.activity_handle {
            let act = self.vm.get_root(act_h);
            if let Some(vm::Value::Ref(view_ref)) = self.vm.get_field_by_name(act, "contentView") {
                if view_ref != 0 {
                    let view_h = self.vm.pin_root(view_ref);
                    let res = (|| -> Result<()> {
                        let spec_w = (1i32 << 30) | self.width as i32;
                        let spec_h = (1i32 << 30) | content_h;
                        let view = vm::Value::Ref(self.vm.get_root(view_h));
                        self.vm.call_virtual(
                            view,
                            "measure",
                            "(II)V",
                            &[view, vm::Value::Int(spec_w), vm::Value::Int(spec_h)],
                        )?;
                        let view = vm::Value::Ref(self.vm.get_root(view_h));
                        self.vm.call_virtual(
                            view,
                            "layout",
                            "(IIII)V",
                            &[
                                view,
                                vm::Value::Int(12),
                                vm::Value::Int(content_top + 12),
                                vm::Value::Int(self.width.saturating_sub(12) as i32),
                                vm::Value::Int(content_bottom),
                            ],
                        )?;
                        let canvas = self.vm.create_canvas_obj()?;
                        let canvas_h = match canvas {
                            vm::Value::Ref(cr) => self.vm.pin_root(cr),
                            _ => 0,
                        };
                        let draw_res = (|| -> Result<()> {
                            let c = vm::Value::Ref(self.vm.get_root(canvas_h));
                            self.vm.call_virtual(
                                c,
                                "translate",
                                "(FF)V",
                                &[
                                    c,
                                    vm::Value::Float(16.0),
                                    vm::Value::Float(content_top as f32 + 16.0),
                                ],
                            )?;
                            let view = vm::Value::Ref(self.vm.get_root(view_h));
                            let c = vm::Value::Ref(self.vm.get_root(canvas_h));
                            self.vm.call_virtual(
                                view,
                                "draw",
                                "(Landroid/graphics/Canvas;)V",
                                &[view, c],
                            )?;
                            Ok(())
                        })();
                        self.vm.unpin_root(canvas_h);
                        draw_res
                    })();
                    self.vm.unpin_root(view_h);
                    res?;
                }
            }
        }
        self.draw_system_bars(clock);
        Ok(())
    }

    fn draw_system_bars(&mut self, clock: &LocalClock) {
        let (w, h) = (self.width as f32, self.height as f32);
        let dark = self.dark_mode;
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };
        draw_status_bar_ex(fb, w, false, dark, &self.device_name, &self.sensors, clock);
        draw_nav_bar(fb, w, h, dark, self.sensors.nav_mode);
    }

    fn launcher_origin_y(&self) -> f32 {
        if self.show_recents && !self.recents.is_empty() {
            96.0
        } else {
            56.0
        }
    }

    fn draw_launcher_frame(&mut self, clock: &LocalClock) {
        let origin_y = self.launcher_origin_y();
        let show_recents = self.show_recents;
        let dark = self.dark_mode;
        let (w, h) = (self.width, self.height);
        let (wf, hf) = (w as f32, h as f32);
        let fg = if dark { 0xFFFFFFFF } else { 0xFF0F172A };
        let fg_muted = if dark { 0xCCFFFFFF } else { 0xAA0F172A };
        let glass_bg = if dark { 0x2EFFFFFF } else { 0x88FFFFFF };
        let glass_border = if dark { 0x44FFFFFF } else { 0x99FFFFFF };

        self.vm.begin_frame_hidpi(
            w,
            h,
            self.render_scale,
            if dark { 0xFF0A0C1A } else { 0xFFEBF1FF },
        );
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };
        fb.fill_aurora_wallpaper_preset(dark, self.sensors.wallpaper_id);
        draw_status_bar_ex(fb, wf, true, dark, &self.device_name, &self.sensors, clock);

        if show_recents {
            draw_recents_carousel(fb, wf, hf, dark, &self.apps);
            draw_nav_bar(fb, wf, hf, dark, self.sensors.nav_mode);
            return;
        }

        let cell_w = (w / LAUNCHER_COLS) as f32;
        if self.installed.is_empty() {
            // Live Pixel At-a-Glance widget (real date + GPS city + weather)
            let date_str = clock.short_date();
            fb.draw_text(&date_str, 20.0, 56.0, 20.0, fg);
            fb.fill_circle(26.0, 74.0, 5.5, 0xFFFBBF24);
            let wx = format!("{}°C · {}", self.sensors.weather_c, self.sensors.gps_label);
            fb.draw_text(&wx, 38.0, 78.0, 13.0, fg_muted);

            let api_tag = format!("{} · API {}", self.device_name, self.api_level);
            let atw = fb.measure_text(&api_tag, 10.5);
            fb.fill_round_rect_alpha(wf - atw - 30.0, 42.0, atw + 18.0, 22.0, 11.0, glass_bg);
            fb.stroke_round_rect(
                wf - atw - 30.0,
                42.0,
                atw + 18.0,
                22.0,
                11.0,
                0.8,
                glass_border,
            );
            fb.draw_text(&api_tag, wf - atw - 21.0, 57.0, 10.5, fg);

            // ZERO duplicates with Dock (Dock = Camera, Files, Settings, About)!
            let builtin_grid: [(&str, u32, u8); 7] = [
                ("Clock", 0xFF0EA5E9, 3),
                ("Calc", 0xFF14B8A6, 4),
                ("Notes", 0xFFEAB308, 8),
                ("Gallery", 0xFF0284C7, 7),
                ("Phone", 0xFF22C55E, 11),
                ("Messages", 0xFF3B82F6, 9),
                ("Browser", 0xFF10B981, 10),
            ];
            let g_cols: u32 = if wf > hf { 4 } else { LAUNCHER_COLS };
            let gc_w = wf / g_cols as f32;
            let grid_top = if wf > hf { 98.0 } else { 116.0 };
            let row_h = 96.0;
            for (i, (label, color, kind)) in builtin_grid.iter().enumerate() {
                let col = (i as u32) % g_cols;
                let row = (i as u32) / g_cols;
                let cx = col as f32 * gc_w + gc_w * 0.5;
                let cy = grid_top + row as f32 * row_h + 26.0;
                if cy + 50.0 > hf - DOCK_H - 68.0 {
                    continue;
                }
                fb.fill_circle(cx, cy + 2.0, 26.0, 0x33000000);
                fb.fill_circle(cx, cy, 26.0, *color);
                fb.stroke_circle(cx, cy, 26.0, 0.9, 0x44FFFFFF);
                let gcol = if *kind == 8 { 0xFF0F172A } else { 0xFFFFFFFF };
                draw_app_glyph(fb, cx, cy, *kind, label, gcol);
                let lw = fb.measure_text(label, 11.0);
                fb.draw_text(label, cx - lw * 0.5, cy + 42.0, 11.0, fg);
            }
        } else {
            fb.draw_text("NyawitDroid", 16.0, 44.0, 16.0, fg);
            for (i, app) in self.installed.iter().enumerate() {
                let col = (i as u32) % LAUNCHER_COLS;
                let row = (i as u32) / LAUNCHER_COLS;
                let cx = col as f32 * cell_w;
                let cy = origin_y + row as f32 * LAUNCHER_CELL_H;
                if cy + LAUNCHER_CELL_H > hf - DOCK_H - 54.0 {
                    break;
                }
                let icon_cx = cx + cell_w * 0.5;
                match self.icons.get(&app.info.package).and_then(|o| o.as_ref()) {
                    Some((iw, ih, pixels)) => {
                        fb.draw_bitmap_scaled(
                            pixels,
                            *iw,
                            *ih,
                            icon_cx - 24.0,
                            cy + 12.0,
                            48.0,
                            48.0,
                        );
                    }
                    None => {
                        fb.fill_circle(icon_cx, cy + 38.0, 25.0, 0x33000000);
                        fb.fill_circle(icon_cx, cy + 36.0, 25.0, 0xFF6366F1);
                        let label = app
                            .info
                            .application_label
                            .as_deref()
                            .unwrap_or(&app.info.package);
                        let initial: String = label.chars().take(1).collect();
                        let tw = fb.measure_text(&initial, 23.0);
                        fb.draw_text(&initial, icon_cx - tw / 2.0, cy + 44.0, 23.0, 0xFFFFFFFF);
                    }
                }
                let label = app
                    .info
                    .application_label
                    .as_deref()
                    .unwrap_or(&app.info.package);
                let mut shown = label.to_owned();
                while fb.measure_text(&shown, 11.0) > cell_w - 8.0 && shown.chars().count() > 1 {
                    shown.pop();
                }
                let tw = fb.measure_text(&shown, 11.0);
                fb.draw_text(&shown, cx + (cell_w - tw) / 2.0, cy + 77.0, 11.0, fg);
            }
        }

        // Tablet taskbar or Phone Dock + live Search pill
        if wf >= 600.0 {
            draw_tablet_taskbar(fb, wf, hf, dark);
        } else {
            let dock_margin = 14.0;
            let dock_w = wf - dock_margin * 2.0;
            let dock_y = hf - DOCK_H - 14.0;
            let search_y = dock_y - 50.0;
            fb.fill_round_rect_alpha(dock_margin, search_y, dock_w, 38.0, 19.0, glass_bg);
            fb.stroke_round_rect(
                dock_margin,
                search_y,
                dock_w,
                38.0,
                19.0,
                if self.apps.search_active { 1.4 } else { 0.9 },
                if self.apps.search_active {
                    0xFF6366F1
                } else {
                    glass_border
                },
            );
            draw_search_icon(fb, dock_margin + 21.0, search_y + 19.0, fg);
            let sq = if self.apps.search_query.is_empty() {
                "Search apps & =math".to_owned()
            } else if self.apps.search_active {
                format!("{}|", self.apps.search_query)
            } else {
                self.apps.search_query.clone()
            };
            fb.draw_text(
                &sq,
                dock_margin + 38.0,
                search_y + 24.0,
                12.5,
                if self.apps.search_query.is_empty() {
                    fg_muted
                } else {
                    fg
                },
            );
            fb.fill_circle(
                dock_margin + dock_w - 34.0,
                search_y + 19.0,
                4.0,
                0xFF38BDF8,
            );
            fb.fill_circle(
                dock_margin + dock_w - 20.0,
                search_y + 19.0,
                4.0,
                0xFFA855F7,
            );

            // Dock: 4 unique icons (Camera / Files / Settings / About)
            fb.fill_round_rect_alpha(dock_margin, dock_y, dock_w, DOCK_H - 6.0, 26.0, glass_bg);
            fb.stroke_round_rect(
                dock_margin,
                dock_y,
                dock_w,
                DOCK_H - 6.0,
                26.0,
                1.0,
                glass_border,
            );
            let dock_items: [(&str, u32, u8); 4] = [
                ("Camera", 0xFF1E293B, 6),
                ("Files", 0xFFF59E0B, 5),
                ("Settings", 0xFF475569, 0),
                ("About", 0xFF0D9488, 1),
            ];
            let slot_w = dock_w / dock_items.len() as f32;
            for (i, (label, color, kind)) in dock_items.iter().enumerate() {
                let sx = dock_margin + (i as f32 + 0.5) * slot_w;
                let iy = dock_y + 29.0;
                fb.fill_circle(sx, iy + 2.0, 20.0, 0x33000000);
                fb.fill_circle(sx, iy, 20.0, *color);
                fb.stroke_circle(sx, iy, 20.0, 0.9, 0x44FFFFFF);
                draw_app_glyph(fb, sx, iy, *kind, label, 0xFFFFFFFF);
                let lw = fb.measure_text(label, 9.5);
                fb.draw_text(label, sx - lw * 0.5, dock_y + 62.0, 9.5, fg);
            }
        }

        // Swipe indicator pill on Home Screen
        fb.fill_round_rect_alpha(
            wf * 0.5 - 50.0,
            hf - 8.5,
            100.0,
            4.0,
            2.0,
            if dark { 0xCCFFFFFF } else { 0x880F172A },
        );
    }

    fn launcher_hit(&self, x: f32, y: f32) -> Option<usize> {
        let cell_w = (self.width / LAUNCHER_COLS) as f32;
        if cell_w <= 0.0 {
            return None;
        }
        let col = (x / cell_w) as u32;
        if col >= LAUNCHER_COLS {
            return None;
        }
        let row = ((y - self.launcher_origin_y()) / LAUNCHER_CELL_H) as i32;
        if row < 0 {
            return None;
        }
        let idx = (row as u32 * LAUNCHER_COLS + col) as usize;
        if idx < self.installed.len() {
            Some(idx)
        } else {
            None
        }
    }

    pub fn swipe(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) -> Result<Option<NavAction>> {
        let w = self.width as f32;
        let h = self.height as f32;
        let dx = x1 - x0;
        let dy = y1 - y0;
        self.anim.back_peek = 0.0;

        if self.locked {
            if dy < -50.0 {
                self.locked = false;
                self.anim.unlock_fade = Some(Transition::start(220, self.sensors.slow_animations));
                self.show_toast("Unlocked");
            }
            return Ok(None);
        }
        // Two-stage Shade pull-down: Notification Shade → Quick Settings
        if y0 < 48.0 && dy > 36.0 {
            if self.shade.stage == ShadeStage::Closed {
                self.shade.stage = ShadeStage::Notifications;
                self.quick_settings = true;
                self.anim.shade_slide = Some(Transition::start(220, self.sensors.slow_animations));
            }
            return Ok(None);
        }
        if self.shade.stage == ShadeStage::Notifications && dy > 36.0 {
            self.shade.stage = ShadeStage::QuickSettings;
            self.anim.shade_slide = Some(Transition::start(180, self.sensors.slow_animations));
            return Ok(None);
        }
        if self.shade.stage != ShadeStage::Closed && dy < -32.0 {
            self.shade.stage = ShadeStage::Closed;
            self.quick_settings = false;
            return Ok(None);
        }
        // App Drawer swipe up/down
        if self.apps.drawer_open && dy > 55.0 {
            self.apps.drawer_open = false;
            return Ok(None);
        }
        // Recents card swipe-up to close top card
        if self.show_recents && dy < -50.0 && !self.apps.recent_cards.is_empty() {
            self.apps.recent_cards.remove(0);
            self.show_toast("Closed recent app");
            return Ok(None);
        }
        // Edge swipe → Predictive Back
        if (x0 < 28.0 || x0 > w - 28.0) && dx.abs() > 40.0 && dx.abs() > dy.abs() {
            self.press_back()?;
            return Ok(Some(NavAction::Back));
        }
        // Bottom edge swipe up → Home / Recents
        if y0 > h - 48.0 && dy < -36.0 {
            if dy < -120.0 {
                self.show_recents();
                return Ok(Some(NavAction::Recents));
            }
            self.press_home();
            return Ok(Some(NavAction::Home));
        }
        // Swipe up on Home → App Drawer!
        if self.launcher_mode && dy < -70.0 {
            self.apps.drawer_open = true;
            self.apps.drawer_scroll = 0.0;
            self.anim.drawer_slide = Some(Transition::start(220, self.sensors.slow_animations));
            return Ok(None);
        }
        Ok(None)
    }

    pub fn tap(&mut self, x: f32, y: f32) -> Result<Option<NavAction>> {
        let w = self.width as f32;
        let h = self.height as f32;
        self.sensors.last_tap = Some((x, y, Instant::now()));

        // Context menu handling
        if let Some(menu) = self.apps.context_menu.clone() {
            self.apps.context_menu = None;
            let mw = 170.0;
            let mh = if menu.is_apk { 126.0 } else { 88.0 };
            let mx = menu.x.clamp(12.0, w - mw - 12.0);
            let my = menu.y.clamp(STATUS_BAR_H + 10.0, h - mh - 40.0);
            if x >= mx && x <= mx + mw && y >= my && y <= my + mh {
                if y < my + 42.0 {
                    self.open_target_id(&menu.target_id);
                } else if y < my + 84.0 {
                    self.open_about();
                } else if menu.is_apk {
                    self.uninstall_package(&menu.target_id[4..]);
                }
            }
            return Ok(None);
        }

        // Lock screen fingerprint tap respects bio_should_match!
        if self.locked {
            if (x - w * 0.5).hypot(y - (h - 92.0)) <= 44.0 {
                self.trigger_bio(self.sensors.bio_should_match);
            }
            return Ok(None);
        }

        // App Drawer taps
        if self.apps.drawer_open {
            if (STATUS_BAR_H + 14.0..=STATUS_BAR_H + 54.0).contains(&y) {
                self.apps.search_active = true;
                return Ok(None);
            }
            let items = drawer_entries(&self.installed, &self.apps.search_query);
            let cols: usize = if w > h { 5 } else { 4 };
            let cw = (w - 24.0) / cols as f32;
            let start_y = STATUS_BAR_H + 72.0 - self.apps.drawer_scroll;
            if y >= start_y {
                let col = (((x - 12.0) / cw) as usize).min(cols - 1);
                let row = ((y - start_y) / 86.0) as usize;
                if let Some((_, _, _, id)) = items.get(row * cols + col) {
                    let target = id.clone();
                    self.apps.drawer_open = false;
                    self.open_target_id(&target);
                }
            } else {
                self.apps.drawer_open = false;
            }
            return Ok(None);
        }

        // 2-stage Shade taps
        if self.shade.stage != ShadeStage::Closed || self.quick_settings {
            let full_qs = self.shade.stage == ShadeStage::QuickSettings;
            let landscape = w > h;
            let target_h = if full_qs {
                if landscape {
                    246.0
                } else {
                    344.0f32.min(h * 0.72)
                }
            } else {
                (164.0 + self.shade.items.len().min(3) as f32 * 64.0).min(h * 0.78)
            };
            if y > target_h + 12.0 {
                self.shade.stage = ShadeStage::Closed;
                self.quick_settings = false;
                return Ok(None);
            }
            // Header Expand / Done
            if y <= 46.0 && x > w - 100.0 {
                if full_qs {
                    self.shade.stage = ShadeStage::Closed;
                    self.quick_settings = false;
                } else {
                    self.shade.stage = ShadeStage::QuickSettings;
                }
                return Ok(None);
            }
            // Brightness slider
            if (50.0..=82.0).contains(&y) && x >= 22.0 && x <= w - 22.0 {
                self.sensors.brightness = ((x - 22.0) / (w - 44.0)).clamp(0.2, 1.0);
                self.save_state();
                return Ok(None);
            }
            if full_qs {
                let cols: usize = if landscape { 4 } else { 2 };
                let gap = 10.0;
                let tw = (w - 44.0 - gap * (cols - 1) as f32) / cols as f32;
                let th = 48.0;
                if y >= 94.0 && y <= target_h - 14.0 {
                    let row = ((y - 94.0) / (th + gap)) as usize;
                    let col = (((x - 22.0) / (tw + gap)) as usize).min(cols - 1);
                    match row * cols + col {
                        0 => self.qs_wifi = !self.qs_wifi,
                        1 => self.qs_bt = !self.qs_bt,
                        2 => self.toggle_dark_mode(),
                        3 => {
                            self.toggle_orientation();
                        }
                        4 => {
                            self.qs_airplane = !self.qs_airplane;
                            self.sensors.network = if self.qs_airplane {
                                sensors::NetworkMode::Offline
                            } else {
                                sensors::NetworkMode::Wifi
                            };
                        }
                        5 => {
                            self.sensors.dnd = !self.sensors.dnd;
                            self.save_state();
                        }
                        6 => {
                            self.sensors.low_power = !self.sensors.low_power;
                            self.save_state();
                        }
                        7 => self.open_settings(),
                        _ => {}
                    }
                }
            } else if (92.0..=132.0).contains(&y) {
                let slot = (((x - 22.0) / ((w - 44.0) / 4.0)) as usize).min(3);
                match slot {
                    0 => self.qs_wifi = !self.qs_wifi,
                    1 => self.qs_bt = !self.qs_bt,
                    2 => self.toggle_dark_mode(),
                    _ => self.sensors.dnd = !self.sensors.dnd,
                }
            } else if y > target_h - 32.0 && x > w - 110.0 {
                self.shade.clear_all();
            }
            return Ok(None);
        }

        // Open Notification Shade when tapping status bar
        if y < STATUS_BAR_H {
            self.open_notifications_shade();
            return Ok(None);
        }

        // Recents carousel interactions
        if self.launcher_mode && self.show_recents {
            if y >= h - NAV_BAR_H {
                return self.handle_nav_bar_tap(x, w);
            }
            if y <= STATUS_BAR_H + 52.0 && x > w - 120.0 {
                self.apps.recent_cards.clear();
                return Ok(None);
            }
            if let Some(rc) = self.apps.recent_cards.first().cloned() {
                let card_w = (w * 0.58).clamp(180.0, 260.0);
                if x >= (w - card_w) * 0.5 && x <= (w + card_w) * 0.5 {
                    self.show_recents = false;
                    self.open_target_id(&rc.id);
                    return Ok(None);
                }
            }
            self.show_recents = false;
            return Ok(None);
        }

        // Handle nav bar inside all system screens
        if self.system_screen != SystemScreen::None && y >= h - NAV_BAR_H {
            return self.handle_nav_bar_tap(x, w);
        }

        match self.system_screen {
            SystemScreen::Camera => {
                if (STATUS_BAR_H + 6.0..=STATUS_BAR_H + 40.0).contains(&y) {
                    if x <= 100.0 {
                        self.cam_flash = !self.cam_flash;
                    } else if x <= 170.0 {
                        self.apps.cam_grid = !self.apps.cam_grid;
                    } else if x <= 240.0 {
                        self.apps.cam_timer_s = match self.apps.cam_timer_s {
                            0 => 3,
                            3 => 10,
                            _ => 0,
                        };
                    }
                    return Ok(None);
                }
                let vf_bot = h - 146.0;
                if y >= vf_bot - 46.0 && y <= vf_bot - 6.0 {
                    let zx = (w - 128.0) * 0.5;
                    if x >= zx && x <= zx + 128.0 {
                        self.cam_zoom_idx = (((x - zx) / 42.0) as u8).min(2);
                        return Ok(None);
                    }
                }
                if y >= h - 134.0 && y <= h - 108.0 {
                    self.cam_mode_idx = if x < w * 0.375 {
                        0
                    } else if x < w * 0.625 {
                        1
                    } else {
                        2
                    };
                    return Ok(None);
                }
                let sy = h - 72.0;
                if (x - 58.0).hypot(y - sy) <= 28.0 {
                    self.open_gallery();
                } else if (x - w * 0.5).hypot(y - sy) <= 36.0 {
                    if self.cam_mode_idx == 2 {
                        self.apps.cam_recording = !self.apps.cam_recording;
                        self.show_toast(if self.apps.cam_recording {
                            "Recording..."
                        } else {
                            "Video Stopped"
                        });
                    } else {
                        self.cam_photo_count += 1;
                        self.cam_shutter_flash = Some(Instant::now());
                        self.chime(1040.0, 45);
                        self.show_toast(format!("Photo saved #{}", self.cam_photo_count));
                    }
                } else if (x - (w - 58.0)).hypot(y - sy) <= 28.0 {
                    self.cam_front = !self.cam_front;
                }
                return Ok(None);
            }
            SystemScreen::Calc => {
                let grid_y = STATUS_BAR_H + 52.0 + 110.0 + 16.0;
                let grid_h = (h - NAV_BAR_H - 14.0 - grid_y).max(200.0);
                if y >= grid_y && y <= grid_y + grid_h && x >= 14.0 && x <= w - 14.0 {
                    let gap = 10.0;
                    let cw = (w - 28.0 - gap * 3.0) / 4.0;
                    let ch = (grid_h - gap * 3.0) / 4.0;
                    let col = (((x - 14.0) / (cw + gap)) as usize).min(3);
                    let row = (((y - grid_y) / (ch + gap)) as usize).min(3);
                    let keys: [&str; 16] = [
                        "7", "8", "9", "/", "4", "5", "6", "*", "1", "2", "3", "-", "C", "0", "=",
                        "+",
                    ];
                    match keys[row * 4 + col] {
                        "C" => self.calc_expr = "0".to_owned(),
                        "=" => self.submit_enter(),
                        d => {
                            if self.calc_expr == "0" && d.chars().all(|c| c.is_ascii_digit()) {
                                self.calc_expr = d.to_owned();
                            } else if self.calc_expr.len() < 16 {
                                self.calc_expr.push_str(d);
                            }
                        }
                    }
                }
                return Ok(None);
            }
            SystemScreen::Settings => {
                let top = STATUS_BAR_H + 56.0 - self.apps.settings_scroll;
                if self.apps.settings_page != SettingsPage::Root && y < STATUS_BAR_H + 46.0 {
                    self.apps.settings_page = SettingsPage::Root;
                    self.apps.settings_scroll = 0.0;
                    return Ok(None);
                }
                match self.apps.settings_page {
                    SettingsPage::Root => {
                        if y >= top && y < top + 336.0 {
                            match ((y - top) / 56.0) as usize {
                                0 => self.apps.settings_page = SettingsPage::Network,
                                1 => self.apps.settings_page = SettingsPage::Display,
                                2 => self.apps.settings_page = SettingsPage::Sound,
                                3 => self.apps.settings_page = SettingsPage::Battery,
                                4 => self.apps.settings_page = SettingsPage::Developer,
                                _ => self.open_about(),
                            }
                        }
                    }
                    SettingsPage::Network => {
                        if (top..top + 54.0).contains(&y) {
                            self.cycle_network();
                        } else if (top + 54.0..top + 108.0).contains(&y) {
                            self.cycle_gps_preset();
                        }
                    }
                    SettingsPage::Display => {
                        let row = ((y - top) / 52.0) as usize;
                        match row {
                            0 => self.toggle_dark_mode(),
                            1 => self.cycle_wallpaper(),
                            2 => self.toggle_nav_mode(),
                            3 => {
                                self.toggle_orientation();
                            }
                            4 => {
                                self.sensors.aod_enabled = !self.sensors.aod_enabled;
                                self.save_state();
                            }
                            _ => {}
                        }
                    }
                    SettingsPage::Sound => {
                        let row = ((y - top) / 52.0) as usize;
                        match row {
                            0 => {
                                self.sensors.muted = !self.sensors.muted;
                                self.save_state();
                            }
                            1 => {
                                self.sensors.dnd = !self.sensors.dnd;
                                self.save_state();
                            }
                            _ => {}
                        }
                    }
                    SettingsPage::Battery => {
                        let row = ((y - top) / 52.0) as usize;
                        match row {
                            1 => self.toggle_charging(),
                            2 => {
                                self.sensors.low_power = !self.sensors.low_power;
                                self.save_state();
                            }
                            _ => {}
                        }
                    }
                    SettingsPage::Developer => {
                        let row = ((y - top) / 52.0) as usize;
                        match row {
                            0 => self.sensors.show_fps_hud = !self.sensors.show_fps_hud,
                            1 => self.sensors.slow_animations = !self.sensors.slow_animations,
                            2 => self.sensors.show_tap_points = !self.sensors.show_tap_points,
                            3 => self.sensors.layout_bounds = !self.sensors.layout_bounds,
                            _ => {}
                        }
                        self.save_state();
                    }
                }
                return Ok(None);
            }
            SystemScreen::Clock => {
                let tab_y = h - NAV_BAR_H - 48.0;
                if y >= tab_y {
                    self.apps.clock_tab = match ((x / (w / 4.0)) as usize).min(3) {
                        0 => ClockTab::Alarm,
                        1 => ClockTab::Clock,
                        2 => ClockTab::Timer,
                        _ => ClockTab::Stopwatch,
                    };
                    return Ok(None);
                }
                match self.apps.clock_tab {
                    ClockTab::Alarm => {
                        let base = STATUS_BAR_H + 58.0;
                        let idx = ((y - base) / 76.0) as usize;
                        if let Some(a) = self.apps.alarms.get_mut(idx) {
                            a.enabled = !a.enabled;
                        } else if y > base + self.apps.alarms.len() as f32 * 76.0 {
                            self.apps.alarms.push(AlarmItem {
                                hour: 10,
                                minute: 0,
                                label: "Reminder".to_owned(),
                                enabled: true,
                            });
                        }
                    }
                    ClockTab::Timer => {
                        if (STATUS_BAR_H + 220.0..=STATUS_BAR_H + 258.0).contains(&y) {
                            match ((x - 24.0) / ((w - 48.0) / 3.0)) as usize {
                                0 => self.apps.timer_secs_total += 10,
                                1 => self.apps.timer_secs_total += 60,
                                _ => {
                                    self.apps.timer_running = false;
                                    self.apps.timer_started_at = None;
                                    self.apps.timer_elapsed_before = 0.0;
                                    self.apps.timer_secs_total = 60;
                                }
                            }
                        } else if (STATUS_BAR_H + 280.0..=STATUS_BAR_H + 324.0).contains(&y) {
                            if self.apps.timer_running {
                                if let Some(s) = self.apps.timer_started_at.take() {
                                    self.apps.timer_elapsed_before += s.elapsed().as_secs_f32();
                                }
                                self.apps.timer_running = false;
                            } else {
                                self.apps.timer_started_at = Some(Instant::now());
                                self.apps.timer_running = true;
                            }
                        }
                    }
                    ClockTab::Stopwatch => {
                        if (STATUS_BAR_H + 210.0..=STATUS_BAR_H + 254.0).contains(&y) {
                            if x < w * 0.5 {
                                if self.apps.sw_running {
                                    if let Some(s) = self.apps.sw_started_at.take() {
                                        self.apps.sw_elapsed_before += s.elapsed().as_secs_f32();
                                    }
                                    self.apps.sw_running = false;
                                } else {
                                    self.apps.sw_started_at = Some(Instant::now());
                                    self.apps.sw_running = true;
                                }
                            } else if self.apps.sw_running {
                                let s = self.apps.stopwatch_secs();
                                let n = self.apps.sw_laps.len() + 1;
                                self.apps.sw_laps.push(format!("Lap {n} · {s:.2}s"));
                            } else {
                                self.apps.sw_elapsed_before = 0.0;
                                self.apps.sw_laps.clear();
                            }
                        }
                    }
                    ClockTab::Clock => {}
                }
                return Ok(None);
            }
            SystemScreen::Gallery => {
                if let Some(idx) = self.apps.gallery_selected {
                    if y < STATUS_BAR_H + 42.0 {
                        if x > w - 90.0 {
                            if let Some(entry) = self.apps.gallery_entries.get(idx) {
                                let _ = std::fs::remove_file(&entry.path);
                            }
                            if let Some(dir) = self.instance_dir.clone() {
                                self.apps.refresh_gallery(&dir);
                            }
                            self.show_toast("Deleted photo");
                        }
                        self.apps.gallery_selected = None;
                        self.apps.gallery_preview = None;
                    }
                } else if y >= STATUS_BAR_H + 58.0 {
                    let idx = ((y - (STATUS_BAR_H + 58.0)) / 52.0) as usize;
                    self.apps.open_gallery_image(idx);
                }
                return Ok(None);
            }
            SystemScreen::Notes => {
                if let Some(idx) = self.apps.note_editing {
                    if y < STATUS_BAR_H + 44.0 {
                        let txt = self.apps.note_draft.trim().to_owned();
                        if let Some(note) = self.apps.notes.get_mut(idx) {
                            let mut lines = txt.lines();
                            note.title = lines.next().unwrap_or("Untitled").to_owned();
                            note.body = txt;
                        }
                        self.apps.note_editing = None;
                        self.save_state();
                        self.show_toast("Note saved");
                    }
                } else if y < STATUS_BAR_H + 50.0 && x > w - 110.0 {
                    let id = self.apps.notes_next_id;
                    self.apps.notes_next_id += 1;
                    self.apps.notes.insert(
                        0,
                        NoteItem {
                            id,
                            title: "New Note".to_owned(),
                            body: String::new(),
                            pinned: false,
                        },
                    );
                    self.apps.note_editing = Some(0);
                    self.apps.note_draft.clear();
                } else if y >= STATUS_BAR_H + 58.0 {
                    let idx = ((y - (STATUS_BAR_H + 58.0)) / 66.0) as usize;
                    if let Some(n) = self.apps.notes.get(idx) {
                        self.apps.note_draft = n.body.clone();
                        self.apps.note_editing = Some(idx);
                    }
                }
                return Ok(None);
            }
            SystemScreen::Phone => {
                if self.apps.in_call {
                    if (x - w * 0.5).hypot(y - (h - 130.0)) <= 40.0 {
                        self.apps.in_call = false;
                        self.show_toast("Call ended");
                    }
                    return Ok(None);
                }
                let top = STATUS_BAR_H + 124.0;
                let gap = 12.0;
                let cw = (w - 64.0 - gap * 2.0) / 3.0;
                let ch = 52.0;
                if y >= top && y < top + 4.0 * (ch + gap) && x >= 32.0 && x <= w - 32.0 {
                    let col = (((x - 32.0) / (cw + gap)) as usize).min(2);
                    let row = (((y - top) / (ch + gap)) as usize).min(3);
                    let keys = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "*", "0", "#"];
                    if self.apps.dial_number.len() < 18 {
                        self.apps.dial_number.push_str(keys[row * 3 + col]);
                        self.chime(600.0 + (row * 3 + col) as f32 * 40.0, 40);
                    }
                } else if y >= top + 4.0 * (ch + gap) {
                    if x > w - 80.0 {
                        self.apps.dial_number.pop();
                    } else if (x - w * 0.5).abs() < 42.0 && !self.apps.dial_number.is_empty() {
                        self.apps.in_call = true;
                        self.apps
                            .call_log
                            .insert(0, format!("{} · Outgoing", self.apps.dial_number));
                    }
                }
                return Ok(None);
            }
            SystemScreen::Messages => {
                let iy = h - NAV_BAR_H - 52.0;
                if y >= iy && x > w - 66.0 {
                    self.send_message();
                }
                return Ok(None);
            }
            SystemScreen::Browser => {
                let uy = STATUS_BAR_H + 10.0;
                self.apps.browser_editing = (uy..=uy + 38.0).contains(&y);
                return Ok(None);
            }
            SystemScreen::Files | SystemScreen::About => {
                if self.system_screen == SystemScreen::Files {
                    let y1 = STATUS_BAR_H + 58.0 - self.apps.files_scroll;
                    if (y1 + 36.0..y1 + 62.0).contains(&y) {
                        self.open_gallery();
                    } else if (y1 + 62.0..y1 + 86.0).contains(&y) {
                        self.open_notes();
                    }
                }
                return Ok(None);
            }
            SystemScreen::None => {}
        }

        if self.launcher_mode {
            // Tablet floating taskbar
            if w >= 600.0 && y >= h - 72.0 {
                let bar_w = 340.0f32.min(w - 40.0);
                let bx = (w - bar_w) * 0.5;
                if x >= bx && x <= bx + bar_w {
                    match (((x - bx) / (bar_w / 6.0)) as usize).min(5) {
                        0 => self.open_camera(),
                        1 => self.open_files(),
                        2 => self.open_gallery(),
                        3 => self.open_notes(),
                        4 => self.open_browser(),
                        _ => self.open_settings(),
                    }
                    return Ok(None);
                }
            }
            // Phone Search pill
            let dock_y = h - DOCK_H - 14.0;
            if w < 600.0 && y >= dock_y - 50.0 && y < dock_y - 8.0 {
                self.apps.search_active = true;
                return Ok(None);
            }
            self.apps.search_active = false;

            // Phone Dock (Camera / Files / Settings / About)
            if w < 600.0 && y >= dock_y && y <= h - 10.0 {
                let dock_margin = 14.0;
                let dock_w = w - dock_margin * 2.0;
                if x >= dock_margin && x <= dock_margin + dock_w {
                    match ((x - dock_margin) / (dock_w / 4.0)) as usize {
                        0 => self.open_camera(),
                        1 => self.open_files(),
                        2 => self.open_settings(),
                        _ => self.open_about(),
                    }
                    return Ok(None);
                }
            }
            // Home built-in grid (when no user APKs installed)
            let g_cols: usize = if w > h { 4 } else { LAUNCHER_COLS as usize };
            let grid_top = if w > h { 98.0 } else { 116.0 };
            if self.installed.is_empty() && y >= grid_top && y < grid_top + 290.0 {
                let col = (x / (w / g_cols as f32).max(1.0)) as usize;
                let row = ((y - grid_top) / 96.0) as usize;
                match row * g_cols + col {
                    0 => self.open_clock(),
                    1 => self.open_calc(),
                    2 => self.open_notes(),
                    3 => self.open_gallery(),
                    4 => self.open_phone(),
                    5 => self.open_messages(),
                    6 => self.open_browser(),
                    _ => {}
                }
                return Ok(None);
            }
            if let Some(idx) = self.launcher_hit(x, y) {
                let bytes = self.installed[idx].apk_bytes.clone();
                self.launch_apk(bytes)?;
            }
            return Ok(None);
        }

        if y >= h - NAV_BAR_H {
            return self.handle_nav_bar_tap(x, w);
        }
        if let Some(act_h) = self.activity_handle {
            let act = self.vm.get_root(act_h);
            if let Some(vm::Value::Ref(view_ref)) = self.vm.get_field_by_name(act, "contentView") {
                if view_ref != 0 {
                    let view_h = self.vm.pin_root(view_ref);
                    for action in [0i32, 1i32] {
                        let ev = self.vm.call_static(
                            "Landroid/view/MotionEvent;",
                            "obtain",
                            "(IFF)Landroid/view/MotionEvent;",
                            &[
                                vm::Value::Int(action),
                                vm::Value::Int(x.to_bits() as i32),
                                vm::Value::Int(y.to_bits() as i32),
                            ],
                        )?;
                        let Some(ev) = ev else { continue };
                        let view = vm::Value::Ref(self.vm.get_root(view_h));
                        self.vm.call_virtual(
                            view,
                            "dispatchTouchEvent",
                            "(Landroid/view/MotionEvent;)Z",
                            &[view, ev],
                        )?;
                    }
                    self.vm.unpin_root(view_h);
                }
            }
        }
        Ok(None)
    }

    fn handle_nav_bar_tap(&mut self, x: f32, w: f32) -> Result<Option<NavAction>> {
        let action = if x < w / 3.0 {
            NavAction::Back
        } else if x < 2.0 * w / 3.0 {
            NavAction::Home
        } else {
            NavAction::Recents
        };
        match action {
            NavAction::Back => self.press_back()?,
            NavAction::Home => self.press_home(),
            NavAction::Recents => self.show_recents(),
        }
        Ok(Some(action))
    }

    pub fn press_back(&mut self) -> Result<()> {
        if self.apps.context_menu.take().is_some() {
            return Ok(());
        }
        if self.apps.drawer_open {
            self.apps.drawer_open = false;
            return Ok(());
        }
        if self.shade.stage != ShadeStage::Closed || self.quick_settings {
            self.shade.stage = ShadeStage::Closed;
            self.quick_settings = false;
            return Ok(());
        }
        if self.system_screen == SystemScreen::Settings
            && self.apps.settings_page != SettingsPage::Root
        {
            self.apps.settings_page = SettingsPage::Root;
            self.apps.settings_scroll = 0.0;
            return Ok(());
        }
        if self.system_screen == SystemScreen::Gallery && self.apps.gallery_selected.is_some() {
            self.apps.gallery_selected = None;
            self.apps.gallery_preview = None;
            return Ok(());
        }
        if self.system_screen == SystemScreen::Notes && self.apps.note_editing.is_some() {
            self.apps.note_editing = None;
            return Ok(());
        }
        if self.system_screen != SystemScreen::None {
            self.capture_current_recent();
            self.system_screen = SystemScreen::None;
            self.webcam = None;
            self.launcher_mode = true;
            return Ok(());
        }
        if self.launcher_mode {
            self.show_recents = false;
            return Ok(());
        }
        if let Some(act_h) = self.activity_handle {
            let act = self.vm.get_root(act_h);
            self.vm.call_virtual(
                vm::Value::Ref(act),
                "onBackPressed",
                "()V",
                &[vm::Value::Ref(act)],
            )?;
            if self.vm.consume_activity_finished() {
                self.vm.unpin_root(act_h);
                self.activity_handle = None;
                self.activity_class = None;
                self.launcher_mode = true;
            }
        }
        Ok(())
    }

    pub fn press_home(&mut self) {
        self.capture_current_recent();
        self.system_screen = SystemScreen::None;
        self.webcam = None;
        self.launcher_mode = true;
        self.show_recents = false;
        self.apps.drawer_open = false;
        self.apps.search_active = false;
        self.apps.context_menu = None;
        self.shade.stage = ShadeStage::Closed;
        self.quick_settings = false;
    }

    pub fn show_recents(&mut self) {
        self.capture_current_recent();
        self.system_screen = SystemScreen::None;
        self.webcam = None;
        self.launcher_mode = true;
        self.show_recents = true;
        self.apps.drawer_open = false;
        self.shade.stage = ShadeStage::Closed;
        self.quick_settings = false;
    }

    pub fn take_framebuffer(&mut self) -> Option<gfx::Framebuffer> {
        self.vm.take_framebuffer()
    }
}

#[derive(Debug, Clone)]
pub struct BootOptions {
    pub width: u32,
    pub height: u32,
    pub frame_count: usize,
    pub tap: Option<(f32, f32)>,
    pub screenshot: Option<PathBuf>,
}

impl Default for BootOptions {
    fn default() -> Self {
        Self {
            width: 360,
            height: 640,
            frame_count: 3,
            tap: None,
            screenshot: None,
        }
    }
}

#[derive(Debug)]
pub struct BootReport {
    pub activity: String,
    pub frames: usize,
    pub avg_frame_ms: f64,
    pub framebuffer: Option<gfx::Framebuffer>,
    pub recents: Vec<String>,
}

pub fn boot_headless(
    apk_bytes: &[u8],
    framework_dex: Option<&[u8]>,
    opts: &BootOptions,
) -> Result<BootReport> {
    let framework = match framework_dex {
        Some(bytes) => Some(dex::DexFile::parse(bytes)?),
        None => None,
    };
    let mut session = DeviceSession::new(
        framework,
        Vec::new(),
        opts.width,
        opts.height,
        Vec::<u8>::new(),
    );
    let activity = session.launch_apk(apk_bytes.to_vec())?;
    let frames = opts.frame_count.max(1);
    let start = Instant::now();
    for i in 0..frames {
        if i == 1 {
            if let Some((x, y)) = opts.tap {
                session.tap(x, y)?;
            }
        }
        session.draw_frame()?;
    }
    let avg_frame_ms = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    if let Some(path) = &opts.screenshot {
        if let Some(fb) = session.vm.framebuffer() {
            fb.write_png(path)
                .map_err(|e| EngineError::Message(e.to_string()))?;
        }
    }
    let recents = session.recents().to_vec();
    let framebuffer = session.take_framebuffer();
    Ok(BootReport {
        activity,
        frames,
        avg_frame_ms,
        framebuffer,
        recents,
    })
}

#[derive(Debug, Clone)]
pub struct LoadedNativeLib {
    pub name: String,
    pub abi: String,
    pub applied_relocations: usize,
    pub unresolved_symbols: Vec<String>,
    pub unsupported_relocs: Vec<u32>,
    pub exported_symbols: Vec<String>,
}

pub fn load_apk_native_libs(apk_bytes: &[u8]) -> Result<Vec<LoadedNativeLib>> {
    let archive = apk::ApkArchive::parse(apk_bytes)?;
    if archive.info.native_libraries.is_empty() || archive.info.abis.is_empty() {
        return Ok(Vec::new());
    }
    let abi =
        ndk::select_abi(&archive.info.abis).map_err(|e| EngineError::Message(e.to_string()))?;
    let prefix = format!("lib/{}/", abi.android_name());
    let mut libs: Vec<(String, Vec<u8>)> = Vec::new();
    for path in &archive.info.native_libraries {
        if !path.starts_with(&prefix) || !path.ends_with(".so") {
            continue;
        }
        let Some(bytes) = archive.read_entry(path)? else {
            continue;
        };
        if bytes.get(0..4) != Some(b"\x7fELF") {
            continue;
        }
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        libs.push((name, bytes));
    }
    if libs.is_empty() {
        return Ok(Vec::new());
    }
    let loaded = ndk::loader::load_named_libs(&libs, 0x7000_0000_0000)
        .map_err(|e| EngineError::Message(e.to_string()))?;
    let mut out = Vec::new();
    for (name, image, report) in loaded {
        let mut exported: Vec<String> = image.symbols.keys().cloned().collect();
        exported.sort();
        out.push(LoadedNativeLib {
            name,
            abi: abi.android_name().to_string(),
            applied_relocations: report.applied,
            unresolved_symbols: report.unresolved,
            unsupported_relocs: report.unsupported_relocs,
            exported_symbols: exported,
        });
    }
    Ok(out)
}
