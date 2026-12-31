//! Pengelola Perangkat Virtual — faithful clean-room implementation of
//! the user's reference design (Image 3): sage-mint left sidebar shared
//! with the simulator window, pure white right canvas, deep forest-green
//! `#0B5D38` primary pill actions, segmented category pills, 2-column
//! device hardware cards with inner 3-column spec table (`Resolusi | RAM | ABI`),
//! bottom SDK Image banner, plus modal dialogs for creating and configuring
//! devices & managing installed APKs.

use crate::{ActivePresenter, SDK_PRESETS};
use gfx::chrome::{
    draw_form_icon, draw_sage_sidebar, ChromeRect, SidebarDevice,
};
use gfx::Framebuffer;

// Exact Sage / Forest / White palette from reference images 2 & 3
const BG_WHITE: u32 = 0xFFFF_FFFF;
const BG_SAGE_SOFT: u32 = 0xFFE8_F1EB;
const BG_MINT_PILL: u32 = 0xFFD5_F0DD;
const BORDER_SAGE: u32 = 0xFFC5_D7CB;
const BORDER_LIGHT: u32 = 0xFFD8_E4DC;
const INK: u32 = 0xFF14_231B;
const MUTED: u32 = 0xFF51_6459;
const FOREST: u32 = 0xFF0B_5D38;
const FOREST_HOVER: u32 = 0xFF09_4C2E;
const DANGER: u32 = 0xFFB9_1C1C;
const DANGER_BG: u32 = 0xFFFE_E2E2;

const SIDEBAR_W: f32 = 220.0;
const PAD: f32 = 24.0;
const MANAGER_APIS: [u32; 7] = [30, 31, 32, 33, 34, 35, 36];
const WALL_NAMES: [&str; 4] = ["Sage Silk", "Ocean", "Sunset", "Slate"];

#[derive(Debug, Clone)]
struct ManagerEntry {
    inst: device::DeviceInstance,
    is_default: bool,
    avd_name: Option<String>,
    has_play_store: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FilterTab {
    All,
    Phones,
    FoldTablet,
    Wear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModalTab {
    Config,
    Apps,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManagerAction {
    OpenCreate,
    OpenGallery,
    CloseModal,
    NewPresetPrev,
    NewPresetNext,
    NewApiPrev,
    NewApiNext,
    ConfirmCreate,
    Filter(FilterTab),
    SelectDevice(usize),
    OpenSettings(usize),
    BootDevice(usize),
    TabConfig,
    TabApps,
    UninstallApp(usize),
    DefApiPrev,
    DefApiNext,
    DefPresetPrev,
    DefPresetNext,
    ToggleDark,
    WallpaperPrev,
    WallpaperNext,
    BatteryMinus,
    BatteryPlus,
    ToggleCharging,
    CycleNetwork,
    CycleGps,
    VolMinus,
    VolPlus,
    CloneDevice,
    EraseSettings,
    DeleteDevice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManagerConfirm {
    EraseSettings,
    DeleteDevice,
}

#[derive(Debug, Clone)]
struct ManagerDraft {
    api: u32,
    preset_idx: usize,
    width: u32,
    height: u32,
    dpi: u32,
    ram_mb: u32,
    profile: device::DeviceProfile,
    dark: bool,
    vol: u8,
    sensors: engine::sensors::SensorState,
}

fn manager_entries(
    devices_dir: &std::path::Path,
    default_dir: &std::path::Path,
) -> Vec<ManagerEntry> {
    let default_inst = device::DeviceInstance::load_from_dir(default_dir).unwrap_or_else(|_| {
        device::DeviceInstance {
            name: "Pixel 9 Pro".to_string(),
            slug: device::slugify("Pixel 9 Pro"),
            api_level: 33,
            profile: device::DeviceProfile::Phablet,
            width: 412,
            height: 915,
            dpi: 420,
            ram_mb: 12288,
            dir: default_dir.to_path_buf(),
        }
    });
    let mut out = vec![ManagerEntry {
        inst: default_inst,
        is_default: true,
        avd_name: None,
        has_play_store: false,
    }];
    if let Ok(list) = device::DeviceManager::new(devices_dir).list() {
        for inst in list {
            out.push(ManagerEntry {
                inst,
                is_default: false,
                avd_name: None,
                has_play_store: false,
            });
        }
    }
    #[cfg(not(test))]
    if let Some(sdk) = crate::avd_backend::find_android_sdk() {
        for avd in crate::avd_backend::list_avds(&sdk) {
            out.push(ManagerEntry {
                inst: device::DeviceInstance {
                    name: avd.name.clone(),
                    slug: device::slugify(&avd.name),
                    api_level: avd.api_level,
                    profile: device::DeviceProfile::Phablet,
                    width: avd.width,
                    height: avd.height,
                    dpi: 420,
                    ram_mb: avd.ram_mb,
                    dir: std::path::PathBuf::from(format!("avd://{}", avd.name)),
                },
                is_default: false,
                avd_name: Some(avd.name),
                has_play_store: avd.has_play_store,
            });
        }
    }
    out
}

fn load_draft(inst: &device::DeviceInstance) -> ManagerDraft {
    let path = engine::sensors::existing_settings_path(&inst.dir);
    let mut sensors = engine::sensors::SensorState::default();
    let (dark, vol) = sensors.load_from(&path);
    let preset_idx = device::DEVICE_PRESETS
        .iter()
        .position(|p| p.width == inst.width && p.height == inst.height)
        .unwrap_or(0);
    ManagerDraft {
        api: inst.api_level,
        preset_idx,
        width: inst.width,
        height: inst.height,
        dpi: inst.dpi,
        ram_mb: inst.ram_mb,
        profile: inst.profile,
        dark: dark.unwrap_or(true),
        vol: vol.unwrap_or(9),
        sensors,
    }
}

fn save_draft_settings(inst: &device::DeviceInstance, draft: &ManagerDraft) {
    draft.sensors.save_to(
        &engine::sensors::settings_path(&inst.dir),
        draft.dark,
        draft.vol,
    );
}

fn api_release(api: u32) -> &'static str {
    if api >= 36 {
        return "Android 16";
    }
    SDK_PRESETS
        .iter()
        .find(|(a, _)| *a == api)
        .map(|(_, r)| *r)
        .unwrap_or("Android 13")
}

fn form_kind(inst: &device::DeviceInstance) -> u8 {
    let lower = inst.name.to_ascii_lowercase();
    if lower.contains("watch") || lower.contains("wear") {
        3
    } else if lower.contains("fold") {
        2
    } else if inst.width >= 600 || lower.contains("tablet") {
        1
    } else {
        0
    }
}

fn display_subtitle(inst: &device::DeviceInstance) -> String {
    let rel = api_release(inst.api_level);
    let lower = inst.name.to_ascii_lowercase();
    let size = if lower.contains("watch") || lower.contains("wear") {
        "1.4\" AMOLED"
    } else if lower.contains("fold") {
        "Layar Lipat 8.0\""
    } else if inst.width >= 600 || lower.contains("tablet") {
        "10.95\" LCD"
    } else if lower.contains("ultra") || lower.contains("s24") {
        "6.8\" AMOLED"
    } else {
        "6.3\" OLED"
    };
    format!("{rel} (API {}) · {size}", inst.api_level)
}

fn host_abi() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "ARM64",
        "x86" => "x86",
        "arm" => "ARM32",
        _ => "x86_64",
    }
}

fn draw_pill_solid(fb: &mut Framebuffer, r: ChromeRect, label: &str, bg: u32, fg: u32, hover: bool) {
    let fill = if hover && bg == FOREST { FOREST_HOVER } else { bg };
    fb.fill_round_rect(r.x, r.y, r.w, r.h, r.h * 0.5, fill);
    let tw = fb.measure_text(label, 11.5);
    fb.draw_text(label, r.center_x() - tw * 0.5, r.center_y() + 4.0, 11.5, fg);
}

fn draw_pill_outline(
    fb: &mut Framebuffer,
    r: ChromeRect,
    label: &str,
    fg: u32,
    border: u32,
    bg_hover: u32,
    hover: bool,
) {
    fb.fill_round_rect(r.x, r.y, r.w, r.h, r.h * 0.5, if hover { bg_hover } else { BG_WHITE });
    fb.stroke_round_rect(r.x, r.y, r.w, r.h, r.h * 0.5, 1.0, border);
    let tw = fb.measure_text(label, 11.5);
    fb.draw_text(label, r.center_x() - tw * 0.5, r.center_y() + 4.0, 11.5, fg);
}

fn draw_stepper_light(fb: &mut Framebuffer, prev: ChromeRect, next: ChromeRect, label: &str) {
    draw_pill_outline(fb, prev, "<", INK, BORDER_SAGE, BG_SAGE_SOFT, false);
    draw_pill_outline(fb, next, ">", INK, BORDER_SAGE, BG_SAGE_SOFT, false);
    let gx = prev.x + prev.w + 6.0;
    let gw = (next.x - 6.0 - gx).max(20.0);
    let shown = gfx::home::truncate_label(fb, label, 11.5, gw);
    let tw = fb.measure_text(&shown, 11.5);
    fb.draw_text(&shown, gx + (gw - tw) * 0.5, prev.center_y() + 4.0, 11.5, INK);
}

#[derive(Debug, Clone, Copy)]
enum ActiveModal {
    None,
    Create,
    Settings,
    SdkManager,
}

#[derive(Debug, Clone)]
struct ManagerLayout {
    sidebar_add: ChromeRect,
    gallery_btn: ChromeRect,
    create_btn: ChromeRect,
    sdk_btn: ChromeRect,
    filters: [(FilterTab, ChromeRect); 4],
    sidebar_rows: Vec<(usize, ChromeRect)>,
    cards: Vec<(usize, ChromeRect, ChromeRect, ChromeRect)>, // (idx, card, atur_btn, boot_btn)
    modal: ChromeRect,
    modal_close: ChromeRect,
    modal_tab_cfg: ChromeRect,
    modal_tab_apps: ChromeRect,
    modal_preset_prev: ChromeRect,
    modal_preset_next: ChromeRect,
    modal_api_prev: ChromeRect,
    modal_api_next: ChromeRect,
    modal_create: ChromeRect,
    // Settings modal controls
    cfg_api_prev: ChromeRect,
    cfg_api_next: ChromeRect,
    cfg_preset_prev: ChromeRect,
    cfg_preset_next: ChromeRect,
    cfg_dark: ChromeRect,
    cfg_wall_prev: ChromeRect,
    cfg_wall_next: ChromeRect,
    cfg_bat_minus: ChromeRect,
    cfg_bat_plus: ChromeRect,
    cfg_charge: ChromeRect,
    cfg_net: ChromeRect,
    cfg_gps: ChromeRect,
    cfg_vol_minus: ChromeRect,
    cfg_vol_plus: ChromeRect,
    cfg_clone: ChromeRect,
    cfg_wipe: ChromeRect,
    cfg_delete: ChromeRect,
    app_remove_btns: [ChromeRect; 6],
}

fn filtered_indices(entries: &[ManagerEntry], filter: FilterTab) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            let k = form_kind(&e.inst);
            match filter {
                FilterTab::All => true,
                FilterTab::Phones => k == 0,
                FilterTab::FoldTablet => k == 1 || k == 2,
                FilterTab::Wear => k == 3,
            }
        })
        .map(|(i, _)| i)
        .collect()
}

