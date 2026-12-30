//! NyawitDroid device engine (Fase 3): a mini ActivityManager +
//! launcher + system bars on top of the VM.
//!
//! A `DeviceSession` owns one VM, the currently launched activity
//! (if any), the recents list, and the installed-apps table backing
//! the launcher grid. Drawing produces a `gfx::Framebuffer` (via the
//! VM's Canvas natives for app content, plus Rust-drawn system bars
//! and launcher). Input arrives as device-space taps; the navigation
//! bar region is handled here, the rest is dispatched into the
//! Android view hierarchy as MotionEvents.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub mod script;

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
}

const STATUS_BAR_H: f32 = 24.0;
const NAV_BAR_H: f32 = 32.0;
const DOCK_H: f32 = 76.0;
const LAUNCHER_COLS: u32 = 3;
const LAUNCHER_CELL_H: f32 = 118.0;

pub struct DeviceSession<W: Write> {
    vm: vm::Vm<W>,
    width: u32,
    height: u32,
    render_scale: f32,
    activity_class: Option<String>,
    activity_handle: Option<u64>,
    launcher_mode: bool,
    show_recents: bool,
    system_screen: SystemScreen,
    dark_mode: bool,
    device_name: String,
    api_level: u32,
    toast: Option<(String, Instant)>,
    recents: Vec<String>,
    installed: Vec<InstalledApp>,
    icons: HashMap<String, Option<(u32, u32, Vec<u32>)>>,
    native_libs: Vec<LoadedNativeLib>,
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
            activity_class: None,
            activity_handle: None,
            launcher_mode: true,
            show_recents: false,
            system_screen: SystemScreen::None,
            dark_mode: true,
            device_name: "Pixel 7".to_owned(),
            api_level: 33,
            toast: None,
            recents: Vec::new(),
            installed,
            icons,
            native_libs: Vec::new(),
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

    pub fn toggle_dark_mode(&mut self) {
        self.dark_mode = !self.dark_mode;
        let label = if self.dark_mode {
            "Dark Mode"
        } else {
            "Light Mode"
        };
        self.show_toast(label);
    }

    pub fn toggle_orientation(&mut self) -> (u32, u32) {
        std::mem::swap(&mut self.width, &mut self.height);
        let label = if self.width > self.height {
            "Landscape"
        } else {
            "Portrait"
        };
        self.show_toast(label);
        (self.width, self.height)
    }

    pub fn open_settings(&mut self) {
        self.system_screen = SystemScreen::Settings;
        self.launcher_mode = false;
        self.show_recents = false;
    }

