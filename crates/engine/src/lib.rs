//! NyawitDroid device engine: mini ActivityManager, Material 3 Expressive
//! launcher, full system apps, 2-stage Notification Shade & Quick Settings,
//! animations, sensors/I/O simulation, and keyboard/scroll/touch input.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub mod anim;
pub mod app_state;
pub mod home;
pub mod icons;
pub mod input;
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
use input::{
    key_code_for_char, keycode, lifecycle_plan, swipe_timing, synthesize_swipe,
    KeyEvent as EngineKeyEvent, KeyTracker, LifecycleCallback, LifecycleState,
    SystemServicesSnapshot, TouchAction, TouchEvent as EngineTouchEvent, TouchTracker,
};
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

pub struct DeviceSession<W: Write> {
    vm: vm::Vm<W>,
    width: u32,
    height: u32,
    render_scale: f32,
    instance_dir: Option<PathBuf>,
    activity_class: Option<String>,
    activity_handle: Option<u64>,
    /// Back stack of paused/stopped Activities `(class_name, root_handle)`.
    activity_stack: Vec<(String, u64)>,
    /// Lifecycle state of the current activity (None when no app).
    lifecycle: LifecycleState,
    /// In-flight touch stream being delivered to the app.
    touch: TouchTracker,
    /// Keys currently held down toward the app (auto-repeat tracking).
    keys: KeyTracker,
    /// Monotonic basis for MotionEvent/KeyEvent uptime timestamps.
    event_clock: Instant,
    /// Last system-services snapshot pushed into the framework holder.
    services_pushed: Option<SystemServicesSnapshot>,
    /// Clipboard version last seen from the framework (own pushes and
    /// app writes), to tell app clipboard writes apart from echoes.
    clipboard_version_seen: i64,
    /// Framework dex predates system services; stop retrying pushes.
    services_unavailable: bool,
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
    /// True when the host window chrome draws the punch-hole camera
    /// (bezel shown); the guest status bar then must not draw its own.
    host_draws_cutout: bool,
    device_name: String,
    api_level: u32,
    /// False until the host first configures the device; the initial
    /// configuration is silent, later SDK switches toast the era.
    device_info_configured: bool,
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
    guest_logs: Vec<(char, String, String)>,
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
            activity_stack: Vec::new(),
            lifecycle: LifecycleState::None,
            touch: TouchTracker::new(),
            keys: KeyTracker::new(),
            event_clock: Instant::now(),
            services_pushed: None,
            clipboard_version_seen: 0,
            services_unavailable: false,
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
            host_draws_cutout: false,
            device_name: "Pixel 7".to_owned(),
            api_level: 33,
            device_info_configured: false,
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
            guest_logs: Vec::new(),
        }
    }

    /// Record a live guest/engine logcat entry (capped at 128 entries).
    pub fn emit_log(&mut self, level: char, tag: &str, msg: impl Into<String>) {
        if self.guest_logs.len() >= 128 {
            self.guest_logs.remove(0);
        }
        self.guest_logs.push((level, tag.to_string(), msg.into()));
    }

    /// Drain pending guest/engine logcat entries for host `Inspektor Developer`.
    pub fn drain_logs(&mut self) -> Vec<(char, String, String)> {
        std::mem::take(&mut self.guest_logs)
    }

    pub fn set_instance_dir(&mut self, dir: PathBuf) {
        let state_path = sensors::existing_settings_path(&dir);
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
            self.sensors.save_to(
                &sensors::settings_path(dir),
                self.dark_mode,
                self.volume_level,
            );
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

    /// Era skin for the current SDK level. Every surface (launcher,
    /// shade, lock screen, nav) derives its look from this, so
    /// switching SDK re-skins the whole guest automatically.
    pub fn skin(&self) -> gfx::skin::AndroidSkin {
        gfx::skin::AndroidSkin::for_api(self.api_level)
    }

    pub fn set_device_info(&mut self, name: impl Into<String>, api_level: u32) {
        let sdk_changed = self.device_info_configured && api_level != self.api_level;
        self.device_name = name.into();
        self.api_level = api_level;
        self.device_info_configured = true;
        if sdk_changed {
            let skin = self.skin();
            self.show_toast(format!("Android {} · {}", skin.release, skin.era));
        }
    }

    /// Tell the guest whether the host chrome draws the punch-hole
    /// camera (bezel visible in the simulator window). When true the
    /// status bar is drawn with `draw_cutout = false`, so exactly one
    /// camera is visible; when false (bezel off, headless) the guest
    /// draws the cutout itself on portrait phones.
    pub fn set_host_draws_cutout(&mut self, host_draws: bool) {
        self.host_draws_cutout = host_draws;
    }

    pub fn host_draws_cutout(&self) -> bool {
        self.host_draws_cutout
    }

    /// Whether the guest status bar owns the punch-hole cutout.
    fn guest_draws_cutout(&self) -> bool {
        !self.host_draws_cutout && !self.device_name.contains("Tablet") && self.width < self.height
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
        let scale = self
            .animation_scales()
            .effective_animator(self.sensors.slow_animations);
        if scale > 0.001 {
            self.anim.snapshot_from = self.take_clean_snapshot();
            self.anim.theme_fade = Some(Transition::start_with(
                220,
                anim::Easing::Standard,
                scale,
            ));
        }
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
        self.sync_system_services();
        self.save_state();
        self.show_toast(format!("GPS: {name}"));
    }

    pub fn cycle_network(&mut self) {
        self.sensors.network = self.sensors.network.next();
        self.qs_airplane = self.sensors.network == sensors::NetworkMode::Offline;
        self.sync_system_services();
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
        let scale = self
            .animation_scales()
            .effective_animator(self.sensors.slow_animations);
        self.sensors.bio_feedback = Some((matched, Instant::now()));
        if matched && self.locked {
            self.anim.snapshot_from = self.capture_screen_snapshot();
            self.locked = false;
            self.anim.unlock_fade = Some(Transition::start_with(
                280,
                anim::Easing::EmphasizedDecelerate,
                scale,
            ));
            self.chime(880.0, 90);
            self.show_toast("Biometric Match");
        } else {
            self.anim.bio_shake = Some(Transition::start_with(
                360,
                anim::Easing::Linear,
                scale,
            ));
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
        self.emit_log('I', "NotificationMgr", format!("{app}: {title}"));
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

    fn begin_app_enter_anim(&mut self) {
        let scale = self
            .animation_scales()
            .effective_window(self.sensors.slow_animations);
        if scale <= 0.001 {
            return;
        }
        self.anim.snapshot_from = self.take_clean_snapshot();
        let (w, h) = (self.width as f32, self.height as f32);
        let (ax, ay) = self
            .sensors
            .last_tap
            .map(|(x, y, _)| (x, y))
            .unwrap_or((w * 0.5, h * 0.5));
        let sz = 56.0;
        self.anim.app_anchor = Some(anim::AnchorRect {
            x: (ax - sz * 0.5).clamp(0.0, (w - sz).max(0.0)),
            y: (ay - sz * 0.5).clamp(0.0, (h - sz).max(0.0)),
            w: sz,
            h: sz,
            radius: 22.0,
        });
        self.anim.app_enter = Some(Transition::start_with(
            320,
            anim::Easing::EmphasizedDecelerate,
            scale,
        ));
    }

    fn begin_app_exit_anim(&mut self) {
        let scale = self
            .animation_scales()
            .effective_window(self.sensors.slow_animations);
        if scale <= 0.001 {
            return;
        }
        self.anim.snapshot_from = self.take_clean_snapshot();
        self.anim.app_exit = Some(Transition::start_with(
            260,
            anim::Easing::EmphasizedAccelerate,
            scale,
        ));
    }

    fn begin_activity_slide(&mut self, forward: bool) {
        let scale = self
            .animation_scales()
            .effective_transition(self.sensors.slow_animations);
        if scale <= 0.001 {
            return;
        }
        self.anim.snapshot_from = self.take_clean_snapshot();
        self.anim.activity_forward = forward;
        self.anim.activity_slide = Some(Transition::start_with(
            260,
            anim::Easing::Emphasized,
            scale,
        ));
    }

    fn enter_system_screen(&mut self, screen: SystemScreen, title: &str, id: &str) {
        self.begin_app_enter_anim();
        self.background_activity();
        self.capture_current_recent();
        self.system_screen = screen;
        self.stop_webcam_if_not_camera();
        self.launcher_mode = false;
        self.show_recents = false;
        self.quick_settings = false;
        self.shade.stage = ShadeStage::Closed;
        self.apps.drawer_open = false;
        self.apps.search_active = false;
        self.emit_log('I', "ActivityTaskManager", format!("Displayed {id} ({title})"));
        self.apps.context_menu = None;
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

    fn open_settings_page(&mut self, page: SettingsPage) {
        self.open_settings();
        self.apps.settings_page = page;
    }

    fn open_clock_tab(&mut self, tab: ClockTab) {
        self.apps.clock_tab = tab;
        self.open_clock();
    }

    /// Open the app drawer (same state as the swipe-up gesture).
    pub fn open_drawer(&mut self) {
        self.apps.drawer_open = true;
        self.apps.drawer_scroll = 0.0;
        self.anim.drawer_slide = Some(Transition::start(220, self.sensors.slow_animations));
    }

    /// Route a home/drawer/recents target id. The `sys:*` shortcut ids
    /// (see `home::BUILTIN_HOME_APPS`) open existing shell surfaces:
    /// Clock tabs, Settings pages, shade, drawer, recents, or an
    /// appearance action with a toast. None of them is a fake app.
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
            "sys:weather" => {
                let msg = format!("{}°C · {}", self.sensors.weather_c, self.sensors.gps_label);
                self.show_toast(msg);
            }
            "sys:alarms" => self.open_clock_tab(ClockTab::Alarm),
            "sys:timer" => self.open_clock_tab(ClockTab::Timer),
            "sys:stopwatch" => self.open_clock_tab(ClockTab::Stopwatch),
            "sys:display" => self.open_settings_page(SettingsPage::Display),
            "sys:sound" => self.open_settings_page(SettingsPage::Sound),
            "sys:battery" => self.open_settings_page(SettingsPage::Battery),
            "sys:network" => self.open_settings_page(SettingsPage::Network),
            "sys:developer" => self.open_settings_page(SettingsPage::Developer),
            "sys:wallpaper" => self.cycle_wallpaper(),
            "sys:theme" => self.toggle_dark_mode(),
            "sys:notifications" => self.open_notifications_shade(),
            "sys:controls" => self.toggle_quick_settings(),
            "sys:recents" => self.show_recents(),
            "sys:all-apps" => self.open_drawer(),
            "sys:call-log" => self.open_phone(),
            "sys:downloads" => self.open_files(),
            "sys:screenshots" => self.open_gallery(),
            "sys:history" => self.open_browser(),
            other if other.starts_with("apk:") => {
                let pkg = &other[4..];
                let _ = self.launch_package(pkg);
            }
            _ => {}
        }
    }

    pub fn toggle_power_lock(&mut self) {
        let scale = self
            .animation_scales()
            .effective_window(self.sensors.slow_animations);
        let prev = if scale > 0.001 {
            self.capture_screen_snapshot()
        } else {
            None
        };
        self.locked = !self.locked;
        if self.locked {
            self.anim.snapshot_from = prev;
            self.anim.power_fade = Some(Transition::start_with(
                240,
                anim::Easing::StandardAccelerate,
                scale,
            ));
            self.background_activity();
            self.webcam = None;
        } else {
            self.anim.snapshot_from = prev;
            self.anim.unlock_fade = Some(Transition::start_with(
                280,
                anim::Easing::EmphasizedDecelerate,
                scale,
            ));
            if self.activity_handle.is_some()
                && !self.launcher_mode
                && self.system_screen == SystemScreen::None
            {
                if let Err(e) = self.foreground_activity() {
                    eprintln!("[engine] unlock lifecycle failed: {e}");
                }
            }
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

    pub fn animation_scales(&self) -> anim::AnimationScales {
        anim::AnimationScales {
            window: self.sensors.window_anim_scale,
            transition: self.sensors.transition_anim_scale,
            animator: self.sensors.animator_duration_scale,
            reduce_motion: self.sensors.reduce_motion,
        }
    }

    /// Start the cold-boot NyawitDroid emblem pulse & reveal animation.
    pub fn start_boot_animation(&mut self) {
        let scale = self
            .animation_scales()
            .effective_window(self.sensors.slow_animations);
        if scale > 0.001 {
            self.anim.boot_anim = Some(Transition::start_with(
                950,
                anim::Easing::EmphasizedDecelerate,
                scale,
            ));
        }
    }

    /// Snapshot the current rendered guest screen into an offscreen buffer
    /// for compositor transitions (icon-to-window morph, predictive back,
    /// activity push/pop, theme crossfade).
    pub fn capture_screen_snapshot(&self) -> Option<gfx::Framebuffer> {
        self.vm.framebuffer().cloned()
    }

    fn take_clean_snapshot(&mut self) -> Option<gfx::Framebuffer> {
        self.anim.ripples.clear();
        self.capture_screen_snapshot()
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
            let (d, v) = self.sensors.load_from(&sensors::existing_settings_path(&dir));
            if let Some(dm) = d {
                self.dark_mode = dm;
            }
            if let Some(vl) = v {
                self.volume_level = vl;
            }
            changed = true;
        }
        let adb_file = inbox.join("adb_commands.queue");
        if let Ok(text) = std::fs::read_to_string(&adb_file) {
            let _ = std::fs::remove_file(&adb_file);
            for line in text.lines() {
                if self.apply_live_adb_command(line) {
                    changed = true;
                }
            }
        }
        changed
    }

    /// Execute one live command forwarded by the ADB sidecar directly on
    /// this running `DeviceSession` so Android Studio / `adb` actions
    /// animate immediately inside the simulator window.
    pub fn apply_live_adb_command(&mut self, raw: &str) -> bool {
        let line = raw.trim();
        if line.is_empty() {
            return false;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts[0] {
            "reload_apps" => {
                self.reload_installed_apps();
                true
            }
            "launch" if parts.len() >= 2 => self.launch_package(parts[1]).is_ok(),
            "tap" if parts.len() >= 3 => {
                if let (Ok(x), Ok(y)) = (parts[1].parse::<f32>(), parts[2].parse::<f32>()) {
                    let _ = self.tap(x, y);
                    true
                } else {
                    false
                }
            }
            "swipe" if parts.len() >= 5 => {
                if let (Ok(x0), Ok(y0), Ok(x1), Ok(y1)) = (
                    parts[1].parse::<f32>(),
                    parts[2].parse::<f32>(),
                    parts[3].parse::<f32>(),
                    parts[4].parse::<f32>(),
                ) {
                    let _ = self.swipe(x0, y0, x1, y1);
                    true
                } else {
                    false
                }
            }
            "key" if parts.len() >= 2 => {
                match parts[1].to_ascii_lowercase().as_str() {
                    "home" | "3" | "keycode_home" => self.press_home(),
                    "back" | "4" | "keycode_back" => {
                        let _ = self.press_back();
                    }
                    "recents" | "187" | "keycode_app_switch" => self.show_recents(),
                    "power" | "26" | "keycode_power" => self.toggle_power_lock(),
                    "volup" | "24" | "keycode_volume_up" => self.volume_up(),
                    "voldown" | "25" | "keycode_volume_down" => self.volume_down(),
                    "enter" | "66" | "keycode_enter" => self.submit_enter(),
                    _ => return false,
                }
                true
            }
            "text" => {
                let txt = line.strip_prefix("text").unwrap_or("").trim_start();
                if txt.is_empty() {
                    return false;
                }
                for ch in txt.chars() {
                    self.text_input(ch);
                }
                true
            }
            "dark" if parts.len() >= 2 => {
                if let Ok(want_dark) = parts[1].parse::<bool>() {
                    if self.dark_mode != want_dark {
                        self.toggle_dark_mode();
                    }
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// Re-scan `<instance_dir>/apps/*.apk` and register any newly installed
    /// packages (used after `adb install` completes in the sidecar).
    pub fn reload_installed_apps(&mut self) {
        let Some(dir) = self.instance_dir.clone() else {
            return;
        };
        if let Ok(apps) = list_installed_apps(&dir) {
            for app in apps {
                let exists = self
                    .installed
                    .iter()
                    .any(|a| a.info.package == app.info.package);
                if !exists {
                    let label = app
                        .info
                        .application_label
                        .clone()
                        .unwrap_or_else(|| app.info.package.clone());
                    self.add_installed(app);
                    self.show_toast(format!("Installed {label}"));
                }
            }
        }
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        let m = msg.into();
        self.emit_log('D', "Toast", m.clone());
        self.toast = Some((m, Instant::now()));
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
        let running = self
            .installed
            .iter()
            .find(|a| a.info.package == pkg)
            .and_then(|a| a.info.launchable_activity.clone());
        if running.is_some()
            && self.activity_class.is_some()
            && self.lifecycle != LifecycleState::None
            && self.activity_class.as_deref().is_some_and(|c| {
                running
                    .as_deref()
                    .is_some_and(|r| c.contains(&r.replace('.', "/")))
            })
        {
            self.destroy_activity();
            self.launcher_mode = true;
            self.system_screen = SystemScreen::None;
        }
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

    // -------------------------------------------------------------------
    // Activity lifecycle, input streams, and system services.
    //
    // The shell owns gestures and simulated device state; this section
    // turns them into what Android would deliver to the app: ordered
    // MotionEvent/KeyEvent streams, the full onCreate..onDestroy
    // lifecycle, and location/network/clipboard state readable through
    // framework system services (Context.getSystemService).
    // -------------------------------------------------------------------

    /// Uptime milliseconds, the timestamp basis for input events.
    fn now_ms(&self) -> i64 {
        self.event_clock.elapsed().as_millis() as i64
    }

    /// True when an APK activity is the foreground surface (not the
    /// launcher, a system screen, recents, the shade, or lock screen),
    /// i.e. when input streams belong to the app.
    pub fn app_foreground(&self) -> bool {
        self.activity_handle.is_some()
            && !self.launcher_mode
            && self.system_screen == SystemScreen::None
            && !self.locked
            && !self.show_recents
            && self.shade.stage == ShadeStage::Closed
            && !self.quick_settings
            && !self.apps.drawer_open
            && self.apps.context_menu.is_none()
    }

    pub fn lifecycle_state(&self) -> LifecycleState {
        self.lifecycle
    }

    /// Call one lifecycle callback on the activity behind `handle`.
    /// A callback the framework/app does not define at all (older
    /// framework dex without onStart/onPause/...) is a no-op, matching
    /// Android's empty default implementations; errors raised inside
    /// an actual override still propagate.
    fn call_lifecycle(&mut self, handle: u64, callback: LifecycleCallback) -> Result<()> {
        let act = vm::Value::Ref(self.vm.get_root(handle));
        let args: &[vm::Value] = match callback {
            LifecycleCallback::Create => &[act, vm::Value::Ref(0)],
            _ => &[act],
        };
        match self
            .vm
            .call_virtual(act, callback.method_name(), callback.signature(), args)
        {
            Ok(_) => Ok(()),
            Err(vm::VmError::UnsupportedMethod {
                name, signature, ..
            }) if name == callback.method_name() && signature == callback.signature() => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Drive the current activity to `target`, firing the Android
    /// callback sequence for the transition (see input::lifecycle_plan).
    fn drive_lifecycle(&mut self, target: LifecycleState) -> Result<()> {
        let Some(handle) = self.activity_handle else {
            return Ok(());
        };
        let Some(plan) = lifecycle_plan(self.lifecycle, target) else {
            return Ok(());
        };
        for callback in plan {
            self.call_lifecycle(handle, callback)?;
        }
        self.lifecycle = target;
        Ok(())
    }

    /// Cancel any in-flight touch stream / held keys toward the app,
    /// so backgrounding never leaves a stuck pointer or key behind.
    fn flush_input_to_app(&mut self) {
        let now = self.now_ms();
        let cancels = self.touch.cancel(now);
        for ev in cancels {
            let _ = self.dispatch_touch_event(ev);
        }
        for ev in self.keys.release_all(now) {
            let _ = self.dispatch_key_event(ev);
        }
    }

    /// onPause -> onStop (home, recents, lock, system screen over app).
    fn background_activity(&mut self) {
        if self.lifecycle == LifecycleState::Resumed {
            self.flush_input_to_app();
            if let Err(e) = self.drive_lifecycle(LifecycleState::Stopped) {
                eprintln!("[engine] background lifecycle failed: {e}");
            }
        }
    }

    /// onRestart -> onStart -> onResume for an already-created activity.
    fn foreground_activity(&mut self) -> Result<()> {
        self.sync_system_services();
        self.drive_lifecycle(LifecycleState::Resumed)
    }

    /// Full teardown of the current activity (finish, replacement,
    /// uninstall of the running app): pause/stop/destroy as needed,
    /// then release the handle. Caller fixes up shell navigation.
    fn destroy_activity(&mut self) {
        self.flush_input_to_app();
        if let Err(e) = self.drive_lifecycle(LifecycleState::Destroyed) {
            eprintln!("[engine] destroy lifecycle failed: {e}");
        }
        if let Some(handle) = self.activity_handle.take() {
            self.vm.unpin_root(handle);
        }
        self.activity_class = None;
        self.lifecycle = LifecycleState::None;
        // Swallow a finish() raised by the callbacks above.
        let _ = self.vm.consume_activity_finished();
    }

    /// Number of backgrounded Activities waiting behind the current one.
    pub fn activity_stack_len(&self) -> usize {
        self.activity_stack.len()
    }

    /// Push the current resumed Activity onto the back stack (stopped).
    pub fn push_current_activity(&mut self) {
        if let (Some(cls), Some(handle)) = (self.activity_class.take(), self.activity_handle.take()) {
            self.activity_handle = Some(handle);
            self.activity_class = Some(cls.clone());
            self.background_activity();
            self.activity_handle = None;
            self.activity_class = None;
            self.lifecycle = LifecycleState::None;
            self.activity_stack.push((cls, handle));
        }
    }

    /// If the app called finish() during dispatch, tear it down and
    /// either pop the previous Activity on the back stack (with Android
    /// horizontal slide-back animation) or return to the launcher.
    fn check_activity_finished(&mut self) -> bool {
        if self.activity_handle.is_some() && self.vm.consume_activity_finished() {
            self.destroy_activity();
            if let Some((prev_cls, prev_handle)) = self.activity_stack.pop() {
                self.begin_activity_slide(false);
                self.activity_class = Some(prev_cls);
                self.activity_handle = Some(prev_handle);
                self.lifecycle = LifecycleState::Stopped;
                self.launcher_mode = false;
                if let Err(e) = self.foreground_activity() {
                    eprintln!("[engine] back-stack resume failed: {e}");
                }
            } else {
                self.begin_app_exit_anim();
                self.launcher_mode = true;
            }
            self.show_recents = false;
            true
        } else {
            false
        }
    }

    /// Materialize one MotionEvent and deliver it to the activity
    /// (Activity.dispatchTouchEvent, falling back to the content view
    /// on framework dexes that predate it). Returns whether the app
    /// consumed the event.
    fn dispatch_touch_event(&mut self, ev: EngineTouchEvent) -> Result<bool> {
        let Some(handle) = self.activity_handle else {
            return Ok(false);
        };
        let event = self.make_motion_event(&ev)?;
        let Some(event) = event else {
            return Ok(false);
        };
        let event_handle = match event {
            vm::Value::Ref(r) if r != 0 => self.vm.pin_root(r),
            _ => return Ok(false),
        };
        let result = (|| -> Result<bool> {
            let act = vm::Value::Ref(self.vm.get_root(handle));
            let ev_ref = vm::Value::Ref(self.vm.get_root(event_handle));
            match self.vm.call_virtual(
                act,
                "dispatchTouchEvent",
                "(Landroid/view/MotionEvent;)Z",
                &[act, ev_ref],
            ) {
                Ok(ret) => Ok(matches!(ret, Some(vm::Value::Int(v)) if v != 0)),
                Err(vm::VmError::UnsupportedMethod { name, .. })
                    if name == "dispatchTouchEvent" =>
                {
                    // Older framework: deliver straight to content view.
                    let act_ref = self.vm.get_root(handle);
                    if let Some(vm::Value::Ref(view_ref)) =
                        self.vm.get_field_by_name(act_ref, "contentView")
                    {
                        if view_ref != 0 {
                            let view_handle = self.vm.pin_root(view_ref);
                            let view = vm::Value::Ref(self.vm.get_root(view_handle));
                            let ev_ref = vm::Value::Ref(self.vm.get_root(event_handle));
                            let ret = self.vm.call_virtual(
                                view,
                                "dispatchTouchEvent",
                                "(Landroid/view/MotionEvent;)Z",
                                &[view, ev_ref],
                            );
                            self.vm.unpin_root(view_handle);
                            return Ok(matches!(ret?, Some(vm::Value::Int(v)) if v != 0));
                        }
                    }
                    Ok(false)
                }
                Err(e) => Err(e.into()),
            }
        })();
        self.vm.unpin_root(event_handle);
        let handled = result?;
        self.check_activity_finished();
        Ok(handled)
    }

    fn make_motion_event(&mut self, ev: &EngineTouchEvent) -> Result<Option<vm::Value>> {
        let f = |v: f32| vm::Value::Int(v.to_bits() as i32);
        if ev.action == TouchAction::Scroll {
            match self.vm.call_static(
                "Landroid/view/MotionEvent;",
                "obtainScroll",
                "(JFFF)Landroid/view/MotionEvent;",
                &[
                    vm::Value::Long(ev.event_time_ms),
                    f(ev.x),
                    f(ev.y),
                    f(ev.vscroll),
                ],
            ) {
                Ok(v) => return Ok(v),
                Err(vm::VmError::UnsupportedMethod { .. }) => return Ok(None),
                Err(e) => return Err(e.into()),
            }
        }
        // Full Android signature with stream timestamps; fall back to
        // the legacy (action, x, y) factory on older framework dexes.
        match self.vm.call_static(
            "Landroid/view/MotionEvent;",
            "obtain",
            "(JJIFFI)Landroid/view/MotionEvent;",
            &[
                vm::Value::Long(ev.down_time_ms),
                vm::Value::Long(ev.event_time_ms),
                vm::Value::Int(ev.action.android_code()),
                f(ev.x),
                f(ev.y),
                vm::Value::Int(0),
            ],
        ) {
            Ok(v) => Ok(v),
            Err(vm::VmError::UnsupportedMethod { name, .. }) if name == "obtain" => {
                Ok(self.vm.call_static(
                    "Landroid/view/MotionEvent;",
                    "obtain",
                    "(IFF)Landroid/view/MotionEvent;",
                    &[vm::Value::Int(ev.action.android_code()), f(ev.x), f(ev.y)],
                )?)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Deliver a validated touch stream; returns true if the app
    /// consumed the final event.
    fn dispatch_touch_stream(&mut self, events: Vec<EngineTouchEvent>) -> Result<bool> {
        let mut handled = false;
        for ev in events {
            handled = self.dispatch_touch_event(ev)?;
        }
        Ok(handled)
    }

    /// Live touch stream entry points for presenters that report
    /// pointer motion as it happens. When a shell surface is in front
    /// they return Ok(false) and the shell keeps the gesture (tap /
    /// swipe APIs); when the app is foreground the full
    /// down/move/up/cancel stream reaches it with coordinates/times.
    pub fn touch_down(&mut self, x: f32, y: f32) -> Result<bool> {
        if !self.app_foreground() {
            return Ok(false);
        }
        self.sensors.last_tap = Some((x, y, Instant::now()));
        let events = self.touch.feed(TouchAction::Down, x, y, self.now_ms());
        self.dispatch_touch_stream(events)
    }

    pub fn touch_move(&mut self, x: f32, y: f32) -> Result<bool> {
        if !self.touch.is_active() {
            return Ok(false);
        }
        let events = self.touch.feed(TouchAction::Move, x, y, self.now_ms());
        self.dispatch_touch_stream(events)
    }

    pub fn touch_up(&mut self, x: f32, y: f32) -> Result<bool> {
        if !self.touch.is_active() {
            return Ok(false);
        }
        let events = self.touch.feed(TouchAction::Up, x, y, self.now_ms());
        self.dispatch_touch_stream(events)
    }

    pub fn touch_cancel(&mut self) -> Result<bool> {
        let events = self.touch.cancel(self.now_ms());
        if events.is_empty() {
            return Ok(false);
        }
        self.dispatch_touch_stream(events)
    }

    pub fn is_touch_active(&self) -> bool {
        self.touch.is_active()
    }

    /// Deliver one KeyEvent to the activity. Ok(None) means the
    /// framework dex predates KeyEvent dispatch (caller may fall back
    /// to legacy behavior such as calling onBackPressed directly).
    fn dispatch_key_event(&mut self, ev: EngineKeyEvent) -> Result<Option<bool>> {
        let Some(handle) = self.activity_handle else {
            return Ok(Some(false));
        };
        let event = match self.vm.instantiate("Landroid/view/KeyEvent;") {
            Ok(v) => v,
            Err(vm::VmError::ClassNotFound(_)) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let event_handle = match event {
            vm::Value::Ref(r) if r != 0 => self.vm.pin_root(r),
            _ => return Ok(Some(false)),
        };
        let result = (|| -> Result<Option<bool>> {
            let ev_ref = vm::Value::Ref(self.vm.get_root(event_handle));
            match self.vm.call_virtual(
                ev_ref,
                "<init>",
                "(JJIIIII)V",
                &[
                    ev_ref,
                    vm::Value::Long(ev.down_time_ms),
                    vm::Value::Long(ev.event_time_ms),
                    vm::Value::Int(ev.action.android_code()),
                    vm::Value::Int(ev.key_code),
                    vm::Value::Int(ev.repeat_count),
                    vm::Value::Int(ev.meta_state),
                    vm::Value::Int(ev.unicode_char),
                ],
            ) {
                Ok(_) => {}
                Err(vm::VmError::UnsupportedMethod { name, .. }) if name == "<init>" => {
                    return Ok(None)
                }
                Err(e) => return Err(e.into()),
            }
            let act = vm::Value::Ref(self.vm.get_root(handle));
            let ev_ref = vm::Value::Ref(self.vm.get_root(event_handle));
            match self.vm.call_virtual(
                act,
                "dispatchKeyEvent",
                "(Landroid/view/KeyEvent;)Z",
                &[act, ev_ref],
            ) {
                Ok(ret) => Ok(Some(matches!(ret, Some(vm::Value::Int(v)) if v != 0))),
                Err(vm::VmError::UnsupportedMethod { name, .. }) if name == "dispatchKeyEvent" => {
                    Ok(None)
                }
                Err(e) => Err(e.into()),
            }
        })();
        self.vm.unpin_root(event_handle);
        let handled = result?;
        self.check_activity_finished();
        Ok(handled)
    }

    /// Key press toward the foreground app, with auto-repeat tracking:
    /// repeated key_down of a held key increments repeatCount.
    pub fn key_down(&mut self, key_code: i32, unicode_char: i32) -> Result<bool> {
        if !self.app_foreground() {
            return Ok(false);
        }
        let ev = self.keys.down(key_code, unicode_char, 0, self.now_ms());
        Ok(self.dispatch_key_event(ev)?.unwrap_or(false))
    }

    pub fn key_up(&mut self, key_code: i32) -> Result<bool> {
        let Some(ev) = self.keys.up(key_code, 0, self.now_ms()) else {
            return Ok(false);
        };
        Ok(self.dispatch_key_event(ev)?.unwrap_or(false))
    }

    /// One complete key press (down + up) toward the foreground app.
    fn press_key_to_app(&mut self, key_code: i32, unicode_char: i32) -> Result<bool> {
        let down = self.key_down(key_code, unicode_char)?;
        let up = self.key_up(key_code)?;
        Ok(down || up)
    }

    // ---- system services (location / network / clipboard) ----

    /// Push shell state into the framework SystemServices holder when
    /// it changed, and pull back clipboard text the app wrote. Called
    /// before launch/foreground/draw so the app always reads current
    /// values and listeners fire on change. A framework dex that
    /// predates system services disables this silently (logged once).
    pub fn sync_system_services(&mut self) {
        if self.services_unavailable {
            return;
        }
        let snapshot = SystemServicesSnapshot::from_shell(&self.sensors, &self.apps.clipboard);
        let changes = snapshot.changes_since(self.services_pushed.as_ref());
        if changes.any() {
            match self.push_system_services(&snapshot, changes) {
                Ok(()) => self.services_pushed = Some(snapshot),
                // Older framework dex without the services holder:
                // disable pushes instead of failing every frame.
                Err(EngineError::Vm(
                    vm::VmError::UnsupportedMethod { .. } | vm::VmError::ClassNotFound(_),
                )) => {
                    eprintln!("[engine] system services unavailable (framework dex too old)");
                    self.services_unavailable = true;
                    return;
                }
                // An app listener threw; the holder state was still
                // updated, so record the snapshot and keep going.
                Err(e) => {
                    eprintln!("[engine] system services listener failed: {e}");
                    self.services_pushed = Some(snapshot);
                }
            }
        }
        self.pull_app_clipboard();
    }

    fn push_system_services(
        &mut self,
        snapshot: &SystemServicesSnapshot,
        changes: input::ServiceChanges,
    ) -> Result<()> {
        const HOLDER: &str = "Landroid/os/SystemServices;";
        if changes.location {
            let wall_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            self.vm.call_static(
                HOLDER,
                "updateLocation",
                "(DDDFIJ)V",
                &[
                    vm::Value::Double(snapshot.latitude),
                    vm::Value::Double(snapshot.longitude),
                    vm::Value::Double(snapshot.altitude_m),
                    vm::Value::Int(snapshot.accuracy_m.to_bits() as i32),
                    vm::Value::Int(snapshot.provider_code),
                    vm::Value::Long(wall_ms),
                ],
            )?;
        }
        if changes.network {
            self.vm.call_static(
                HOLDER,
                "updateNetwork",
                "(IZZ)V",
                &[
                    vm::Value::Int(snapshot.network_type),
                    vm::Value::Int(snapshot.network_connected as i32),
                    vm::Value::Int(snapshot.network_metered as i32),
                ],
            )?;
        }
        if changes.clipboard {
            self.vm
                .call_static(HOLDER, "beginClipboardUpdate", "()V", &[])?;
            for unit in snapshot.clipboard.encode_utf16() {
                self.vm.call_static(
                    HOLDER,
                    "appendClipboardChar",
                    "(I)V",
                    &[vm::Value::Int(unit as i32)],
                )?;
            }
            if let Some(vm::Value::Long(version)) =
                self.vm
                    .call_static(HOLDER, "commitClipboardUpdate", "()J", &[])?
            {
                self.clipboard_version_seen = version;
            }
        }
        Ok(())
    }

    /// If the app wrote the clipboard (version moved past our own
    /// pushes), adopt its text as the shell clipboard.
    fn pull_app_clipboard(&mut self) {
        const HOLDER: &str = "Landroid/os/SystemServices;";
        let version = match self.vm.call_static(HOLDER, "clipboardVersion", "()J", &[]) {
            Ok(Some(vm::Value::Long(v))) => v,
            Ok(_) => return,
            Err(_) => {
                self.services_unavailable = true;
                return;
            }
        };
        if version == self.clipboard_version_seen {
            return;
        }
        self.clipboard_version_seen = version;
        let len = match self.vm.call_static(HOLDER, "clipboardLength", "()I", &[]) {
            Ok(Some(vm::Value::Int(n))) if n >= 0 => n as usize,
            _ => return,
        };
        let mut units = Vec::with_capacity(len);
        for i in 0..len {
            match self.vm.call_static(
                HOLDER,
                "clipboardCharAt",
                "(I)I",
                &[vm::Value::Int(i as i32)],
            ) {
                Ok(Some(vm::Value::Int(u))) => units.push(u as u16),
                _ => return,
            }
        }
        let text = String::from_utf16_lossy(&units);
        if text != self.apps.clipboard {
            self.apps.clipboard = text;
            // Keep the pushed snapshot in step so we do not echo the
            // app's own clipboard back at it as a shell change.
            if let Some(pushed) = &mut self.services_pushed {
                pushed.clipboard = self.apps.clipboard.clone();
            }
        }
    }

    pub fn launch_package(&mut self, package: &str) -> Result<String> {
        // Recents cards key apps by launchable activity name while
        // launcher entries key by package; accept either.
        let bytes = self
            .installed
            .iter()
            .find(|a| {
                a.info.package == package || a.info.launchable_activity.as_deref() == Some(package)
            })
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
        // Relaunching the already-created activity brings it back to
        // the front (onRestart/onStart/onResume) instead of creating
        // a second instance, like tapping its launcher icon on Android.
        if self.activity_handle.is_some()
            && self.activity_class.as_deref() == Some(activity_class.as_str())
            && self.lifecycle != LifecycleState::Destroyed
        {
            self.launcher_mode = false;
            self.show_recents = false;
            self.system_screen = SystemScreen::None;
            self.apps.drawer_open = false;
            self.foreground_activity()?;
            return Ok(activity_name);
        }
        // Single-activity task model: a different app replaces the
        // current one, which is paused/stopped/destroyed first.
        if self.activity_handle.is_some() {
            self.destroy_activity();
        }
        self.native_libs = load_apk_native_libs(&apk_bytes)?;
        self.vm.load_native_libs_from_apk(&apk_bytes);
        for lib in &self.native_libs {
            if let Err(e) = self.vm.call_jni_on_load(&lib.name, 0x1234, 0) {
                eprintln!("[ndk] JNI_OnLoad for {} not invoked: {e}", lib.name);
            }
        }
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
        // Location/network/clipboard must already read correctly from
        // inside onCreate, so push shell state before lifecycle runs.
        self.sync_system_services();
        self.activity_handle = Some(act_handle);
        self.activity_class = Some(activity_class);
        self.lifecycle = LifecycleState::None;
        let init_res = (|| -> Result<()> {
            let a = vm::Value::Ref(self.vm.get_root(act_handle));
            self.vm.call_virtual(a, "<init>", "()V", &[a])?;
            // onCreate -> onStart -> onResume.
            self.drive_lifecycle(LifecycleState::Resumed)
        })();
        if let Err(e) = init_res {
            self.activity_handle = None;
            self.activity_class = None;
            self.lifecycle = LifecycleState::None;
            self.vm.unpin_root(act_handle);
            return Err(e);
        }
        self.begin_app_enter_anim();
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
        // Foreground app receives a real KeyEvent down/up pair with
        // the unicode character, like a hardware keyboard / IME commit.
        if self.app_foreground() {
            let code = key_code_for_char(ch).unwrap_or(0);
            if let Err(e) = self.press_key_to_app(code, ch as i32) {
                eprintln!("[engine] key dispatch failed: {e}");
            }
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
        if self.app_foreground() {
            if let Err(e) = self.press_key_to_app(keycode::DEL, 0) {
                eprintln!("[engine] key dispatch failed: {e}");
            }
            return;
        }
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
        if self.app_foreground() {
            if let Err(e) = self.press_key_to_app(keycode::ENTER, '\n' as i32) {
                eprintln!("[engine] key dispatch failed: {e}");
            }
            return;
        }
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
        if self.app_foreground() {
            // Wheel/trackpad scroll reaches the app as ACTION_SCROLL
            // at screen center; Android's AXIS_VSCROLL is negative
            // when scrolling content down.
            let now = self.now_ms();
            let ev = EngineTouchEvent {
                action: TouchAction::Scroll,
                x: self.width as f32 * 0.5,
                y: self.height as f32 * 0.5,
                down_time_ms: now,
                event_time_ms: now,
                pointer_id: 0,
                vscroll: -delta_y,
            };
            if let Err(e) = self.dispatch_touch_event(ev) {
                eprintln!("[engine] scroll dispatch failed: {e}");
            }
            return;
        }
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
        // Publish to the app's ClipboardManager first; a foreground
        // app then also receives the text as key input (paste into
        // the focused field), shell surfaces keep the old behavior.
        self.sync_system_services();
        for ch in text.chars() {
            if ch != '\r' && ch != '\n' {
                self.text_input(ch);
            }
        }
        self.show_toast("Pasted");
    }

    pub fn copy_clipboard(&mut self) -> String {
        // Adopt any clipboard text the app set before reporting.
        self.sync_system_services();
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
        if self.app_foreground() {
            // Held press: DOWN, a MOVE at the same spot after the
            // long-press timeout, then UP, so apps can implement
            // long-press from the stream timing.
            let start = self.now_ms();
            let events = synthesize_swipe(x, y, x, y, start, 500, 1);
            let _ = self.touch.feed(TouchAction::Down, x, y, start);
            let _ = self.touch.feed(TouchAction::Up, x, y, start + 500);
            if let Err(e) = self.dispatch_touch_stream(events) {
                eprintln!("[engine] long-press dispatch failed: {e}");
            }
            return;
        }
        if self.locked || !self.launcher_mode || self.show_recents {
            return;
        }
        if let Some(item) = self.home_hit(x, y) {
            let (target_id, is_apk) = match item.kind {
                gfx::home::HomeItemKind::Builtin => (
                    home::BUILTIN_HOME_APPS[item.source_index]
                        .target_id
                        .to_owned(),
                    false,
                ),
                gfx::home::HomeItemKind::Installed => (
                    format!("apk:{}", self.installed[item.source_index].info.package),
                    true,
                ),
            };
            self.apps.context_menu = Some(ContextMenu {
                app_label: item.label,
                target_id,
                x,
                y,
                is_apk,
            });
        }
    }

    // -----------------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------------

    pub fn draw_frame(&mut self) -> Result<&gfx::Framebuffer> {
        // Location/network/clipboard changes made anywhere in the
        // shell (quick settings, sensors panel, paste) reach the app
        // before the next frame; app clipboard writes are pulled back.
        self.sync_system_services();
        let scales = self.animation_scales();
        self.anim
            .tick(Instant::now(), scales, self.sensors.slow_animations);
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
                let skin = self.skin();
                if let Some(fb) = self.vm.framebuffer_mut() {
                    draw_app_drawer(fb, w, h, dark, &self.apps, &self.installed, p, &skin);
                }
            }
            if self.quick_settings || self.shade.stage != ShadeStage::Closed {
                if self.shade.stage == ShadeStage::Closed {
                    self.shade.stage = ShadeStage::QuickSettings;
                }
                let t = self.anim.shade_progress();
                let (w, h) = (self.width as f32, self.height as f32);
                let dark = self.dark_mode;
                let skin = self.skin();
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
                        &skin,
                    );
                }
            } else if self.shade.has_active_heads_up() {
                let w = self.width as f32;
                let dark = self.dark_mode;
                let skin = self.skin();
                if let Some(fb) = self.vm.framebuffer_mut() {
                    draw_heads_up(fb, w, dark, &self.shade, &skin);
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

        // Compositor-grade snapshot transitions (Icon-to-Window Morph,
        // Window-to-Icon Minimize, Activity Push/Pop, Unlock, Power, Theme).
        self.apply_compositor_transitions();

        // Predictive back live rounded-window preview + spring chevron pill.
        if self.anim.back_peek > 0.02 {
            self.anim.ripples.clear();
            let (w, h) = (self.width as f32, self.height as f32);
            let p = self.anim.back_peek;
            let from_left = self.anim.back_from_left;
            if let Some(fb) = self.vm.framebuffer_mut() {
                let live = fb.clone();
                fb.clear(0xFF0A_0D14);
                let s = 1.0 - 0.10 * p;
                let dw = w * s;
                let dh = h * s;
                let shift = if from_left { 26.0 * p } else { -26.0 * p };
                let dx = (w - dw) * 0.5 + shift;
                let dy = (h - dh) * 0.5;
                fb.blit_layer_transformed(&live, dx, dy, dw, dh, 28.0 * p, 1.0, 0.08 * p);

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

        // Material 3 ink touch ripples
        if !self.anim.ripples.is_empty() {
            let now = Instant::now();
            if let Some(fb) = self.vm.framebuffer_mut() {
                for r in &self.anim.ripples {
                    if let Some((rad, alpha)) = r.state_at(now) {
                        fb.draw_ripple(r.x, r.y, rad, alpha, r.color);
                    }
                }
            }
        }

        // Boot animation overlay (pulsing ring + NyawitDroid emblem fading into Home).
        if let Some(tr) = &self.anim.boot_anim {
            let raw = tr.raw();
            let fade = if raw < 0.72 {
                1.0
            } else {
                (1.0 - (raw - 0.72) / 0.28).clamp(0.0, 1.0)
            };
            let (w, h) = (self.width as f32, self.height as f32);
            let accent = self.skin().accent;
            if let Some(fb) = self.vm.framebuffer_mut() {
                let bg_a = ((255.0 * fade) as u32) << 24;
                fb.fill_rect(0.0, 0.0, w, h, bg_a | 0x000A_0D14);
                let pulse = (raw * std::f32::consts::TAU * 1.5).sin().abs();
                let ring_r = 34.0 + pulse * 10.0;
                let ring_a = ((180.0 * fade) as u32) << 24;
                fb.stroke_circle(w * 0.5, h * 0.46, ring_r, 3.0, ring_a | (accent & 0x00FF_FFFF));
                let title = "NyawitDroid";
                let tw = fb.measure_text(title, 20.0);
                let fg_a = ((255.0 * fade) as u32) << 24;
                fb.draw_text(title, (w - tw) * 0.5, h * 0.46 + 68.0, 20.0, fg_a | 0x00FF_FFFF);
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
        let skin = self.skin();
        let api_level = self.api_level;
        let wallpaper_id = self.sensors.wallpaper_id;
        let draw_cutout = self.guest_draws_cutout();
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
            fb.fill_skin_wallpaper(dark, &skin, wallpaper_id);
        }
        draw_status_bar_ex(
            fb,
            w,
            true,
            dark || aod,
            draw_cutout,
            &self.sensors,
            clock,
            api_level,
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
                skin.notif_radius,
                if dark { 0x44181C26 } else { 0x66FFFFFF },
            );
            fb.draw_text(&n.title, 42.0, h * 0.48 + 21.0, 12.0, fg);
            fb.draw_text(&n.body, 42.0, h * 0.48 + 38.0, 10.5, fg_muted);
        }

        // Charging glow pill on lock screen when connected to power.
        if self.sensors.battery_charging && !aod {
            let ch_txt = format!("Charging · {}%", self.sensors.battery_pct);
            let cw = fb.measure_text(&ch_txt, 11.5);
            let cy = h - 134.0;
            fb.fill_round_rect_alpha((w - cw - 24.0) * 0.5, cy - 14.0, cw + 24.0, 22.0, 11.0, 0x3322_C55E);
            fb.stroke_round_rect((w - cw - 24.0) * 0.5, cy - 14.0, cw + 24.0, 22.0, 11.0, 1.0, 0x9922_C55E);
            fb.draw_text(&ch_txt, (w - cw) * 0.5, cy + 1.0, 11.5, 0xFF86_EFAC);
        }

        // Under-display fingerprint unlock ring (bio match pulse / fail shake!)
        let shake_dx = match &self.anim.bio_shake {
            Some(tr) => {
                let t = tr.raw();
                (t * std::f32::consts::TAU * 3.0).sin() * 10.0 * (1.0 - t)
            }
            None => 0.0,
        };
        let fpx = w * 0.5 + shake_dx;
        let fpy = h - 92.0;
        let ring_col = match &self.sensors.bio_feedback {
            Some((ok, at)) if at.elapsed().as_secs_f32() < 1.0 => {
                if *ok {
                    0xFF22C55E
                } else {
                    0xFFEF4444
                }
            }
            _ => (skin.accent & 0x00FF_FFFF) | 0xAA00_0000,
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
        fb.fill_round_rect_alpha(
            w * 0.5 - skin.nav_pill_width * 0.5,
            h - 10.0,
            skin.nav_pill_width,
            4.0,
            2.0,
            fg_muted,
        );
    }

    fn apply_compositor_transitions(&mut self) {
        let Some(from) = self.anim.snapshot_from.as_ref() else {
            return;
        };
        let (w, h) = (self.width as f32, self.height as f32);
        let app_enter = self.anim.app_enter.as_ref().map(Transition::eased);
        let app_exit = self.anim.app_exit.as_ref().map(Transition::eased);
        let activity = self.anim.activity_slide.as_ref().map(Transition::eased);
        let unlock = self.anim.unlock_fade.as_ref().map(Transition::eased);
        let power = self.anim.power_fade.as_ref().map(Transition::eased);
        let theme = self.anim.theme_fade.as_ref().map(Transition::eased);
        let page_slide = self.anim.page_slide.as_ref().map(Transition::eased);
        let page_dir = self.anim.page_from_offset;
        let anchor = self.anim.app_anchor;
        let forward = self.anim.activity_forward;
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };

        if let Some(p) = app_enter {
            // Icon-to-Window Morph: zoom the new app out of the tapped icon anchor
            // over the gently zoomed & dimmed previous screen.
            let new_layer = fb.clone();
            let a = anchor.unwrap_or(anim::AnchorRect {
                x: w * 0.35,
                y: h * 0.35,
                w: w * 0.3,
                h: h * 0.3,
                radius: 26.0,
            });
            let bg_scale = 1.0 + 0.05 * p;
            let bw = w * bg_scale;
            let bh = h * bg_scale;
            fb.blit_layer_transformed(from, (w - bw) * 0.5, (h - bh) * 0.5, bw, bh, 0.0, 1.0, 0.28 * p);
            let dx = a.x + (0.0 - a.x) * p;
            let dy = a.y + (0.0 - a.y) * p;
            let dw = a.w + (w - a.w) * p;
            let dh = a.h + (h - a.h) * p;
            let r = a.radius * (1.0 - p);
            let alpha = (p * 1.4).clamp(0.0, 1.0);
            fb.blit_layer_transformed(&new_layer, dx, dy, dw, dh, r, alpha, 0.0);
        } else if let Some(p) = app_exit {
            // Window-to-Icon Minimize: shrink and fade previous app toward bottom-center.
            let s = 1.0 - 0.32 * p;
            let dw = w * s;
            let dh = h * s;
            let dx = (w - dw) * 0.5;
            let dy = (h - dh) * 0.5 + 36.0 * p;
            fb.blit_layer_transformed(from, dx, dy, dw, dh, 28.0 * p, 1.0 - p, 0.12 * p);
        } else if let Some(p) = activity {
            // Horizontal Android Activity Push/Pop transition.
            let new_layer = fb.clone();
            let dir = if forward { 1.0 } else { -1.0 };
            let old_dx = -dir * w * 0.12 * p;
            fb.blit_layer_transformed(from, old_dx, 0.0, w, h, 0.0, 1.0, 0.22 * p);
            let new_dx = dir * w * 0.24 * (1.0 - p);
            fb.blit_layer_transformed(&new_layer, new_dx, 0.0, w, h, 0.0, (p * 1.25).clamp(0.0, 1.0), 0.0);
        } else if let Some(p) = unlock {
            // Unlock fade + subtle scale zoom-in for Home.
            let new_layer = fb.clone();
            let ns = 0.94 + 0.06 * p;
            let nw = w * ns;
            let nh = h * ns;
            fb.clear(0xFF05_070C);
            fb.blit_layer_transformed(&new_layer, (w - nw) * 0.5, (h - nh) * 0.5, nw, nh, 0.0, 1.0, 0.0);
            let ls = 1.0 + 0.04 * p;
            let lw = w * ls;
            let lh = h * ls;
            fb.blit_layer_transformed(from, (w - lw) * 0.5, (h - lh) * 0.5, lw, lh, 0.0, 1.0 - p, 0.0);
        } else if let Some(p) = power {
            // Power screen-off shrink & fade.
            let s = 1.0 - 0.04 * p;
            let dw = w * s;
            let dh = h * s;
            fb.blit_layer_transformed(from, (w - dw) * 0.5, (h - dh) * 0.5, dw, dh, 10.0 * p, 1.0 - p, 0.45 * p);
        } else if let Some(p) = theme {
            // Smooth Dark <-> Light crossfade.
            fb.blit_layer_transformed(from, 0.0, 0.0, w, h, 0.0, 1.0 - p, 0.0);
        } else if let Some(p) = page_slide {
            // Smooth horizontal Home page slide with icons + labels moving together.
            let new_layer = fb.clone();
            let old_dx = -page_dir * w * p;
            let new_dx = page_dir * w * (1.0 - p);
            fb.clear(0xFF0A_0D14);
            fb.blit_layer_transformed(from, old_dx, 0.0, w, h, 0.0, 1.0, 0.0);
            fb.blit_layer_transformed(&new_layer, new_dx, 0.0, w, h, 0.0, 1.0, 0.0);
        }
    }

    fn draw_volume_hud(&mut self) {
        let elapsed = match &self.volume_hud_at {
            Some(at) if at.elapsed().as_secs_f32() < 2.0 => at.elapsed().as_secs_f32(),
            _ => {
                self.volume_hud_at = None;
                return;
            }
        };
        let enter_t = (elapsed / 0.16).clamp(0.0, 1.0);
        let exit_t = ((2.0 - elapsed) / 0.22).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - enter_t).powi(3);
        let vis = ease.min(exit_t);
        let slide_x = (1.0 - vis) * 48.0;
        let vol = self.volume_level as f32 / 15.0;
        let (w, h) = (self.width as f32, self.height as f32);
        let dark = self.dark_mode;
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };
        let px = w - 54.0 + slide_x;
        let py = (h - 190.0) * 0.5;
        let bg_a = ((0xEE as f32 * vis) as u32) << 24;
        let stroke_a = ((0x33 as f32 * vis) as u32) << 24;
        fb.fill_round_rect_alpha(
            px,
            py,
            40.0,
            190.0,
            20.0,
            bg_a | if dark { 0x00181C26 } else { 0x00F1F5F9 },
        );
        fb.stroke_round_rect(
            px,
            py,
            40.0,
            190.0,
            20.0,
            1.0,
            stroke_a | if dark { 0x00FFFFFF } else { 0x00000000 },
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
        let (msg, elapsed) = match &self.toast {
            Some((msg, at)) if at.elapsed().as_secs_f32() < 2.2 => {
                (msg.clone(), at.elapsed().as_secs_f32())
            }
            _ => {
                self.toast = None;
                return;
            }
        };
        let w = self.width as f32;
        let h = self.height as f32;
        let on_home_phone = self.is_launcher() && w < 600.0;
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };
        // Smooth Android bottom toast: fade + rise in (180ms), fade + drop out (220ms).
        let enter_t = (elapsed / 0.18).clamp(0.0, 1.0);
        let exit_t = ((2.2 - elapsed) / 0.22).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - enter_t).powi(3);
        let alpha = ease.min(exit_t);
        let rise = (1.0 - ease) * 10.0;
        let tw = fb.measure_text(&msg, 11.5);
        let pw = (tw + 28.0).min(w - 28.0);
        let px = (w - pw) * 0.5;
        let base_y = if on_home_phone {
            h - 166.0
        } else {
            h - NAV_BAR_H - 44.0
        };
        let py = base_y + rise;
        let bg_a = (0xEB as f32 * alpha) as u32;
        let stroke_a = (0x33 as f32 * alpha) as u32;
        let fg_a = (0xFF as f32 * alpha) as u32;
        fb.fill_round_rect_alpha(
            px,
            py,
            pw,
            28.0,
            14.0,
            (bg_a << 24) | 0x0011_1318,
        );
        fb.stroke_round_rect(
            px,
            py,
            pw,
            28.0,
            14.0,
            0.8,
            (stroke_a << 24) | 0x00FF_FFFF,
        );
        fb.draw_text(
            &msg,
            (w - tw) * 0.5,
            py + 18.0,
            11.5,
            (fg_a << 24) | 0x00FF_FFFF,
        );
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
        let skin = self.skin();
        let api_level = self.api_level;
        let draw_cutout = self.guest_draws_cutout();
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };
        draw_status_bar_ex(
            fb,
            w,
            false,
            dark,
            draw_cutout,
            &self.sensors,
            clock,
            api_level,
        );
        draw_nav_bar(fb, w, h, dark, self.sensors.nav_mode, &skin);
    }

    /// Merged home entries (built-ins first, installed APKs after).
    fn home_items(&self) -> Vec<gfx::home::HomeItem> {
        let labels: Vec<String> = self
            .installed
            .iter()
            .map(|app| {
                app.info
                    .application_label
                    .clone()
                    .unwrap_or_else(|| app.info.package.clone())
            })
            .collect();
        home::home_items(&labels)
    }

    fn draw_launcher_frame(&mut self, clock: &LocalClock) {
        let show_recents = self.show_recents;
        let dark = self.dark_mode;
        let (w, h) = (self.width, self.height);
        let (wf, hf) = (w as f32, h as f32);
        let fg = gfx::home::home_label_color(dark);
        let fg_muted = if dark { 0xCCFFFFFF } else { 0xAA0F172A };
        let glass_bg = if dark { 0x2EFFFFFF } else { 0x88FFFFFF };
        let glass_border = if dark { 0x44FFFFFF } else { 0x99FFFFFF };
        let draw_cutout = self.guest_draws_cutout();
        let layout = gfx::home::HomeLayout::compute(wf, hf);
        let items = self.home_items();
        let (page, offset) = home::clamp_home_page(&layout, items.len(), self.apps.home_page);
        self.apps.home_page = page;
        let page_count = home::home_page_count(&layout, items.len());
        let search_query = if self.apps.search_active && !self.apps.search_query.is_empty() {
            format!("{}|", self.apps.search_query)
        } else {
            self.apps.search_query.clone()
        };
        let search_active = self.apps.search_active;
        let skin = self.skin();
        let api_level = self.api_level;
        let wallpaper_id = self.sensors.wallpaper_id;

        self.vm.begin_frame_hidpi(
            w,
            h,
            self.render_scale,
            if dark { 0xFF0A0C1A } else { 0xFFEBF1FF },
        );
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };
        fb.fill_skin_wallpaper(dark, &skin, wallpaper_id);
        draw_status_bar_ex(
            fb,
            wf,
            true,
            dark,
            draw_cutout,
            &self.sensors,
            clock,
            api_level,
        );

        if show_recents {
            draw_recents_carousel(fb, wf, hf, dark, &self.apps);
            draw_nav_bar(fb, wf, hf, dark, self.sensors.nav_mode, &skin);
            return;
        }

        // At-a-glance widget in the band the home layout reserves
        // between the status bar and the grid. Android 13 sage theme
        // uses Reference Image 2's clean date + weather block.
        let date_str = clock.short_date();
        if skin.api == 33 || skin.api == 36 {
            fb.draw_text(&date_str, 24.0, 62.0, 21.5, 0xFFFF_FFFF);
            fb.fill_circle(30.0, 81.0, 4.6, 0xE6FF_FFFF);
            let wx = format!("{}°C · {}", self.sensors.weather_c, self.sensors.gps_label);
            fb.draw_text(&wx, 42.0, 85.0, 12.5, 0xDCFF_FFFF);
        } else if skin.glance_big_clock {
            let time_str = self
                .sensors
                .override_time
                .clone()
                .unwrap_or_else(|| clock.hh_mm());
            fb.draw_text(&time_str, 20.0, 70.0, 42.0, fg);
            let sub = format!(
                "{} · {}°C · {}",
                date_str, self.sensors.weather_c, self.sensors.gps_label
            );
            fb.draw_text(&sub, 21.0, 88.0, 11.5, fg_muted);
        } else {
            fb.draw_text(&date_str, 20.0, 58.0, 20.0, fg);
            fb.fill_circle(26.0, 76.0, 5.5, 0xFFFBBF24);
            let wx = format!("{}°C · {}", self.sensors.weather_c, self.sensors.gps_label);
            fb.draw_text(&wx, 38.0, 80.0, 13.0, fg_muted);
        }
        if wf >= 380.0 && skin.api != 33 && skin.api != 36 {
            let api_tag = format!("{} · API {}", self.device_name, self.api_level);
            let atw = fb.measure_text(&api_tag, 10.5);
            fb.fill_round_rect_alpha(wf - atw - 30.0, 44.0, atw + 18.0, 22.0, 11.0, glass_bg);
            fb.stroke_round_rect(
                wf - atw - 30.0,
                44.0,
                atw + 18.0,
                22.0,
                11.0,
                0.8,
                glass_border,
            );
            fb.draw_text(&api_tag, wf - atw - 21.0, 59.0, 10.5, fg);
        }

        // Dense grid from the shared home layout: built-ins and
        // installed APKs together, one page at a time. The same
        // layout drives tap/long-press hit-testing below.
        let page_items = &items[offset..];
        gfx::home::draw_home_grid(
            fb,
            &layout,
            page_items,
            dark,
            |fb, item, cx, cy, r| match item.kind {
                gfx::home::HomeItemKind::Builtin => {
                    let builtin = &home::BUILTIN_HOME_APPS[item.source_index];
                    draw_builtin_icon(
                        fb,
                        cx,
                        cy,
                        r,
                        builtin.color,
                        builtin.kind,
                        builtin.label,
                        &skin,
                    );
                }
                gfx::home::HomeItemKind::Installed => {
                    let app = &self.installed[item.source_index];
                    match self.icons.get(&app.info.package).and_then(|o| o.as_ref()) {
                        Some((iw, ih, pixels)) => {
                            fb.draw_bitmap_scaled(
                                pixels,
                                *iw,
                                *ih,
                                cx - r,
                                cy - r,
                                r * 2.0,
                                r * 2.0,
                            );
                        }
                        None => {
                            gfx::skin::draw_icon_shape(fb, cx, cy + 1.5, r, 0x3300_0000, &skin);
                            gfx::skin::draw_icon_shape(fb, cx, cy, r, skin.accent, &skin);
                            draw_app_glyph(fb, cx, cy, 99, &item.label, 0xFFFFFFFF);
                        }
                    }
                }
            },
        );

        if wf >= 600.0 {
            // Tablet/landscape keeps the floating taskbar; the grid
            // above still pages through every entry.
            draw_tablet_taskbar(fb, wf, hf, dark, &skin);
        } else {
            gfx::home::draw_search_and_dock(fb, &layout, dark, &search_query, &skin);
            if search_active {
                let s = layout.search;
                fb.stroke_round_rect(s.x, s.y, s.w, s.h, s.h * 0.5, 1.4, skin.accent);
            }
            for (slot, &index) in home::DOCK_HOME_INDICES.iter().enumerate() {
                let builtin = &home::BUILTIN_HOME_APPS[index];
                let Some((sx, iy)) = layout.dock_slot_center(slot as u32) else {
                    continue;
                };
                if skin.api == 33 || skin.api == 36 {
                    draw_sage_dock_icon(fb, sx, iy + 6.0, 22.0, builtin.kind, builtin.label);
                } else {
                    draw_builtin_icon(
                        fb,
                        sx,
                        iy,
                        20.0,
                        builtin.color,
                        builtin.kind,
                        builtin.label,
                        &skin,
                    );
                    let lw = fb.measure_text(builtin.label, 9.5);
                    fb.draw_text(builtin.label, sx - lw * 0.5, layout.dock.y + 58.0, 9.5, fg);
                }
            }
        }

        // Page dots when the entries span more than one page.
        if page_count > 1 {
            let dots_y = if wf >= 600.0 {
                hf - 80.0
            } else {
                layout.search.y - 14.0
            };
            let total_w = page_count as f32 * 14.0 - 6.0;
            for i in 0..page_count {
                let cx = wf * 0.5 - total_w * 0.5 + i as f32 * 14.0 + 4.0;
                let (r, color) = if i == page {
                    (4.0, fg)
                } else {
                    (3.0, fg_muted)
                };
                fb.fill_circle(cx, dots_y, r, color);
            }
        }

        // Gesture indicator pill, width from the era skin.
        fb.fill_round_rect_alpha(
            wf * 0.5 - skin.nav_pill_width * 0.5,
            hf - 8.5,
            skin.nav_pill_width,
            4.0,
            2.0,
            if dark { 0xCCFFFFFF } else { 0x880F172A },
        );
    }

    /// Home entry under (`x`, `y`) on the current page, resolved
    /// through the same `HomeLayout` the renderer drew with.
    fn home_hit(&mut self, x: f32, y: f32) -> Option<gfx::home::HomeItem> {
        let layout = gfx::home::HomeLayout::compute(self.width as f32, self.height as f32);
        let items = self.home_items();
        let (page, offset) = home::clamp_home_page(&layout, items.len(), self.apps.home_page);
        self.apps.home_page = page;
        let index = layout.hit_test(x, y, items.len().saturating_sub(offset))?;
        items.into_iter().nth(offset + index)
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
        // Horizontal swipe on Home → next/previous home page, so
        // entries beyond the first page (including installed APKs on
        // small screens) stay reachable from the grid itself.
        if self.launcher_mode
            && !self.show_recents
            && !self.apps.drawer_open
            && dx.abs() > 70.0
            && dx.abs() > dy.abs() * 1.5
        {
            let layout = gfx::home::HomeLayout::compute(w, h);
            let count = self.home_items().len();
            let pages = home::home_page_count(&layout, count);
            let (page, _) = home::clamp_home_page(&layout, count, self.apps.home_page);
            let next_page = if dx < 0.0 {
                (page + 1).min(pages - 1)
            } else {
                page.saturating_sub(1)
            };
            if next_page != page {
                let scale = self
                    .animation_scales()
                    .effective_transition(self.sensors.slow_animations);
                if scale > 0.001 {
                    self.anim.snapshot_from = self.take_clean_snapshot();
                    self.anim.page_from_offset = if dx < 0.0 { 1.0 } else { -1.0 };
                    self.anim.page_slide = Some(Transition::start_with(
                        260,
                        anim::Easing::EmphasizedDecelerate,
                        scale,
                    ));
                }
                self.apps.home_page = next_page;
            }
            return Ok(None);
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
            self.open_drawer();
            return Ok(None);
        }
        // No shell gesture claimed it: the swipe belongs to the app
        // as a full down/move/up stream with interpolated positions
        // and timestamps (previously it was dropped entirely).
        if self.app_foreground() {
            let distance = dx.hypot(dy);
            let (duration, steps) = swipe_timing(distance);
            let start = self.now_ms();
            let events = synthesize_swipe(x0, y0, x1, y1, start, duration, steps);
            let _ = self.touch.feed(TouchAction::Down, x0, y0, start);
            let _ = self.touch.feed(TouchAction::Up, x1, y1, start + duration);
            self.dispatch_touch_stream(events)?;
        }
        Ok(None)
    }

    pub fn tap(&mut self, x: f32, y: f32) -> Result<Option<NavAction>> {
        let w = self.width as f32;
        let h = self.height as f32;
        self.sensors.last_tap = Some((x, y, Instant::now()));
        let r_scale = self
            .animation_scales()
            .effective_animator(self.sensors.slow_animations);
        let r_col = if self.dark_mode {
            0xFFFFFFFF
        } else {
            0xFF0F172A
        };
        self.anim.spawn_ripple(x, y, 30.0, r_col, r_scale);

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
                    274.0
                } else if matches!(self.skin().qs_style, gfx::skin::QsStyle::CompactTiles) {
                    388.0f32.min(h * 0.80)
                } else {
                    378.0f32.min(h * 0.78)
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
                // Footer bar buttons (Settings / Power)
                let footer_top = target_h - 46.0;
                if y >= footer_top && y <= target_h - 8.0 {
                    if x >= w - 104.0 && x <= w - 68.0 {
                        self.open_settings();
                    } else if x >= w - 58.0 && x <= w - 22.0 {
                        self.toggle_power_lock();
                    }
                    return Ok(None);
                }
                let cols: usize = if landscape { 4 } else { 2 };
                let gap = 10.0;
                let tw = (w - 44.0 - gap * (cols - 1) as f32) / cols as f32;
                let th = 48.0;
                if y >= 94.0 && y < footer_top {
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
                    self.begin_activity_slide(false);
                    self.apps.settings_page = SettingsPage::Root;
                    self.apps.settings_scroll = 0.0;
                    return Ok(None);
                }
                match self.apps.settings_page {
                    SettingsPage::Root => {
                        if y >= top && y < top + 336.0 {
                            let idx = ((y - top) / 56.0) as usize;
                            if idx < 5 {
                                self.begin_activity_slide(true);
                            }
                            match idx {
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
                        let row = ((y - top) / 48.0) as usize;
                        match row {
                            0 => self.sensors.show_fps_hud = !self.sensors.show_fps_hud,
                            1 => self.sensors.slow_animations = !self.sensors.slow_animations,
                            2 => self.sensors.reduce_motion = !self.sensors.reduce_motion,
                            3 => self.sensors.show_tap_points = !self.sensors.show_tap_points,
                            4 => self.sensors.layout_bounds = !self.sensors.layout_bounds,
                            5 => {
                                self.sensors.window_anim_scale =
                                    anim::next_anim_scale(self.sensors.window_anim_scale);
                            }
                            6 => {
                                self.sensors.transition_anim_scale =
                                    anim::next_anim_scale(self.sensors.transition_anim_scale);
                            }
                            7 => {
                                self.sensors.animator_duration_scale =
                                    anim::next_anim_scale(self.sensors.animator_duration_scale);
                            }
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
            // Search pill, dock, and grid all hit-test through the
            // same HomeLayout the renderer drew with.
            let layout = gfx::home::HomeLayout::compute(w, h);
            if w < 600.0 && layout.search.contains(x, y) {
                self.apps.search_active = true;
                return Ok(None);
            }
            self.apps.search_active = false;
            if w < 600.0 {
                if let Some(slot) = layout.dock_hit(x, y) {
                    let target =
                        home::BUILTIN_HOME_APPS[home::DOCK_HOME_INDICES[slot as usize]].target_id;
                    self.open_target_id(target);
                    return Ok(None);
                }
            }
            if let Some(item) = self.home_hit(x, y) {
                match item.kind {
                    gfx::home::HomeItemKind::Builtin => {
                        let target = home::BUILTIN_HOME_APPS[item.source_index].target_id;
                        self.open_target_id(target);
                    }
                    gfx::home::HomeItemKind::Installed => {
                        let bytes = self.installed[item.source_index].apk_bytes.clone();
                        self.launch_apk(bytes)?;
                    }
                }
            }
            return Ok(None);
        }

        if y >= h - NAV_BAR_H {
            return self.handle_nav_bar_tap(x, w);
        }
        if self.app_foreground() {
            // A tap is a short down/up stream (~60 ms) delivered to
            // the activity, not an instantaneous synthetic click.
            let start = self.now_ms();
            let mut events = self.touch.feed(TouchAction::Down, x, y, start);
            events.extend(self.touch.feed(TouchAction::Up, x, y, start + 60));
            self.dispatch_touch_stream(events)?;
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
            self.begin_activity_slide(false);
            self.apps.settings_page = SettingsPage::Root;
            self.apps.settings_scroll = 0.0;
            return Ok(());
        }
        if self.system_screen == SystemScreen::Gallery && self.apps.gallery_selected.is_some() {
            self.begin_activity_slide(false);
            self.apps.gallery_selected = None;
            self.apps.gallery_preview = None;
            return Ok(());
        }
        if self.system_screen == SystemScreen::Notes && self.apps.note_editing.is_some() {
            self.begin_activity_slide(false);
            self.apps.note_editing = None;
            return Ok(());
        }
        if self.system_screen != SystemScreen::None {
            self.begin_app_exit_anim();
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
        if self.activity_handle.is_some() {
            // Back is a KEYCODE_BACK down/up pair; the framework
            // Activity turns an unhandled BACK down into
            // onBackPressed(). Framework dexes predating KeyEvent
            // dispatch fall back to calling onBackPressed directly.
            let now = self.now_ms();
            let down = self.keys.down(keycode::BACK, 0, 0, now);
            let delivered = self.dispatch_key_event(down)?;
            if delivered.is_none() {
                if let Some(act_h) = self.activity_handle {
                    let act = vm::Value::Ref(self.vm.get_root(act_h));
                    self.vm.call_virtual(act, "onBackPressed", "()V", &[act])?;
                }
            }
            if let Some(up) = self.keys.up(keycode::BACK, 0, now + 40) {
                if self.activity_handle.is_some() {
                    let _ = self.dispatch_key_event(up)?;
                }
            }
            // finish() during back handling: pause/stop/destroy.
            self.check_activity_finished();
        }
        Ok(())
    }

    pub fn press_home(&mut self) {
        if !self.launcher_mode || self.system_screen != SystemScreen::None {
            self.begin_app_exit_anim();
        }
        self.apps.home_page = 0;
        self.background_activity();
        self.capture_current_recent();
        self.system_screen = SystemScreen::None;
        self.webcam = None;
        self.launcher_mode = true;
        self.show_recents = false;
        self.apps.drawer_open = false;
        self.apps.search_active = false;
        self.emit_log('I', "ActivityTaskManager", "HOME pressed");
        self.apps.context_menu = None;
        self.shade.stage = ShadeStage::Closed;
        self.quick_settings = false;
    }

    pub fn show_recents(&mut self) {
        self.background_activity();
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