fn manager_layout(
    win_w: f32,
    win_h: f32,
    entries: &[ManagerEntry],
    filter: FilterTab,
) -> ManagerLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| ChromeRect { x, y, w, h };
    let sidebar_add = r(SIDEBAR_W - 104.0, 11.0, 58.0, 30.0);
    let mut sidebar_rows = Vec::new();
    for i in 0..entries.len().min(10) {
        sidebar_rows.push((i, r(8.0, 116.0 + i as f32 * 44.0, SIDEBAR_W - 16.0, 40.0)));
    }

    let main_x = SIDEBAR_W + PAD;
    let main_w = (win_w - SIDEBAR_W - PAD * 2.0).max(460.0);
    let create_btn = r(win_w - PAD - 178.0, 26.0, 178.0, 34.0);
    let gallery_btn = r(create_btn.x - 134.0, 26.0, 124.0, 34.0);
    let ban_y = (136.0f32 + 2.0 * (166.0 + 16.0) + 12.0).min(win_h - 86.0);
    let sdk_btn = r(main_x + main_w - 148.0, ban_y + 19.0, 132.0, 30.0);

    // Filter segmented bar
    let fy = 86.0;
    let f_tabs = [
        (FilterTab::All, r(main_x + 4.0, fy + 4.0, 82.0, 26.0)),
        (FilterTab::Phones, r(main_x + 90.0, fy + 4.0, 66.0, 26.0)),
        (FilterTab::FoldTablet, r(main_x + 160.0, fy + 4.0, 102.0, 26.0)),
        (FilterTab::Wear, r(main_x + 266.0, fy + 4.0, 74.0, 26.0)),
    ];

    // 2-column device card grid
    let visible = filtered_indices(entries, filter);
    let gap = 16.0;
    let card_w = ((main_w - gap) * 0.5).floor();
    let card_h = 166.0;
    let grid_y = 136.0;
    let mut cards = Vec::new();
    for (pos, idx) in visible.into_iter().take(4).enumerate() {
        let col = (pos % 2) as f32;
        let row = (pos / 2) as f32;
        let x = main_x + col * (card_w + gap);
        let y = grid_y + row * (card_h + gap);
        let boot_btn = r(x + card_w - 122.0, y + card_h - 40.0, 106.0, 28.0);
        let atur_btn = r(boot_btn.x - 62.0, y + card_h - 40.0, 54.0, 28.0);
        cards.push((idx, r(x, y, card_w, card_h), atur_btn, boot_btn));
    }

    // Centered modal (Create or Settings/Apps)
    let (mw, mh) = (460.0, 468.0);
    let modal = r((win_w - mw) * 0.5, (win_h - mh) * 0.5, mw, mh);
    let modal_close = r(modal.x + mw - 42.0, modal.y + 14.0, 28.0, 28.0);
    let modal_tab_cfg = r(modal.x + 20.0, modal.y + 58.0, 96.0, 28.0);
    let modal_tab_apps = r(modal.x + 124.0, modal.y + 58.0, 96.0, 28.0);

    let modal_preset_prev = r(modal.x + 126.0, modal.y + 92.0, 28.0, 28.0);
    let modal_preset_next = r(modal.x + mw - 52.0, modal.y + 92.0, 28.0, 28.0);
    let modal_api_prev = r(modal.x + 126.0, modal.y + 136.0, 28.0, 28.0);
    let modal_api_next = r(modal.x + mw - 52.0, modal.y + 136.0, 28.0, 28.0);
    let modal_create = r(modal.x + mw - 168.0, modal.y + mh - 50.0, 146.0, 34.0);

    // Config controls inside Settings modal
    let cx = modal.x + 126.0;
    let cw = mw - 148.0;
    let cr = cx + cw;
    let mut y = modal.y + 102.0;
    let st = 36.0;
    let cfg_api_prev = r(cx, y, 28.0, 26.0);
    let cfg_api_next = r(cr - 28.0, y, 28.0, 26.0);
    y += st;
    let cfg_preset_prev = r(cx, y, 28.0, 26.0);
    let cfg_preset_next = r(cr - 28.0, y, 28.0, 26.0);
    y += st;
    let cfg_dark = r(cx, y, cw, 26.0);
    y += st;
    let cfg_wall_prev = r(cx, y, 28.0, 26.0);
    let cfg_wall_next = r(cr - 28.0, y, 28.0, 26.0);
    y += st;
    let cfg_bat_minus = r(cx, y, 26.0, 26.0);
    let cfg_bat_plus = r(cx + 76.0, y, 26.0, 26.0);
    let cfg_charge = r(cx + 110.0, y, cw - 110.0, 26.0);
    y += st;
    let cfg_net = r(cx, y, cw, 26.0);
    y += st;
    let cfg_gps = r(cx, y, cw, 26.0);
    y += st;
    let cfg_vol_minus = r(cx, y, 26.0, 26.0);
    let cfg_vol_plus = r(cx + 76.0, y, 26.0, 26.0);

    let foot_y = modal.y + mh - 48.0;
    let cfg_clone = r(modal.x + 22.0, foot_y, 82.0, 30.0);
    let cfg_wipe = r(modal.x + 114.0, foot_y, 82.0, 30.0);
    let cfg_delete = r(modal.x + mw - 104.0, foot_y, 82.0, 30.0);

    let mut app_remove_btns = [r(0.0, 0.0, 0.0, 0.0); 6];
    for (i, slot) in app_remove_btns.iter_mut().enumerate() {
        *slot = r(modal.x + mw - 94.0, modal.y + 106.0 + i as f32 * 48.0, 72.0, 26.0);
    }

    ManagerLayout {
        sidebar_add,
        gallery_btn,
        create_btn,
        sdk_btn,
        filters: f_tabs,
        sidebar_rows,
        cards,
        modal,
        modal_close,
        modal_tab_cfg,
        modal_tab_apps,
        modal_preset_prev,
        modal_preset_next,
        modal_api_prev,
        modal_api_next,
        modal_create,
        cfg_api_prev,
        cfg_api_next,
        cfg_preset_prev,
        cfg_preset_next,
        cfg_dark,
        cfg_wall_prev,
        cfg_wall_next,
        cfg_bat_minus,
        cfg_bat_plus,
        cfg_charge,
        cfg_net,
        cfg_gps,
        cfg_vol_minus,
        cfg_vol_plus,
        cfg_clone,
        cfg_wipe,
        cfg_delete,
        app_remove_btns,
    }
}