    pub fn open_about(&mut self) {
        self.system_screen = SystemScreen::About;
        self.launcher_mode = false;
        self.show_recents = false;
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
        // replace existing same package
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

    /// Parse an APK, load its DEX(es) + resources into the VM, instantiate
    /// the launchable activity and run onCreate/onResume.
    pub fn launch_apk(&mut self, apk_bytes: Vec<u8>) -> Result<String> {
        let archive = apk::ApkArchive::parse(&apk_bytes)?;
        // Fase 5: load native libraries for host ABI (parse/relocate/report).
        self.native_libs = load_apk_native_libs(&apk_bytes)?;
        // Fase 5: also load into VM native executor for JNI symbol resolution.
        self.vm.load_native_libs_from_apk(&apk_bytes);
        // Fase 5: call JNI_OnLoad for each loaded native library.
        for lib in &self.native_libs {
            if let Err(e) = self.vm.call_jni_on_load(&lib.name, 0x1234, 0) {
                // JNI_OnLoad missing or not yet executable is not fatal on
                // this groundwork path; report and continue.
                eprintln!("[ndk] JNI_OnLoad for {} not invoked: {e}", lib.name);
            }
        }
        // ApkInfo stores dotted binary names (badging style); the VM
        // resolves classes by internal descriptor.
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
        if !self.recents.contains(&activity_name) {
            self.recents.push(activity_name.clone());
        }
        Ok(activity_name)
    }

    /// Render one frame (SpringBoard launcher, built-in system app, or running APK + system bars).
    pub fn draw_frame(&mut self) -> Result<&gfx::Framebuffer> {
        match self.system_screen {
            SystemScreen::Settings => self.draw_settings_frame(),
            SystemScreen::About => self.draw_about_frame(),
            SystemScreen::None => {
                if self.launcher_mode {
                    self.draw_launcher_frame();
                } else {
                    self.draw_activity_frame()?;
                }
            }
        }
        self.draw_toast_overlay();
        Ok(self.vm.framebuffer().expect("frame drawn"))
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
        let tw = fb.measure_text(&msg, 12.0);
        let pw = (tw + 28.0).min(w - 24.0);
        let px = (w - pw) * 0.5;
        let py = STATUS_BAR_H + 68.0;
        fb.fill_round_rect_alpha(px, py, pw, 28.0, 14.0, 0xD911_1318);
        fb.stroke_round_rect(px, py, pw, 28.0, 14.0, 0.8, 0x33FFFFFF);
        fb.draw_text(&msg, (w - tw) * 0.5, py + 18.0, 12.0, 0xFFFF_FFFF);
    }

    fn draw_activity_frame(&mut self) -> Result<()> {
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
        self.draw_system_bars();
        Ok(())
    }

    fn draw_status_bar(fb: &mut gfx::Framebuffer, w: f32, overlay_on_wallpaper: bool, dark: bool) {
        let fg = if overlay_on_wallpaper && !dark {
            0xFF0F172A
        } else {
            0xFFFFFFFF
        };
        if !overlay_on_wallpaper {
            fb.fill_rect(0.0, 0.0, w, STATUS_BAR_H, 0xFF202020);
        }
        fb.draw_text("12:00", 14.0, 16.0, 12.0, fg);
        // Subtle flagship camera / Dynamic Island pill in center.
        let pill_w = 72.0f32.min(w * 0.25);
        fb.fill_round_rect_alpha((w - pill_w) * 0.5, 4.0, pill_w, 16.0, 8.0, 0xE60B_0B0F);
        fb.fill_circle((w + pill_w) * 0.5 - 10.0, 12.0, 3.0, 0xFF1E_2A3A);
        // Signal bars
        for i in 0..4 {
            let bh = 4.0 + i as f32 * 2.5;
            let bx = w - 58.0 + i as f32 * 5.0;
            fb.fill_rect(bx, 17.0 - bh, bx + 3.0, 17.0, fg);
        }
        // Battery outline + charge fill
        let bat_border = if overlay_on_wallpaper && !dark {
            0xFF475569
        } else {
            0xFFAAAAAA
        };
        fb.fill_round_rect(w - 34.0, 7.0, 22.0, 10.0, 2.0, bat_border);
        fb.fill_round_rect(w - 32.0, 9.0, 16.0, 6.0, 1.0, 0xFF22C55E);
        fb.fill_rect(w - 11.0, 10.0, w - 9.0, 14.0, bat_border);
    }

    fn draw_system_bars(&mut self) {
        let (w, h) = (self.width as f32, self.height as f32);
        let dark = self.dark_mode;
        let Some(fb) = self.vm.framebuffer_mut() else {
            return;
        };
        Self::draw_status_bar(fb, w, false, dark);

        // Navigation bar (Back / Home / Recents + subtle home pill).
        let nav_y = h - NAV_BAR_H;
        fb.fill_rect(0.0, nav_y, w, h, 0xFF202020);
        for (i, label) in ["Back", "Home", "Recents"].iter().enumerate() {
            let zone_cx = w * (i as f32 + 0.5) / 3.0;
            let tw = fb.measure_text(label, 12.0);
            fb.draw_text(label, zone_cx - tw / 2.0, nav_y + 18.0, 12.0, 0xFFFFFFFF);
        }
        fb.fill_round_rect(w * 0.5 - 36.0, h - 7.0, 72.0, 3.0, 1.5, 0xFF666666);
    }

    fn launcher_origin_y(&self) -> f32 {
        if self.show_recents && !self.recents.is_empty() {
            96.0
        } else {
            56.0
        }
    }

    fn draw_settings_frame(&mut self) {
        let dark = self.dark_mode;
        let bg = if dark { 0xFF0E1117 } else { 0xFFF3F5FA };
        let card = if dark { 0xFF191D26 } else { 0xFFFFFFFF };
        let border = if dark { 0x26FFFFFF } else { 0x14000000 };
        let sep = if dark { 0xFF262C3A } else { 0xFFE6EAF2 };
        let fg = if dark { 0xFFF8FAFC } else { 0xFF10131A };
        let muted = if dark { 0xFF94A3B8 } else { 0xFF64748B };
        let accent = 0xFF6366F1;
        let w = self.width as f32;
        let dev_name = self.device_name.clone();
        let api = self.api_level;
        let orient = if self.width > self.height {
            "Landscape"
        } else {
            "Portrait"
        };
        let res_str = format!("{} × {}", self.width, self.height);

        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            fb.draw_text("Settings", 18.0, STATUS_BAR_H + 38.0, 26.0, fg);
            let card_x = 14.0;
            let card_w = w - 28.0;

            // Group 1: Material 3 Expressive toggle card
            let y1 = STATUS_BAR_H + 58.0;
            fb.fill_round_rect(card_x, y1, card_w, 108.0, 22.0, card);
            fb.stroke_round_rect(card_x, y1, card_w, 108.0, 22.0, 1.0, border);

            // Row 1: Dark Theme switch
            fb.fill_round_rect(card_x + 14.0, y1 + 14.0, 26.0, 26.0, 9.0, 0xFF4F46E5);
            fb.fill_circle(card_x + 27.0, y1 + 27.0, 6.0, 0xFFFFFFFF);
            fb.draw_text("Dark Theme", card_x + 50.0, y1 + 32.0, 14.0, fg);
            draw_m3_switch(fb, card_x + card_w - 60.0, y1 + 15.0, dark, accent);

            fb.fill_rect(
                card_x + 50.0,
                y1 + 54.0,
                card_x + card_w - 16.0,
                y1 + 55.0,
                sep,
            );

            // Row 2: Orientation
            fb.fill_round_rect(card_x + 14.0, y1 + 68.0, 26.0, 26.0, 9.0, 0xFF0891B2);
            fb.stroke_round_rect(card_x + 21.0, y1 + 74.0, 12.0, 14.0, 2.5, 1.6, 0xFFFFFFFF);
            fb.draw_text("Orientation", card_x + 50.0, y1 + 86.0, 14.0, fg);
            let otw = fb.measure_text(orient, 12.5);
            fb.fill_round_rect_alpha(
                card_x + card_w - otw - 30.0,
                y1 + 69.0,
                otw + 18.0,
                24.0,
                12.0,
                if dark { 0x3363_66F1 } else { 0x1F4F_46E5 },
            );
            fb.draw_text(
                orient,
                card_x + card_w - otw - 21.0,
                y1 + 85.0,
                12.5,
                if dark { 0xFFA5B4FC } else { 0xFF4F46E5 },
            );

            // Group 2: Device specifications
            let y2 = y1 + 124.0;
            let rows = [
                ("Device", dev_name.as_str(), 0xFF0EA5E9),
                ("Android", &format!("API {api}"), 0xFF10B981),
                ("Display", res_str.as_str(), 0xFFF59E0B),
                ("ADB", "localhost:5555", 0xFFEC4899),
            ];
            let h2 = rows.len() as f32 * 48.0;
            fb.fill_round_rect(card_x, y2, card_w, h2, 22.0, card);
            fb.stroke_round_rect(card_x, y2, card_w, h2, 22.0, 1.0, border);
            for (i, (k, v, chip)) in rows.iter().enumerate() {
                let ry = y2 + i as f32 * 48.0;
                if i > 0 {
                    fb.fill_rect(card_x + 50.0, ry, card_x + card_w - 16.0, ry + 1.0, sep);
                }
                fb.fill_round_rect(card_x + 14.0, ry + 12.0, 24.0, 24.0, 8.0, *chip);
                fb.fill_circle(card_x + 26.0, ry + 24.0, 4.0, 0xFFFFFFFF);
                fb.draw_text(k, card_x + 50.0, ry + 29.0, 13.5, fg);
                let vw = fb.measure_text(v, 13.0);
                fb.draw_text(v, card_x + card_w - 16.0 - vw, ry + 29.0, 13.0, muted);
            }
        }
        self.draw_system_bars();
    }

    fn draw_about_frame(&mut self) {
        let dark = self.dark_mode;
        let bg = if dark { 0xFF0E1117 } else { 0xFFF3F5FA };
        let card = if dark { 0xFF191D26 } else { 0xFFFFFFFF };
        let border = if dark { 0x26FFFFFF } else { 0x14000000 };
        let fg = if dark { 0xFFF8FAFC } else { 0xFF10131A };
        let muted = if dark { 0xFF94A3B8 } else { 0xFF64748B };
        let w = self.width as f32;
        let app_count = self.installed.len();
        let names: Vec<String> = self
            .installed
            .iter()
            .map(|a| {
                a.info
                    .application_label
                    .clone()
                    .unwrap_or_else(|| a.info.package.clone())
            })
            .collect();

        self.vm
            .begin_frame_hidpi(self.width, self.height, self.render_scale, bg);
        if let Some(fb) = self.vm.framebuffer_mut() {
            fb.draw_text("About Device", 18.0, STATUS_BAR_H + 38.0, 26.0, fg);
            let card_x = 14.0;
            let card_w = w - 28.0;
            let y1 = STATUS_BAR_H + 58.0;
            fb.fill_round_rect(card_x, y1, card_w, 138.0, 22.0, card);
            fb.stroke_round_rect(card_x, y1, card_w, 138.0, 22.0, 1.0, border);
            fb.fill_round_rect(card_x + 16.0, y1 + 16.0, 38.0, 38.0, 12.0, 0xFF0D9488);
            draw_info_icon(fb, card_x + 35.0, y1 + 35.0, 0xFFFFFFFF);
            fb.draw_text("NyawitDroid", card_x + 64.0, y1 + 34.0, 16.0, fg);
            fb.draw_text(
                "Material 3 Expressive · 2× HiDPI",
                card_x + 64.0,
                y1 + 52.0,
                11.5,
                muted,
            );
            fb.draw_text(
                "Runtime: Rust DEX VM + NDK/JNI + wgpu",
                card_x + 16.0,
                y1 + 84.0,
                12.0,
                muted,
            );
            fb.draw_text(
                &format!("Installed APKs: {app_count}"),
                card_x + 16.0,
                y1 + 104.0,
                12.5,
                fg,
            );
            fb.draw_text(
                "Drop any .apk onto the window to install",
                card_x + 16.0,
                y1 + 124.0,
                11.5,
                0xFF6366F1,
            );

            if !names.is_empty() {
                let y2 = y1 + 154.0;
                let h2 = 38.0 + names.len().min(6) as f32 * 26.0;
                fb.fill_round_rect(card_x, y2, card_w, h2, 22.0, card);
                fb.stroke_round_rect(card_x, y2, card_w, h2, 22.0, 1.0, border);
                fb.draw_text("Installed Apps", card_x + 16.0, y2 + 26.0, 13.5, fg);
                for (i, n) in names.iter().take(6).enumerate() {
                    fb.draw_text(
                        &format!("• {n}"),
                        card_x + 20.0,
                        y2 + 52.0 + i as f32 * 26.0,
                        12.0,
                        muted,
                    );
                }
            }
        }
        self.draw_system_bars();
    }