impl ManagerLayout {
    fn hit(&self, x: f32, y: f32, modal: ActiveModal, tab: ModalTab, app_count: usize) -> Option<ManagerAction> {
        use ManagerAction::*;
        match modal {
            ActiveModal::Create => {
                if self.modal_close.contains(x, y) || !self.modal.contains(x, y) {
                    return Some(CloseModal);
                }
                for (rect, act) in [
                    (self.modal_preset_prev, NewPresetPrev),
                    (self.modal_preset_next, NewPresetNext),
                    (self.modal_api_prev, NewApiPrev),
                    (self.modal_api_next, NewApiNext),
                    (self.modal_create, ConfirmCreate),
                ] {
                    if rect.contains(x, y) {
                        return Some(act);
                    }
                }
                return None;
            }
            ActiveModal::Settings => {
                if self.modal_close.contains(x, y) || !self.modal.contains(x, y) {
                    return Some(CloseModal);
                }
                if self.modal_tab_cfg.contains(x, y) {
                    return Some(TabConfig);
                }
                if self.modal_tab_apps.contains(x, y) {
                    return Some(TabApps);
                }
                if tab == ModalTab::Apps {
                    for i in 0..app_count.min(self.app_remove_btns.len()) {
                        if self.app_remove_btns[i].contains(x, y) {
                            return Some(UninstallApp(i));
                        }
                    }
                    return None;
                }
                for (rect, act) in [
                    (self.cfg_api_prev, DefApiPrev),
                    (self.cfg_api_next, DefApiNext),
                    (self.cfg_preset_prev, DefPresetPrev),
                    (self.cfg_preset_next, DefPresetNext),
                    (self.cfg_dark, ToggleDark),
                    (self.cfg_wall_prev, WallpaperPrev),
                    (self.cfg_wall_next, WallpaperNext),
                    (self.cfg_bat_minus, BatteryMinus),
                    (self.cfg_bat_plus, BatteryPlus),
                    (self.cfg_charge, ToggleCharging),
                    (self.cfg_net, CycleNetwork),
                    (self.cfg_gps, CycleGps),
                    (self.cfg_vol_minus, VolMinus),
                    (self.cfg_vol_plus, VolPlus),
                    (self.cfg_clone, CloneDevice),
                    (self.cfg_wipe, EraseSettings),
                    (self.cfg_delete, DeleteDevice),
                ] {
                    if rect.contains(x, y) {
                        return Some(act);
                    }
                }
                return None;
            }
            ActiveModal::SdkManager => {
                if self.modal_close.contains(x, y) || !self.modal.contains(x, y) {
                    return Some(CloseModal);
                }
                return None;
            }
            ActiveModal::None => {}
        }
        if self.create_btn.contains(x, y) || self.sidebar_add.contains(x, y) {
            return Some(OpenCreate);
        }
        if self.gallery_btn.contains(x, y) {
            return Some(OpenGallery);
        }
        for (ft, rect) in &self.filters {
            if rect.contains(x, y) {
                return Some(Filter(*ft));
            }
        }
        for (idx, _card, atur, boot) in &self.cards {
            if boot.contains(x, y) {
                return Some(BootDevice(*idx));
            }
            if atur.contains(x, y) {
                return Some(OpenSettings(*idx));
            }
        }
        for (idx, row) in &self.sidebar_rows {
            if row.contains(x, y) {
                return Some(SelectDevice(*idx));
            }
        }
        None
    }
}

struct ManagerApp {
    devices_dir: std::path::PathBuf,
    default_dir: std::path::PathBuf,
    entries: Vec<ManagerEntry>,
    selected: usize,
    filter: FilterTab,
    modal: ActiveModal,
    modal_tab: ModalTab,
    draft: ManagerDraft,
    confirm: Option<ManagerConfirm>,
    new_preset: usize,
    new_api: usize,
    installed_apps: Vec<engine::InstalledApp>,
    status: String,
    window: Option<std::sync::Arc<winit::window::Window>>,
    presenter: Option<ActivePresenter>,
    composed: Option<Framebuffer>,
    win_w: f32,
    win_h: f32,
    dpr: f32,
    dirty: bool,
    cursor_pos: Option<(f64, f64)>,
    hover: Option<ManagerAction>,
    running: std::collections::HashMap<String, std::process::Child>,
    view_gallery: bool,
    gallery_filter: crate::gallery::GalleryFilter,
    gallery_hits: Option<crate::gallery::GalleryHits>,
    sdk_banner_title: String,
    sdk_banner_sub: String,
    search_query: String,
    search_focused: bool,
    sdk_images: Vec<crate::avd_backend::SdkImageInfo>,
    sdk_avds: Vec<crate::avd_backend::AvdInfo>,
}

impl ManagerApp {
    fn reload(&mut self) {
        self.entries = manager_entries(&self.devices_dir, &self.default_dir);
        if self.selected >= self.entries.len() {
            self.selected = self.entries.len().saturating_sub(1);
        }
        if let Some(entry) = self.entries.get(self.selected) {
            self.draft = load_draft(&entry.inst);
        }
        self.refresh_apps();
        self.dirty = true;
    }

    fn refresh_apps(&mut self) {
        self.installed_apps = self
            .entries
            .get(self.selected)
            .and_then(|e| engine::list_installed_apps(&e.inst.dir).ok())
            .unwrap_or_default();
    }

    fn is_running(&self, dir: &std::path::Path) -> bool {
        self.running.contains_key(&*dir.to_string_lossy())
    }

    fn run_entry(&mut self, index: usize) {
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        let inst = entry.inst.clone();
        let key = inst.dir.to_string_lossy().into_owned();
        if self
            .running
            .get_mut(&key)
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
        {
            if let Some(mut child) = self.running.remove(&key) {
                let _ = child.kill();
            }
            self.status = format!("{} dihentikan", inst.name);
            self.dirty = true;
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let mut cmd = std::process::Command::new(exe);
        if let Some(avd_name) = &entry.avd_name {
            cmd.args(["avd", avd_name]);
        } else {
            cmd.arg("sim");
            if entry.is_default {
                cmd.arg("--instance-dir").arg(&inst.dir);
            } else {
                cmd.arg("--device")
                    .arg(&inst.name)
                    .arg("--devices-dir")
                    .arg(&self.devices_dir);
            }
        }
        match cmd.spawn() {
            Ok(child) => {
                self.running.insert(key, child);
                self.status = format!("{} sedang berjalan", inst.name);
            }
            Err(e) => self.status = format!("Gagal boot: {e}"),
        }
        self.dirty = true;
    }

    fn install_apk_file(&mut self, path: &std::path::Path) {
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        let dir = entry.inst.dir.clone();
        match engine::install_apk(&dir, path) {
            Ok(info) => {
                let inbox = dir.join("inbox");
                let _ = std::fs::create_dir_all(&inbox);
                let _ = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(inbox.join("adb_commands.queue"))
                    .and_then(|mut f| {
                        use std::io::Write;
                        writeln!(f, "reload_apps")
                    });
                self.refresh_apps();
                self.status = format!(
                    "Terpasang: {}",
                    info.application_label.unwrap_or(info.package)
                );
            }
            Err(e) => self.status = format!("Gagal pasang APK: {e}"),
        }
        self.dirty = true;
    }

    fn uninstall_app(&mut self, idx: usize) {
        let Some(app) = self.installed_apps.get(idx) else {
            return;
        };
        let pkg = app.info.package.clone();
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        if let Ok(rd) = std::fs::read_dir(entry.inst.dir.join("apps")) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.extension().is_some_and(|e| e == "apk") {
                    if let Ok(bytes) = std::fs::read(&p) {
                        if apk::ApkArchive::parse(&bytes).is_ok_and(|a| a.info.package == pkg) {
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            }
        }
        self.refresh_apps();
        self.status = format!("Dihapus: {pkg}");
        self.dirty = true;
    }

    fn save_def(&mut self) {
        if let Some(entry) = self.entries.get_mut(self.selected) {
            entry.inst.api_level = self.draft.api;
            entry.inst.profile = self.draft.profile;
            entry.inst.width = self.draft.width;
            entry.inst.height = self.draft.height;
            entry.inst.dpi = self.draft.dpi;
            entry.inst.ram_mb = self.draft.ram_mb;
            let _ = entry.inst.save();
        }
    }

    fn save_cfg(&mut self) {
        if let Some(entry) = self.entries.get(self.selected) {
            save_draft_settings(&entry.inst, &self.draft);
            let inbox = entry.inst.dir.join("inbox");
            let _ = std::fs::create_dir_all(&inbox);
            let _ = std::fs::write(inbox.join("reload_state.flag"), "1");
        }
    }

    fn handle(&mut self, action: ManagerAction) {
        use ManagerAction::*;
        let was = self.confirm;
        self.confirm = None;
        match (action, was) {
            (EraseSettings, Some(ManagerConfirm::EraseSettings)) => {
                if let Some(entry) = self.entries.get(self.selected) {
                    let dir = entry.inst.dir.clone();
                    if !self.is_running(&dir) {
                        for sub in ["apps", "data", "screenshots"] {
                            let p = dir.join(sub);
                            let _ = std::fs::remove_dir_all(&p);
                            let _ = std::fs::create_dir_all(&p);
                        }
                        let _ = std::fs::remove_file(dir.join(engine::sensors::SETTINGS_FILE));
                        self.refresh_apps();
                        self.status = "Data perangkat direset".to_string();
                    }
                }
                self.dirty = true;
                return;
            }
            (DeleteDevice, Some(ManagerConfirm::DeleteDevice)) => {
                if let Some(entry) = self.entries.get(self.selected) {
                    if !entry.is_default && !self.is_running(&entry.inst.dir) {
                        let name = entry.inst.name.clone();
                        let _ = device::DeviceManager::new(&self.devices_dir).delete(&name);
                        self.modal = ActiveModal::None;
                        self.reload();
                        self.status = format!("Dihapus: {name}");
                    }
                }
                self.dirty = true;
                return;
            }
            (EraseSettings, _) => {
                self.confirm = Some(ManagerConfirm::EraseSettings);
                self.dirty = true;
                return;
            }
            (DeleteDevice, _) => {
                self.confirm = Some(ManagerConfirm::DeleteDevice);
                self.dirty = true;
                return;
            }
            _ => {}
        }
        match action {
            OpenCreate => self.modal = ActiveModal::Create,
            OpenGallery => {
                self.view_gallery = true;
                self.modal = ActiveModal::None;
                self.status = "Pilih salah satu dari 11 hardware frame".to_string();
            }
            CloseModal => self.modal = ActiveModal::None,
            NewPresetPrev => {
                let n = device::DEVICE_PRESETS.len();
                self.new_preset = (self.new_preset + n - 1) % n;
            }
            NewPresetNext => self.new_preset = (self.new_preset + 1) % device::DEVICE_PRESETS.len(),
            NewApiPrev => self.new_api = self.new_api.saturating_sub(1),
            NewApiNext => self.new_api = (self.new_api + 1).min(MANAGER_APIS.len() - 1),
            ConfirmCreate => {
                let p = &device::DEVICE_PRESETS[self.new_preset];
                let api = MANAGER_APIS[self.new_api];
                let prof = if p.width >= 600 {
                    device::DeviceProfile::Tablet
                } else if p.width >= 400 {
                    device::DeviceProfile::Phablet
                } else {
                    device::DeviceProfile::Phone
                };
                let mgr = device::DeviceManager::new(&self.devices_dir);
                for n in 1..100 {
                    let name = if n == 1 {
                        p.name.to_string()
                    } else {
                        format!("{} {n}", p.name)
                    };
                    match mgr.create_with_specs(&name, api, prof, p.width, p.height, p.dpi, p.ram_mb) {
                        Ok(_) => {
                            self.modal = ActiveModal::None;
                            self.reload();
                            self.status = format!("Dibuat: {name}");
                            break;
                        }
                        Err(device::DeviceError::AlreadyExists(_)) => continue,
                        Err(_) => break,
                    }
                }
            }
            Filter(f) => self.filter = f,
            SelectDevice(i) => {
                self.selected = i;
                if let Some(e) = self.entries.get(i) {
                    self.draft = load_draft(&e.inst);
                }
                self.refresh_apps();
            }
            OpenSettings(i) => {
                self.selected = i;
                if let Some(e) = self.entries.get(i) {
                    self.draft = load_draft(&e.inst);
                }
                self.refresh_apps();
                self.modal_tab = ModalTab::Config;
                self.modal = ActiveModal::Settings;
            }
            BootDevice(i) => {
                self.selected = i;
                self.run_entry(i);
            }
            TabConfig => self.modal_tab = ModalTab::Config,
            TabApps => {
                self.modal_tab = ModalTab::Apps;
                self.refresh_apps();
            }
            UninstallApp(i) => self.uninstall_app(i),
            DefApiPrev => {
                let i = MANAGER_APIS.iter().position(|&a| a == self.draft.api).unwrap_or(3);
                self.draft.api = MANAGER_APIS[i.saturating_sub(1)];
                self.save_def();
            }
            DefApiNext => {
                let i = MANAGER_APIS.iter().position(|&a| a == self.draft.api).unwrap_or(3);
                self.draft.api = MANAGER_APIS[(i + 1).min(MANAGER_APIS.len() - 1)];
                self.save_def();
            }
            DefPresetPrev | DefPresetNext => {
                let n = device::DEVICE_PRESETS.len();
                self.draft.preset_idx = if action == DefPresetPrev {
                    (self.draft.preset_idx + n - 1) % n
                } else {
                    (self.draft.preset_idx + 1) % n
                };
                let p = &device::DEVICE_PRESETS[self.draft.preset_idx];
                self.draft.width = p.width;
                self.draft.height = p.height;
                self.draft.dpi = p.dpi;
                self.draft.ram_mb = p.ram_mb;
                self.save_def();
            }
            ToggleDark => {
                self.draft.dark = !self.draft.dark;
                self.save_cfg();
            }
            WallpaperPrev => {
                self.draft.sensors.wallpaper_id = (self.draft.sensors.wallpaper_id + 3) % 4;
                self.save_cfg();
            }
            WallpaperNext => {
                self.draft.sensors.wallpaper_id = (self.draft.sensors.wallpaper_id + 1) % 4;
                self.save_cfg();
            }
            BatteryMinus => {
                self.draft.sensors.battery_pct = self.draft.sensors.battery_pct.saturating_sub(10);
                self.save_cfg();
            }
            BatteryPlus => {
                self.draft.sensors.battery_pct = (self.draft.sensors.battery_pct + 10).min(100);
                self.save_cfg();
            }
            ToggleCharging => {
                self.draft.sensors.battery_charging = !self.draft.sensors.battery_charging;
                self.save_cfg();
            }
            CycleNetwork => {
                self.draft.sensors.network = self.draft.sensors.network.next();
                self.save_cfg();
            }
            CycleGps => {
                self.draft.sensors.cycle_gps_preset();
                self.save_cfg();
            }
            VolMinus => {
                self.draft.vol = self.draft.vol.saturating_sub(1);
                self.save_cfg();
            }
            VolPlus => {
                self.draft.vol = (self.draft.vol + 1).min(15);
                self.save_cfg();
            }
            CloneDevice => {
                if let Some(entry) = self.entries.get(self.selected) {
                    let src = entry.inst.clone();
                    let mgr = device::DeviceManager::new(&self.devices_dir);
                    for n in 2..100 {
                        let name = format!("{} {n}", src.name);
                        if let Ok(c) = mgr.create_with_specs(
                            &name, src.api_level, src.profile, src.width, src.height, src.dpi, src.ram_mb,
                        ) {
                            save_draft_settings(&c, &self.draft);
                            self.reload();
                            self.status = format!("Dikloning: {name}");
                            break;
                        }
                    }
                }
            }
            EraseSettings | DeleteDevice => {}
        }
        self.dirty = true;
    }
}

// ---------------------------------------------------------------------------
// Renderer matching reference Image 3 pixel-for-pixel in design language
// ---------------------------------------------------------------------------

fn draw_manager_frame(state: &mut ManagerApp) {
    let scale = state.dpr.max(1.0);
    let (pw, ph) = (
        (state.win_w * scale).round().max(1.0) as u32,
        (state.win_h * scale).round().max(1.0) as u32,
    );
    let out = match &mut state.composed {
        Some(fb) if fb.width == pw && fb.height == ph && (fb.scale - scale).abs() < 0.001 => fb,
        slot => slot.insert(Framebuffer::new_hidpi(
            state.win_w.max(1.0) as u32,
            state.win_h.max(1.0) as u32,
            scale,
            BG_WHITE,
        )),
    };
    let fb = out;
    fb.clear(BG_WHITE);
    if state.view_gallery {
        state.gallery_hits = Some(crate::gallery::draw_frame_gallery(
            fb,
            state.win_w,
            state.win_h,
            state.gallery_filter,
        ));
        return;
    }
    state.gallery_hits = None;
    let lay = manager_layout(state.win_w, state.win_h, &state.entries, state.filter);
    let running_keys: std::collections::HashSet<String> = state.running.keys().cloned().collect();

    // 1. Unified left sage-mint sidebar (shared with Simulator Window!)
    let sq = state.search_query.trim().to_ascii_lowercase();
    let sb_items: Vec<SidebarDevice<'_>> = state
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| sq.is_empty() || e.inst.name.to_ascii_lowercase().contains(&sq))
        .map(|(i, e)| {
            let run = running_keys.contains(&*e.inst.dir.to_string_lossy());
            let ver = format!(
                "{}.0",
                api_release(e.inst.api_level).trim_start_matches("Android ")
            );
            // Store leaked short? No — match static strings!
            let ver_s = match e.inst.api_level {
                30 => "11.0",
                31 => "12.0",
                32 => "12L",
                33 => "13.0",
                34 => "14.0",
                35 => "15.0",
                _ => "16.0",
            };
            let _ = ver;
            SidebarDevice {
                name: &e.inst.name,
                subtitle: if run { "Emulator · Aktif" } else { "Emulator" },
                version: ver_s,
                form_kind: form_kind(&e.inst),
                selected: i == state.selected,
                active: run,
            }
        })
        .collect();
    draw_sage_sidebar(fb, SIDEBAR_W, state.win_h, &state.search_query, &sb_items);

    // 2. Main pure-white header
    let mx = SIDEBAR_W + PAD;
    let mw = (state.win_w - SIDEBAR_W - PAD * 2.0).max(460.0);
    fb.draw_text("Pengelola Perangkat Virtual", mx, 38.0, 21.0, INK);
    let sub_max = (lay.gallery_btn.x - mx - 16.0).max(160.0);
    let sub_txt = gfx::home::truncate_label(
        fb,
        "Kelola profil perangkat keras, image Android, dan emulator.",
        11.2,
        sub_max,
    );
    fb.draw_text(&sub_txt, mx, 58.0, 11.2, MUTED);
    draw_pill_outline(
        fb,
        lay.gallery_btn,
        "Galeri 11 Frame",
        INK,
        BORDER_SAGE,
        BG_SAGE_SOFT,
        state.hover == Some(ManagerAction::OpenGallery),
    );
    draw_pill_solid(
        fb,
        lay.create_btn,
        "+ Buat Perangkat Virtual",
        FOREST,
        0xFFFF_FFFF,
        state.hover == Some(ManagerAction::OpenCreate),
    );

    // 3. Segmented filter bar
    let bar_w = 344.0;
    fb.fill_round_rect(mx, 86.0, bar_w, 34.0, 17.0, BG_SAGE_SOFT);
    for (ft, rect) in &lay.filters {
        let lbl = match ft {
            FilterTab::All => format!("Semua ({})", state.entries.len()),
            FilterTab::Phones => "Ponsel".to_string(),
            FilterTab::FoldTablet => "Lipat & Tablet".to_string(),
            FilterTab::Wear => "Wear OS".to_string(),
        };
        let active = state.filter == *ft;
        if active {
            fb.fill_round_rect(rect.x, rect.y, rect.w, rect.h, rect.h * 0.5, BG_WHITE);
            fb.stroke_round_rect(rect.x, rect.y, rect.w, rect.h, rect.h * 0.5, 0.8, BORDER_LIGHT);
        }
        let tw = fb.measure_text(&lbl, 11.0);
        fb.draw_text(&lbl, rect.center_x() - tw * 0.5, rect.center_y() + 3.8, 11.0, if active { INK } else { MUTED });
    }
    let storage_txt = format!("Penyimpanan Emulator: {} perangkat siap", state.entries.len());
    let stw = fb.measure_text(&storage_txt, 10.5);
    fb.draw_text(&storage_txt, mx + mw - stw, 107.0, 10.5, MUTED);

    // 4. 2-Column Device Card Grid
    for (idx, card, atur_btn, boot_btn) in &lay.cards {
        let entry = &state.entries[*idx];
        let running = running_keys.contains(&*entry.inst.dir.to_string_lossy());
        fb.fill_round_rect(card.x, card.y, card.w, card.h, 14.0, BG_WHITE);
        fb.stroke_round_rect(card.x, card.y, card.w, card.h, 14.0, 1.0, BORDER_SAGE);

        // Icon circle + title + subtitle
        let icx = card.x + 30.0;
        let icy = card.y + 30.0;
        fb.fill_circle(icx, icy, 17.0, BG_WHITE);
        fb.stroke_circle(icx, icy, 17.0, 1.0, BORDER_SAGE);
        draw_form_icon(fb, icx, icy, form_kind(&entry.inst), if running { FOREST } else { INK });

        let name_s = gfx::home::truncate_label(fb, &entry.inst.name, 13.5, card.w - 170.0);
        fb.draw_text(&name_s, card.x + 56.0, card.y + 26.0, 13.5, INK);
        let sub = display_subtitle(&entry.inst);
        let sub_s = gfx::home::truncate_label(fb, &sub, 10.5, card.w - 150.0);
        fb.draw_text(&sub_s, card.x + 56.0, card.y + 42.0, 10.5, MUTED);

        // Status pill top-right
        let (p_bg, p_fg, p_txt, p_border) = if running {
            (BG_MINT_PILL, FOREST, "Sedang Berjalan", 0x0000_0000)
        } else if entry.avd_name.is_some() {
            (
                BG_MINT_PILL,
                FOREST,
                if entry.has_play_store { "WHPX · Play" } else { "WHPX" },
                0x0000_0000,
            )
        } else {
            (BG_WHITE, INK, "Siap", BORDER_SAGE)
        };
        let ptw = fb.measure_text(p_txt, 10.0);
        let pw_pill = ptw + 20.0;
        let px = card.x + card.w - 16.0 - pw_pill;
        let py = card.y + 18.0;
        fb.fill_round_rect(px, py, pw_pill, 22.0, 11.0, p_bg);
        if p_border != 0 {
            fb.stroke_round_rect(px, py, pw_pill, 22.0, 11.0, 1.0, p_border);
        }
        fb.draw_text(p_txt, px + 10.0, py + 14.5, 10.0, p_fg);

        // Inner 3-column spec box
        let sx = card.x + 14.0;
        let sy = card.y + 58.0;
        let sw = card.w - 28.0;
        let sh = 52.0;
        fb.fill_round_rect(sx, sy, sw, sh, 10.0, BG_WHITE);
        fb.stroke_round_rect(sx, sy, sw, sh, 10.0, 1.0, BORDER_SAGE);
        let col_w = sw / 3.0;
        let specs = [
            ("Resolusi", format!("{}×{}", entry.inst.width, entry.inst.height)),
            ("RAM", format!("{} GB", (entry.inst.ram_mb / 1024).max(1))),
            ("ABI", host_abi().to_string()),
        ];
        for (c_i, (k, v)) in specs.iter().enumerate() {
            let lx = sx + 12.0 + c_i as f32 * col_w;
            fb.draw_text(k, lx, sy + 20.0, 10.0, MUTED);
            fb.draw_text(v, lx, sy + 37.0, 11.0, INK);
        }

        // Hairline divider + Atur & Boot/Buka Jendela buttons
        fb.fill_rect(card.x + 14.0, card.y + 120.0, card.x + card.w - 14.0, card.y + 121.0, BORDER_LIGHT);
        draw_pill_outline(
            fb,
            *atur_btn,
            "Atur",
            INK,
            BORDER_SAGE,
            BG_SAGE_SOFT,
            state.hover == Some(ManagerAction::OpenSettings(*idx)),
        );
        draw_pill_solid(
            fb,
            *boot_btn,
            if running { "Hentikan" } else { "Boot Perangkat" },
            if running { DANGER } else { FOREST },
            0xFFFF_FFFF,
            state.hover == Some(ManagerAction::BootDevice(*idx)),
        );
    }

    // 5. Bottom SDK System Image banner card (exact Image 3 footer card)
    let ban_y = (136.0f32 + 2.0 * (166.0 + 16.0) + 12.0).min(state.win_h - 86.0);
    let ban_h = 68.0;
    fb.fill_round_rect(mx, ban_y, mw, ban_h, 14.0, BG_WHITE);
    fb.stroke_round_rect(mx, ban_y, mw, ban_h, 14.0, 1.0, BORDER_SAGE);
    fb.fill_round_rect(mx + 16.0, ban_y + 16.0, 36.0, 36.0, 10.0, BG_MINT_PILL);
    draw_form_icon(fb, mx + 34.0, ban_y + 34.0, 0, FOREST);
    fb.draw_text(&state.sdk_banner_title, mx + 64.0, ban_y + 30.0, 13.0, INK);
    fb.draw_text(&state.sdk_banner_sub, mx + 64.0, ban_y + 47.0, 10.2, MUTED);
    let sdk_btn = lay.sdk_btn;
    draw_pill_outline(fb, sdk_btn, "Kelola SDK Image", INK, BORDER_SAGE, BG_SAGE_SOFT, false);

    // Subtle status message in bottom-left of main area if any
    if !state.status.is_empty() {
        fb.draw_text(&state.status, mx, state.win_h - 10.0, 10.5, FOREST);
    }

    // 6. Optional Modal Overlay (Create, Settings/Apps, or SDK Manager)
    match state.modal {
        ActiveModal::None => {}
        ActiveModal::SdkManager => {
            fb.fill_scrim(0.28);
            let m = lay.modal;
            for i in 0..3 {
                let e = 4.0 + i as f32 * 5.0;
                let a = [28u8, 18, 9][i];
                fb.fill_round_rect_alpha(m.x - e, m.y - e + 6.0, m.w + e * 2.0, m.h + e * 2.0, 16.0 + e, (a as u32) << 24 | 0x0F_1D15);
            }
            fb.fill_round_rect(m.x, m.y, m.w, m.h, 16.0, BG_WHITE);
            fb.stroke_round_rect(m.x, m.y, m.w, m.h, 16.0, 1.0, BORDER_SAGE);
            fb.draw_text("Kelola Android SDK Image", m.x + 22.0, m.y + 32.0, 15.0, INK);
            let (cx, cy) = (lay.modal_close.center_x(), lay.modal_close.center_y());
            fb.draw_line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, 1.5, MUTED);
            fb.draw_line(cx + 4.5, cy - 4.5, cx - 4.5, cy + 4.5, 1.5, MUTED);
            fb.fill_rect(m.x + 20.0, m.y + 50.0, m.x + m.w - 20.0, m.y + 51.0, BORDER_LIGHT);

            fb.draw_text(&state.sdk_banner_title, m.x + 22.0, m.y + 76.0, 12.0, FOREST);
            let sub = gfx::home::truncate_label(fb, &state.sdk_banner_sub, 10.2, m.w - 44.0);
            fb.draw_text(&sub, m.x + 22.0, m.y + 94.0, 10.2, MUTED);

            fb.draw_text("SYSTEM IMAGES TERPASANG", m.x + 22.0, m.y + 126.0, 9.8, MUTED);
            let mut sy = m.y + 138.0;
            if state.sdk_images.is_empty() {
                fb.fill_round_rect(m.x + 22.0, sy, m.w - 44.0, 42.0, 10.0, BG_SAGE_SOFT);
                fb.draw_text("Hanya runtime clean-room (API 30-36)", m.x + 34.0, sy + 25.0, 11.0, INK);
                sy += 52.0;
            } else {
                for img in state.sdk_images.iter().take(4) {
                    fb.fill_round_rect(m.x + 22.0, sy, m.w - 44.0, 44.0, 10.0, BG_SAGE_SOFT);
                    fb.stroke_round_rect(m.x + 22.0, sy, m.w - 44.0, 44.0, 10.0, 0.8, BORDER_SAGE);
                    fb.draw_text(&format!("{} · {}", img.api_dir, img.abi), m.x + 34.0, sy + 19.0, 11.2, INK);
                    fb.draw_text(&img.tag, m.x + 34.0, sy + 34.0, 9.8, MUTED);
                    sy += 52.0;
                }
            }

            fb.draw_text("AVD TERDETEKSI (WHPX)", m.x + 22.0, sy + 16.0, 9.8, MUTED);
            sy += 26.0;
            if state.sdk_avds.is_empty() {
                fb.draw_text("Belum ada AVD ditemukan.", m.x + 22.0, sy + 16.0, 11.0, MUTED);
            } else {
                for avd in state.sdk_avds.iter().take(3) {
                    fb.fill_round_rect(m.x + 22.0, sy, m.w - 44.0, 46.0, 10.0, BG_WHITE);
                    fb.stroke_round_rect(m.x + 22.0, sy, m.w - 44.0, 46.0, 10.0, 0.9, BORDER_SAGE);
                    fb.draw_text(&avd.name, m.x + 34.0, sy + 20.0, 11.5, INK);
                    fb.draw_text(
                        &format!("API {} · {}×{} · {} MB · {}", avd.api_level, avd.width, avd.height, avd.ram_mb, avd.abi),
                        m.x + 34.0,
                        sy + 35.0,
                        9.6,
                        MUTED,
                    );
                    sy += 54.0;
                }
            }
        }
        ActiveModal::Create => {
            fb.fill_scrim(0.28);
            let m = lay.modal;
            for i in 0..3 {
                let e = 4.0 + i as f32 * 5.0;
                let a = [28u8, 18, 9][i];
                fb.fill_round_rect_alpha(m.x - e, m.y - e + 6.0, m.w + e * 2.0, m.h + e * 2.0, 16.0 + e, (a as u32) << 24 | 0x0F_1D15);
            }
            fb.fill_round_rect(m.x, m.y, m.w, m.h, 16.0, BG_WHITE);
            fb.stroke_round_rect(m.x, m.y, m.w, m.h, 16.0, 1.0, BORDER_SAGE);
            fb.draw_text("Buat Perangkat Virtual", m.x + 22.0, m.y + 32.0, 15.0, INK);
            let (cx, cy) = (lay.modal_close.center_x(), lay.modal_close.center_y());
            fb.draw_line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, 1.5, MUTED);
            fb.draw_line(cx + 4.5, cy - 4.5, cx - 4.5, cy + 4.5, 1.5, MUTED);
            fb.fill_rect(m.x + 20.0, m.y + 52.0, m.x + m.w - 20.0, m.y + 53.0, BORDER_LIGHT);
            fb.draw_text("Perangkat", m.x + 22.0, lay.modal_preset_prev.center_y() + 4.0, 12.0, MUTED);
            draw_stepper_light(fb, lay.modal_preset_prev, lay.modal_preset_next, device::DEVICE_PRESETS[state.new_preset].name);
            fb.draw_text("Android", m.x + 22.0, lay.modal_api_prev.center_y() + 4.0, 12.0, MUTED);
            draw_stepper_light(
                fb,
                lay.modal_api_prev,
                lay.modal_api_next,
                &format!("{} (API {})", api_release(MANAGER_APIS[state.new_api]), MANAGER_APIS[state.new_api]),
            );
            let p = &device::DEVICE_PRESETS[state.new_preset];
            fb.draw_text(
                &format!("{}×{} · {} dpi · {} GB RAM · {}", p.width, p.height, p.dpi, (p.ram_mb / 1024).max(1), host_abi()),
                m.x + 22.0,
                m.y + 196.0,
                11.0,
                MUTED,
            );
            draw_pill_solid(fb, lay.modal_create, "Buat Perangkat", FOREST, 0xFFFF_FFFF, false);
        }
        ActiveModal::Settings => {
            fb.fill_scrim(0.28);
            let m = lay.modal;
            for i in 0..3 {
                let e = 4.0 + i as f32 * 5.0;
                let a = [28u8, 18, 9][i];
                fb.fill_round_rect_alpha(m.x - e, m.y - e + 6.0, m.w + e * 2.0, m.h + e * 2.0, 16.0 + e, (a as u32) << 24 | 0x0F_1D15);
            }
            fb.fill_round_rect(m.x, m.y, m.w, m.h, 16.0, BG_WHITE);
            fb.stroke_round_rect(m.x, m.y, m.w, m.h, 16.0, 1.0, BORDER_SAGE);
            if let Some(entry) = state.entries.get(state.selected) {
                fb.draw_text(&entry.inst.name, m.x + 22.0, m.y + 32.0, 15.0, INK);
            }
            let (cx, cy) = (lay.modal_close.center_x(), lay.modal_close.center_y());
            fb.draw_line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, 1.5, MUTED);
            fb.draw_line(cx + 4.5, cy - 4.5, cx - 4.5, cy + 4.5, 1.5, MUTED);
            // Underline tabs
            let ty = lay.modal_tab_cfg.y + lay.modal_tab_cfg.h;
            fb.fill_rect(m.x + 20.0, ty, m.x + m.w - 20.0, ty + 1.0, BORDER_LIGHT);
            let c_on = state.modal_tab == ModalTab::Config;
            fb.draw_text("Konfigurasi", lay.modal_tab_cfg.x + 4.0, lay.modal_tab_cfg.center_y() + 4.0, 12.0, if c_on { INK } else { MUTED });
            if c_on {
                fb.fill_rect(lay.modal_tab_cfg.x, ty - 2.0, lay.modal_tab_cfg.x + lay.modal_tab_cfg.w, ty + 1.0, FOREST);
            }
            let al = format!("Aplikasi ({})", state.installed_apps.len());
            fb.draw_text(&al, lay.modal_tab_apps.x + 4.0, lay.modal_tab_apps.center_y() + 4.0, 12.0, if !c_on { INK } else { MUTED });
            if !c_on {
                fb.fill_rect(lay.modal_tab_apps.x, ty - 2.0, lay.modal_tab_apps.x + lay.modal_tab_apps.w, ty + 1.0, FOREST);
            }