    fn draw_launcher_frame(&mut self) {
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
        fb.fill_aurora_wallpaper(dark);
        Self::draw_status_bar(fb, wf, true, dark);

        // Compact brand + API pill when APKs exist or recents open.
        if !self.installed.is_empty() || show_recents {
            fb.draw_text("NyawitDroid", 16.0, 44.0, 16.0, fg);
            let api_tag = format!("API {}", self.api_level);
            let atw = fb.measure_text(&api_tag, 10.5);
            fb.fill_round_rect_alpha(wf - atw - 30.0, 29.0, atw + 16.0, 19.0, 9.5, glass_bg);
            fb.stroke_round_rect(
                wf - atw - 30.0,
                29.0,
                atw + 16.0,
                19.0,
                9.5,
                0.8,
                glass_border,
            );
            fb.draw_text(&api_tag, wf - atw - 22.0, 42.0, 10.5, fg);
        }

        if show_recents {
            let mut y = 66.0;
            let card_h = 46.0 + self.recents.len().clamp(1, 3) as f32 * 18.0;
            fb.fill_round_rect_alpha(14.0, 54.0, wf - 28.0, card_h, 20.0, 0x660B_0F19);
            fb.stroke_round_rect(14.0, 54.0, wf - 28.0, card_h, 20.0, 0.9, 0x33FFFFFF);
            fb.draw_text("Recents", 26.0, y + 6.0, 12.5, 0xEEFFFFFF);
            y += 24.0;
            if self.recents.is_empty() {
                fb.draw_text("No recent apps", 26.0, y, 11.5, 0x99FFFFFF);
            } else {
                for name in self.recents.iter().take(3) {
                    fb.draw_text(&format!("• {name}"), 26.0, y, 11.5, 0xFFFFFFFF);
                    y += 18.0;
                }
            }
        }

        // Material 3 Expressive At-a-Glance Hero Clock + Empty-State card (0 APKs).
        if self.installed.is_empty() && !show_recents {
            let api_tag = format!("{} · API {}", self.device_name, self.api_level);
            let atw = fb.measure_text(&api_tag, 11.5);
            let pw = atw + 22.0;
            fb.fill_round_rect_alpha((wf - pw) * 0.5, 58.0, pw, 24.0, 12.0, glass_bg);
            fb.stroke_round_rect((wf - pw) * 0.5, 58.0, pw, 24.0, 12.0, 0.9, glass_border);
            fb.draw_text(&api_tag, (wf - atw) * 0.5, 74.0, 11.5, fg);

            // Expressive hero time display
            let time_str = "12:00";
            let ttw = fb.measure_text(time_str, 74.0);
            fb.draw_text(time_str, (wf - ttw) * 0.5, 162.0, 74.0, fg);
            let date_str = "Wed, Dec 30  ·  28°C Clear";
            let dtw = fb.measure_text(date_str, 13.0);
            fb.draw_text(date_str, (wf - dtw) * 0.5, 188.0, 13.0, fg_muted);

            // Floating glass card for instant drag-drop onboarding
            let card_w = (wf - 44.0).min(290.0);
            let card_x = (wf - card_w) * 0.5;
            let card_y = (hf - DOCK_H - 54.0) * 0.56;
            fb.fill_round_rect_alpha(card_x, card_y, card_w, 84.0, 24.0, glass_bg);
            fb.stroke_round_rect(card_x, card_y, card_w, 84.0, 24.0, 1.0, glass_border);
            let t1 = "Ready to Simulate";
            let t2 = "Drag & drop any .apk to install";
            let tw1 = fb.measure_text(t1, 15.0);
            let tw2 = fb.measure_text(t2, 11.5);
            fb.draw_text(t1, (wf - tw1) * 0.5, card_y + 36.0, 15.0, fg);
            fb.draw_text(t2, (wf - tw2) * 0.5, card_y + 58.0, 11.5, fg_muted);
        }

        // User-installed APK grid (starts at origin_y = 56.0).
        let cell_w = (w / LAUNCHER_COLS) as f32;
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
                    fb.draw_bitmap_scaled(pixels, *iw, *ih, icon_cx - 24.0, cy + 12.0, 48.0, 48.0);
                }
                None => {
                    fb.fill_round_rect_alpha(
                        icon_cx - 24.0,
                        cy + 15.0,
                        48.0,
                        48.0,
                        16.0,
                        0x38000000,
                    );
                    fb.fill_round_rect(icon_cx - 24.0, cy + 12.0, 48.0, 48.0, 16.0, 0xFF6366F1);
                    fb.stroke_round_rect(
                        icon_cx - 24.0,
                        cy + 12.0,
                        48.0,
                        48.0,
                        16.0,
                        0.9,
                        0x44FFFFFF,
                    );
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

        // Material 3 Expressive Floating Pill Search Bar above the Dock.
        let dock_margin = 14.0;
        let dock_w = wf - dock_margin * 2.0;
        let dock_y = hf - DOCK_H - 14.0;
        let search_y = dock_y - 50.0;
        fb.fill_round_rect_alpha(dock_margin, search_y, dock_w, 38.0, 19.0, glass_bg);
        fb.stroke_round_rect(dock_margin, search_y, dock_w, 38.0, 19.0, 0.9, glass_border);
        draw_search_icon(fb, dock_margin + 21.0, search_y + 19.0, fg);
        fb.draw_text(
            "Search apps & AI",
            dock_margin + 38.0,
            search_y + 24.0,
            12.5,
            fg_muted,
        );
        // Expressive AI/Lens accent dots on right side of pill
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

        // Glassmorphic Expressive Dock with crisp SDF vector icons.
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
        let dock_items: [(&str, u32, u32); 3] = [
            ("Settings", 0xFF475569, 0),
            ("About", 0xFF0D9488, 1),
            ("Recents", 0xFF6366F1, 2),
        ];
        let slot_w = dock_w / dock_items.len() as f32;
        for (i, (label, color, kind)) in dock_items.iter().enumerate() {
            let sx = dock_margin + (i as f32 + 0.5) * slot_w;
            let iy = dock_y + 8.0;
            fb.fill_round_rect_alpha(sx - 21.0, iy + 2.0, 42.0, 42.0, 14.0, 0x33000000);
            fb.fill_round_rect(sx - 21.0, iy, 42.0, 42.0, 14.0, *color);
            fb.stroke_round_rect(sx - 21.0, iy, 42.0, 42.0, 14.0, 0.9, 0x44FFFFFF);
            match kind {
                0 => draw_gear_icon(fb, sx, iy + 21.0, 0xFFFFFFFF),
                1 => draw_info_icon(fb, sx, iy + 21.0, 0xFFFFFFFF),
                _ => draw_recents_icon(fb, sx, iy + 21.0, 0xFFFFFFFF),
            }
            let lw = fb.measure_text(label, 10.0);
            fb.draw_text(label, sx - lw * 0.5, dock_y + 62.0, 10.0, fg);
        }

        // Crisp Gesture Home Indicator Pill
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

    /// Handle a tap in device coordinates. Returns the nav action taken,
    /// if any. In launcher mode, tapping an icon launches that app and the
    /// bottom Dock opens Settings / About / Recents.
    pub fn tap(&mut self, x: f32, y: f32) -> Result<Option<NavAction>> {
        let w = self.width as f32;
        let h = self.height as f32;

        // Built-in Settings interactive rows (aligned with 108px card)
        if self.system_screen == SystemScreen::Settings {
            if y >= h - NAV_BAR_H {
                return self.handle_nav_bar_tap(x, w);
            }
            let y1 = STATUS_BAR_H + 58.0;
            if y >= y1 && y < y1 + 54.0 {
                self.toggle_dark_mode();
            } else if y >= y1 + 54.0 && y < y1 + 108.0 {
                self.toggle_orientation();
            }
            return Ok(None);
        }

        if self.system_screen == SystemScreen::About {
            if y >= h - NAV_BAR_H {
                return self.handle_nav_bar_tap(x, w);
            }
            return Ok(None);
        }

        if self.launcher_mode {
            // Check bottom Dock taps first (Settings / About / Recents).
            let dock_y = h - DOCK_H - 12.0;
            if y >= dock_y && y <= h - 12.0 {
                let dock_margin = 14.0;
                let dock_w = w - dock_margin * 2.0;
                if x >= dock_margin && x <= dock_margin + dock_w {
                    let slot = ((x - dock_margin) / (dock_w / 3.0)) as usize;
                    match slot {
                        0 => self.open_settings(),
                        1 => self.open_about(),
                        _ => {
                            self.show_recents = !self.show_recents;
                        }
                    }
                    return Ok(None);
                }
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
        if y < STATUS_BAR_H {
            return Ok(None);
        }
        if let Some(act_h) = self.activity_handle {
            let act = self.vm.get_root(act_h);
            if let Some(vm::Value::Ref(view_ref)) = self.vm.get_field_by_name(act, "contentView") {
                if view_ref != 0 {
                    let view_h = self.vm.pin_root(view_ref);
                    for action in [0i32, 1i32] {
                        // ACTION_DOWN, ACTION_UP (floats travel as IEEE bits in Int slots)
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
        if self.system_screen != SystemScreen::None {
            self.system_screen = SystemScreen::None;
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
        self.system_screen = SystemScreen::None;
        self.launcher_mode = true;
        self.show_recents = false;
    }

    pub fn show_recents(&mut self) {
        self.system_screen = SystemScreen::None;
        self.launcher_mode = true;
        self.show_recents = true;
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

/// Headless boot: launch the APK's main activity, render
/// `opts.frame_count` frames (tapping once after the first frame if
/// requested), optionally write a PNG screenshot.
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

// ---------------------------------------------------------------------------
// Crisp SDF vector icon helpers (Material 3 Expressive aesthetic)
// ---------------------------------------------------------------------------

fn draw_m3_switch(fb: &mut gfx::Framebuffer, x: f32, y: f32, on: bool, accent: u32) {
    let track_col = if on { accent } else { 0xFFCBD5E1 };
    fb.fill_round_rect(x, y, 44.0, 24.0, 12.0, track_col);
    let thumb_cx = if on { x + 32.0 } else { x + 12.0 };
    fb.fill_circle(thumb_cx, y + 12.0, 9.0, 0xFFFFFFFF);
}

fn draw_gear_icon(fb: &mut gfx::Framebuffer, cx: f32, cy: f32, color: u32) {
    for i in 0..8 {
        let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
        let x0 = cx + ang.cos() * 6.5;
        let y0 = cy + ang.sin() * 6.5;
        let x1 = cx + ang.cos() * 10.2;
        let y1 = cy + ang.sin() * 10.2;
        fb.draw_line(x0, y0, x1, y1, 2.8, color);
    }
    fb.stroke_circle(cx, cy, 6.2, 2.6, color);
}

fn draw_info_icon(fb: &mut gfx::Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_circle(cx, cy, 9.5, 2.0, color);
    fb.fill_circle(cx, cy - 4.4, 1.4, color);
    fb.draw_line(cx, cy - 0.8, cx, cy + 5.2, 2.2, color);
}

fn draw_recents_icon(fb: &mut gfx::Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_round_rect(cx - 8.5, cy - 7.5, 13.0, 11.0, 3.0, 1.8, 0xAAFFFFFF);
    fb.fill_round_rect(cx - 4.5, cy - 3.5, 13.0, 11.0, 3.0, color);
}

fn draw_search_icon(fb: &mut gfx::Framebuffer, cx: f32, cy: f32, color: u32) {
    fb.stroke_circle(cx - 1.5, cy - 1.5, 5.2, 1.7, color);
    fb.draw_line(cx + 2.4, cy + 2.4, cx + 6.2, cy + 6.2, 1.8, color);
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
            // Skip non-ELF entries (e.g. metadata) but keep going.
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