            if c_on {
                let d = &state.draft;
                fb.draw_text("API Level", m.x + 22.0, lay.cfg_api_prev.center_y() + 4.0, 11.5, MUTED);
                draw_stepper_light(fb, lay.cfg_api_prev, lay.cfg_api_next, &format!("{} ({})", api_release(d.api), d.api));
                fb.draw_text("Perangkat", m.x + 22.0, lay.cfg_preset_prev.center_y() + 4.0, 11.5, MUTED);
                draw_stepper_light(fb, lay.cfg_preset_prev, lay.cfg_preset_next, device::DEVICE_PRESETS[d.preset_idx].name);
                fb.draw_text("Tema", m.x + 22.0, lay.cfg_dark.center_y() + 4.0, 11.5, MUTED);
                draw_pill_outline(fb, lay.cfg_dark, if d.dark { "Gelap" } else { "Terang" }, INK, BORDER_SAGE, BG_SAGE_SOFT, false);
                fb.draw_text("Wallpaper", m.x + 22.0, lay.cfg_wall_prev.center_y() + 4.0, 11.5, MUTED);
                draw_stepper_light(fb, lay.cfg_wall_prev, lay.cfg_wall_next, WALL_NAMES[(d.sensors.wallpaper_id as usize) % 4]);
                fb.draw_text("Baterai", m.x + 22.0, lay.cfg_bat_minus.center_y() + 4.0, 11.5, MUTED);
                draw_pill_outline(fb, lay.cfg_bat_minus, "-", INK, BORDER_SAGE, BG_SAGE_SOFT, false);
                draw_pill_outline(fb, lay.cfg_bat_plus, "+", INK, BORDER_SAGE, BG_SAGE_SOFT, false);
                let bt = format!("{}%", d.sensors.battery_pct);
                let btw = fb.measure_text(&bt, 11.5);
                fb.draw_text(&bt, (lay.cfg_bat_minus.x + lay.cfg_bat_minus.w + lay.cfg_bat_plus.x - btw) * 0.5, lay.cfg_bat_minus.center_y() + 4.0, 11.5, INK);
                draw_pill_outline(fb, lay.cfg_charge, if d.sensors.battery_charging { "Mengisi" } else { "Cabut" }, if d.sensors.battery_charging { FOREST } else { INK }, if d.sensors.battery_charging { FOREST } else { BORDER_SAGE }, BG_SAGE_SOFT, false);
                fb.draw_text("Jaringan", m.x + 22.0, lay.cfg_net.center_y() + 4.0, 11.5, MUTED);
                draw_pill_outline(fb, lay.cfg_net, d.sensors.network.as_str(), INK, BORDER_SAGE, BG_SAGE_SOFT, false);
                fb.draw_text("Lokasi", m.x + 22.0, lay.cfg_gps.center_y() + 4.0, 11.5, MUTED);
                draw_pill_outline(fb, lay.cfg_gps, &format!("{} ({:.2}, {:.2})", d.sensors.gps_label, d.sensors.gps_lat, d.sensors.gps_lon), INK, BORDER_SAGE, BG_SAGE_SOFT, false);
                fb.draw_text("Volume", m.x + 22.0, lay.cfg_vol_minus.center_y() + 4.0, 11.5, MUTED);
                draw_pill_outline(fb, lay.cfg_vol_minus, "-", INK, BORDER_SAGE, BG_SAGE_SOFT, false);
                draw_pill_outline(fb, lay.cfg_vol_plus, "+", INK, BORDER_SAGE, BG_SAGE_SOFT, false);
                let vt = format!("{}", d.vol);
                let vw = fb.measure_text(&vt, 11.5);
                fb.draw_text(&vt, (lay.cfg_vol_minus.x + lay.cfg_vol_minus.w + lay.cfg_vol_plus.x - vw) * 0.5, lay.cfg_vol_minus.center_y() + 4.0, 11.5, INK);
                fb.fill_rect(m.x + 20.0, m.y + m.h - 60.0, m.x + m.w - 20.0, m.y + m.h - 59.0, BORDER_LIGHT);
                draw_pill_outline(fb, lay.cfg_clone, "Duplikat", INK, BORDER_SAGE, BG_SAGE_SOFT, false);
                draw_pill_outline(fb, lay.cfg_wipe, if state.confirm == Some(ManagerConfirm::EraseSettings) { "Yakin?" } else { "Reset" }, DANGER, BORDER_SAGE, DANGER_BG, false);
                draw_pill_outline(fb, lay.cfg_delete, if state.confirm == Some(ManagerConfirm::DeleteDevice) { "Yakin?" } else { "Hapus" }, DANGER, DANGER, DANGER_BG, false);
            } else if state.installed_apps.is_empty() {
                let msg = "Belum ada APK terpasang";
                let mw_t = fb.measure_text(msg, 13.0);
                fb.draw_text(msg, m.center_x() - mw_t * 0.5, m.center_y() - 6.0, 13.0, INK);
                let hint = "Seret & lepas file .apk ke jendela ini untuk memasang.";
                let hw = fb.measure_text(hint, 11.0);
                fb.draw_text(hint, m.center_x() - hw * 0.5, m.center_y() + 14.0, 11.0, MUTED);
            } else {
                for (i, app) in state.installed_apps.iter().take(6).enumerate() {
                    let ry = m.y + 102.0 + i as f32 * 48.0;
                    fb.fill_rect(m.x + 22.0, ry + 42.0, m.x + m.w - 22.0, ry + 43.0, BORDER_LIGHT);
                    let lbl = app.info.application_label.as_deref().unwrap_or(&app.info.package);
                    fb.draw_text(lbl, m.x + 22.0, ry + 18.0, 12.5, INK);
                    fb.draw_text(&app.info.package, m.x + 22.0, ry + 34.0, 10.0, MUTED);
                    draw_pill_outline(fb, lay.app_remove_btns[i], "Hapus", DANGER, BORDER_SAGE, DANGER_BG, false);
                }
            }
        }
    }
}

pub(crate) fn run_manager_window(
    devices_dir: std::path::PathBuf,
    default_dir: std::path::PathBuf,
) -> Result<(), String> {
    use winit::event::{ElementState, Event, MouseButton, WindowEvent};
    use winit::event_loop::{ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};

    let entries = manager_entries(&devices_dir, &default_dir);
    let draft = entries
        .first()
        .map(|e| load_draft(&e.inst))
        .unwrap_or_else(|| {
            load_draft(&device::DeviceInstance {
                name: "Pixel 9 Pro".to_string(),
                slug: "pixel-9-pro".to_string(),
                api_level: 33,
                profile: device::DeviceProfile::Phablet,
                width: 412,
                height: 915,
                dpi: 420,
                ram_mb: 12288,
                dir: default_dir.clone(),
            })
        });
    let installed_apps = entries
        .first()
        .and_then(|e| engine::list_installed_apps(&e.inst.dir).ok())
        .unwrap_or_default();
    let (sdk_banner_title, sdk_banner_sub, sdk_images, sdk_avds) =
        match crate::avd_backend::find_android_sdk() {
            Some(sdk) => {
                let imgs = crate::avd_backend::list_system_images(&sdk);
                let avds = crate::avd_backend::list_avds(&sdk);
                let accel = crate::avd_backend::accel_status(&sdk);
                (
                    format!("Android SDK Terdeteksi · {} System Image · {} AVD", imgs.len(), avds.len()),
                    format!("{} · {} · ADB Siap", accel, sdk.display()),
                    imgs,
                    avds,
                )
            }
            None => (
                "Android SDK System Images (API 30-36)".to_string(),
                format!("Clean-Room {} · Snapshot Cepat · ADB Auto-Register", host_abi()),
                Vec::new(),
                Vec::new(),
            ),
        };
    let mut state = ManagerApp {
        devices_dir,
        default_dir,
        entries,
        selected: 0,
        filter: FilterTab::All,
        modal: ActiveModal::None,
        modal_tab: ModalTab::Config,
        draft,
        confirm: None,
        new_preset: 1,
        new_api: 3,
        installed_apps,
        status: String::new(),
        window: None,
        presenter: None,
        composed: None,
        win_w: 1020.0,
        win_h: 640.0,
        dpr: 1.0,
        dirty: true,
        cursor_pos: None,
        hover: None,
        running: std::collections::HashMap::new(),
        view_gallery: false,
        gallery_filter: crate::gallery::GalleryFilter::All,
        gallery_hits: None,
        sdk_banner_title,
        sdk_banner_sub,
        search_query: String::new(),
        search_focused: false,
        sdk_images,
        sdk_avds,
    };

    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    event_loop
        .run(move |event, elwt| match event {
            Event::Resumed => {
                if state.window.is_none() {
                    let attrs = winit::window::WindowBuilder::new()
                        .with_title("NyawitDroid — Pengelola Perangkat Virtual")
                        .with_min_inner_size(winit::dpi::LogicalSize::new(860.0, 560.0))
                        .with_inner_size(winit::dpi::LogicalSize::new(state.win_w, state.win_h));
                    if let Ok(window) = attrs.build(elwt) {
                        let window = std::sync::Arc::new(window);
                        state.dpr = window.scale_factor().max(1.0) as f32;
                        let phys = window.inner_size();
                        state.presenter =
                            ActivePresenter::new(window.clone(), phys.width, phys.height, false)
                                .ok();
                        crate::center_window_on_primary(&window);
                        state.window = Some(window);
                    }
                }
            }
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => elwt.exit(),
                WindowEvent::DroppedFile(path) => {
                    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("apk")) {
                        state.install_apk_file(&path);
                    }
                }
                WindowEvent::Resized(size) => {
                    if let Some(win) = &state.window {
                        let dpr = win.scale_factor().max(1.0);
                        state.dpr = dpr as f32;
                        state.win_w = (size.width as f64 / dpr).round().max(640.0) as u32 as f32;
                        state.win_h = (size.height as f64 / dpr).round().max(480.0) as u32 as f32;
                    }
                    if let Some(p) = &mut state.presenter {
                        p.resize(size.width, size.height);
                    }
                    state.dirty = true;
                }
                WindowEvent::CursorMoved { position, .. } => {
                    state.cursor_pos = Some((position.x, position.y));
                    if let Some(win) = &state.window {
                        let inner = win.inner_size();
                        let lx = position.x * state.win_w as f64 / inner.width.max(1) as f64;
                        let ly = position.y * state.win_h as f64 / inner.height.max(1) as f64;
                        let lay = manager_layout(state.win_w, state.win_h, &state.entries, state.filter);
                        let nh = lay.hit(lx as f32, ly as f32, state.modal, state.modal_tab, state.installed_apps.len());
                        if nh != state.hover {
                            state.hover = nh;
                            state.dirty = true;
                        }
                    }
                }
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Left,
                    ..
                } => {
                    if let (Some((cx, cy)), Some(win)) = (state.cursor_pos, state.window.clone()) {
                        let inner = win.inner_size();
                        let lx = (cx * state.win_w as f64 / inner.width.max(1) as f64) as f32;
                        let ly = (cy * state.win_h as f64 / inner.height.max(1) as f64) as f32;
                        if state.view_gallery {
                            if let Some(hits) = state.gallery_hits.take() {
                                if hits.close_or_back.contains(lx, ly) {
                                    state.view_gallery = false;
                                    state.dirty = true;
                                    return;
                                }
                                for (tab, r) in &hits.tabs {
                                    if r.contains(lx, ly) {
                                        state.gallery_filter = *tab;
                                        state.dirty = true;
                                        return;
                                    }
                                }
                                for (cat, r) in &hits.sidebar_cats {
                                    if r.contains(lx, ly) {
                                        state.gallery_filter = crate::gallery::GalleryFilter::Category(*cat);
                                        state.dirty = true;
                                        return;
                                    }
                                }
                                for (spec, r) in &hits.cards {
                                    if r.contains(lx, ly) {
                                        let mgr = device::DeviceManager::new(&state.devices_dir);
                                        let profile = if spec.width >= 600 {
                                            device::DeviceProfile::Tablet
                                        } else {
                                            device::DeviceProfile::Phablet
                                        };
                                        let (lw, lh) = if spec.width > spec.height {
                                            (800, ((800.0 * spec.height as f32 / spec.width as f32).round() as u32).max(400))
                                        } else {
                                            (412, ((412.0 * spec.height as f32 / spec.width as f32).round() as u32).max(640))
                                        };
                                        let _ = mgr.create_with_specs(
                                            spec.name,
                                            spec.api.min(35),
                                            profile,
                                            lw,
                                            lh,
                                            if spec.width >= 600 { 240 } else { 420 },
                                            8192,
                                        );
                                        state.reload();
                                        state.view_gallery = false;
                                        state.status = format!("Frame dipilih: {}", spec.name);
                                        state.dirty = true;
                                        return;
                                    }
                                }
                                state.gallery_hits = Some(hits);
                            }
                            return;
                        }
                        // Click on sidebar search pill (`12, 54, SIDEBAR_W-24, 28`)
                        let search_r = ChromeRect { x: 12.0, y: 54.0, w: SIDEBAR_W - 24.0, h: 28.0 };
                        state.search_focused = search_r.contains(lx, ly);
                        if state.search_focused {
                            state.dirty = true;
                            return;
                        }
                        let lay = manager_layout(state.win_w, state.win_h, &state.entries, state.filter);
                        if lay.sdk_btn.contains(lx, ly) {
                            state.modal = ActiveModal::SdkManager;
                            state.dirty = true;
                            return;
                        }
                        if let Some(act) = lay.hit(lx, ly, state.modal, state.modal_tab, state.installed_apps.len()) {
                            state.handle(act);
                        }
                    }
                }
                WindowEvent::KeyboardInput { event: ke, .. } => {
                    if ke.state == ElementState::Pressed {
                        if ke.physical_key == PhysicalKey::Code(KeyCode::Escape) {
                            if !state.search_query.is_empty() {
                                state.search_query.clear();
                                state.search_focused = false;
                                state.dirty = true;
                            } else if state.view_gallery {
                                state.view_gallery = false;
                                state.dirty = true;
                            } else if !matches!(state.modal, ActiveModal::None) {
                                state.modal = ActiveModal::None;
                                state.dirty = true;
                            } else {
                                elwt.exit();
                            }
                        } else if state.search_focused {
                            if ke.physical_key == PhysicalKey::Code(KeyCode::Backspace) {
                                state.search_query.pop();
                                state.dirty = true;
                            } else if let Some(txt) = ke.text.as_deref() {
                                for c in txt.chars().filter(|c| !c.is_control()) {
                                    if state.search_query.len() < 28 {
                                        state.search_query.push(c);
                                    }
                                }
                                state.dirty = true;
                            }
                        }
                    }
                }
                WindowEvent::RedrawRequested => {
                    draw_manager_frame(&mut state);
                    if let (Some(p), Some(fb)) = (&mut state.presenter, state.composed.as_ref()) {
                        let _ = p.present(fb);
                    }
                    state.dirty = false;
                }
                _ => {}
            },
            Event::AboutToWait => {
                let before = state.running.len();
                state.running.retain(|_, ch| matches!(ch.try_wait(), Ok(None)));
                if state.running.len() != before {
                    state.dirty = true;
                }
                if state.dirty {
                    if let Some(win) = &state.window {
                        win.request_redraw();
                    }
                }
                elwt.set_control_flow(ControlFlow::WaitUntil(
                    std::time::Instant::now() + std::time::Duration::from_millis(500),
                ));
            }
            _ => {}
        })
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod manager_tests {
    use super::*;

    fn sample_entries(dir: &std::path::Path) -> Vec<ManagerEntry> {
        vec![
            ManagerEntry {
                inst: device::DeviceInstance {
                    name: "Pixel 9 Pro".into(),
                    slug: "pixel-9-pro".into(),
                    api_level: 35,
                    profile: device::DeviceProfile::Phablet,
                    width: 428,
                    height: 952,
                    dpi: 480,
                    ram_mb: 12288,
                    dir: dir.join("pixel-9-pro"),
                },
                is_default: true,
                avd_name: None,
                has_play_store: false,
            },
            ManagerEntry {
                inst: device::DeviceInstance {
                    name: "Galaxy S24 Ultra".into(),
                    slug: "galaxy-s24-ultra".into(),
                    api_level: 34,
                    profile: device::DeviceProfile::Phablet,
                    width: 412,
                    height: 915,
                    dpi: 440,
                    ram_mb: 8192,
                    dir: dir.join("galaxy-s24"),
                },
                is_default: false,
                avd_name: None,
                has_play_store: false,
            },
            ManagerEntry {
                inst: device::DeviceInstance {
                    name: "Pixel Fold 2".into(),
                    slug: "pixel-fold-2".into(),
                    api_level: 35,
                    profile: device::DeviceProfile::Tablet,
                    width: 720,
                    height: 820,
                    dpi: 360,
                    ram_mb: 16384,
                    dir: dir.join("pixel-fold-2"),
                },
                is_default: false,
                avd_name: None,
                has_play_store: false,
            },
            ManagerEntry {
                inst: device::DeviceInstance {
                    name: "Pixel Tablet".into(),
                    slug: "pixel-tablet".into(),
                    api_level: 34,
                    profile: device::DeviceProfile::Tablet,
                    width: 800,
                    height: 1280,
                    dpi: 240,
                    ram_mb: 8192,
                    dir: dir.join("pixel-tablet"),
                },
                is_default: false,
                avd_name: None,
                has_play_store: false,
            },
        ]
    }

    #[test]
    fn entries_separate_default_and_named_devices() {
        let root = std::env::temp_dir().join(format!("nyawit-mgr-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let devices = root.join("devices");
        let default_dir = root.join("instances").join("default");
        device::DeviceManager::new(&devices)
            .create_with_specs("Pixel 9", 34, device::DeviceProfile::Phablet, 411, 892, 460, 12288)
            .unwrap();
        device::DeviceInstance {
            name: "Pixel 7".into(),
            slug: "pixel-7".into(),
            api_level: 33,
            profile: device::DeviceProfile::Phablet,
            width: 412,
            height: 915,
            dpi: 420,
            ram_mb: 8192,
            dir: default_dir.clone(),
        }
        .save()
        .unwrap();
        let entries = manager_entries(&devices, &default_dir);
        assert_eq!(entries.len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn manager_layout_has_no_overlaps_or_overflows() {
        let dir = std::env::temp_dir().join("nyawit-lay");
        let entries = sample_entries(&dir);
        for (w, h) in [(860.0, 560.0), (1020.0, 640.0), (1280.0, 760.0)] {
            let lay = manager_layout(w, h, &entries, FilterTab::All);
            assert_eq!(lay.cards.len(), 4);
            for (_, card, atur, boot) in &lay.cards {
                assert!(card.x >= SIDEBAR_W + PAD - 1.0);
                assert!(card.x + card.w <= w - PAD + 1.0);
                assert!(atur.x + atur.w < boot.x);
                assert!(boot.x + boot.w <= card.x + card.w);
            }
        }
    }

    #[test]
    fn render_manager_screenshot_smoke() {
        let dir = std::env::temp_dir().join(format!("nyawit-ref3-{}", std::process::id()));
        let entries = sample_entries(&dir);
        let draft = load_draft(&entries[0].inst);
        let mut app = ManagerApp {
            devices_dir: dir.clone(),
            default_dir: dir,
            entries,
            selected: 0,
            filter: FilterTab::All,
            modal: ActiveModal::None,
            modal_tab: ModalTab::Config,
            draft,
            confirm: None,
            new_preset: 1,
            new_api: 3,
            installed_apps: Vec::new(),
            status: String::new(),
            window: None,
            presenter: None,
            composed: None,
            win_w: 1020.0,
            win_h: 640.0,
            dpr: 1.0,
            dirty: true,
            cursor_pos: None,
            hover: None,
            running: std::collections::HashMap::new(),
            view_gallery: false,
            gallery_filter: crate::gallery::GalleryFilter::All,
            gallery_hits: None,
            sdk_banner_title: "Android SDK Terdeteksi · 1 System Image · 1 AVD".to_string(),
            sdk_banner_sub: "WHPX(10.0.26300) · ADB Siap".to_string(),
            search_query: String::new(),
            search_focused: false,
            sdk_images: vec![crate::avd_backend::SdkImageInfo {
                api_dir: "android-37.0".to_string(),
                tag: "google_apis_playstore".to_string(),
                abi: "x86_64".to_string(),
                path: std::path::PathBuf::from("sdk"),
            }],
            sdk_avds: vec![crate::avd_backend::AvdInfo {
                name: "Medium_Phone_API_37.0".to_string(),
                api_level: 36,
                width: 1080,
                height: 2400,
                ram_mb: 4096,
                abi: "x86_64".to_string(),
                has_play_store: true,
            }],
        };
        draw_manager_frame(&mut app);
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("exact-manager.png");
        if let Some(fb) = app.composed.as_ref() {
            let _ = fb.write_png(&out);
        }

        // Also capture the Settings modal
        app.modal = ActiveModal::Settings;
        draw_manager_frame(&mut app);
        let out2 = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("exact-manager-atur.png");
        if let Some(fb) = app.composed.as_ref() {
            let _ = fb.write_png(&out2);
        }

        // Also capture the SDK Manager modal
        app.modal = ActiveModal::SdkManager;
        draw_manager_frame(&mut app);
        let out3 = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("exact-manager-sdk.png");
        if let Some(fb) = app.composed.as_ref() {
            let _ = fb.write_png(&out3);
        }
    }
}
