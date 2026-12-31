//! Device Manager GUI — extracted from `main.rs` so the entry screen
//! stays modular and layout geometry is unit-tested against overlaps.
//!
//! `nyctl` with no boot flags opens here instead of a single hardwired
//! simulator: every device (hardware definition in `device.conf` +
//! runtime settings in `settings.conf`) can be inspected, edited,
//! cloned, created, erased, deleted, and run side by side.

use crate::{desktop, ActivePresenter, SDK_PRESETS};
use gfx::chrome::ChromeRect;

#[derive(Debug, Clone)]
struct ManagerEntry {
    inst: device::DeviceInstance,
    is_default: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManagerAction {
    SelectRow(usize),
    RunRow(usize),
    NewPresetPrev,
    NewPresetNext,
    NewApiPrev,
    NewApiNext,
    NewDevice,
    NameField,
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
    RunSelected,
    CloneDevice,
    EraseSettings,
    DeleteDevice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManagerConfirm {
    EraseSettings,
    DeleteDevice,
}

/// Editable copy of one device: hardware definition fields plus the
/// runtime settings that will be written back to `settings.conf`.
#[derive(Debug, Clone)]
struct ManagerDraft {
    name: String,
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

const MANAGER_APIS: [u32; 6] = [30, 31, 32, 33, 34, 35];
const MGR_ROW_H: f32 = 42.0;
const CARD_PAD: f32 = 16.0;
const LABEL_COL_W: f32 = 104.0;
const LEFT_CARD_X: f32 = 16.0;
const LEFT_CARD_W: f32 = 300.0;
const RIGHT_CARD_X: f32 = 332.0;
const CARD_TOP: f32 = 64.0;
const BOTTOM_BAR_H: f32 = 44.0;

fn manager_entries(
    devices_dir: &std::path::Path,
    default_dir: &std::path::Path,
) -> Vec<ManagerEntry> {
    let default_inst = device::DeviceInstance::load_from_dir(default_dir).unwrap_or_else(|_| {
        device::DeviceInstance {
            name: "Pixel 7".to_string(),
            slug: device::slugify("Pixel 7"),
            api_level: 33,
            profile: device::DeviceProfile::Phablet,
            width: 412,
            height: 915,
            dpi: 420,
            ram_mb: 8192,
            dir: default_dir.to_path_buf(),
        }
    });
    let mut out = vec![ManagerEntry {
        inst: default_inst,
        is_default: true,
    }];
    if let Ok(list) = device::DeviceManager::new(devices_dir).list() {
        for inst in list {
            out.push(ManagerEntry {
                inst,
                is_default: false,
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
        name: inst.name.clone(),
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

fn mtime_of(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

#[derive(Debug, Clone, Copy)]
struct ManagerLayout {
    left_card: ChromeRect,
    right_card: ChromeRect,
    info_box: ChromeRect,
    new_y: f32,
    rows: [ChromeRect; 24],
    row_count: usize,
    row_start: usize,
    run_row_btns: [ChromeRect; 24],
    new_preset_prev: ChromeRect,
    new_preset_next: ChromeRect,
    new_api_prev: ChromeRect,
    new_api_next: ChromeRect,
    new_device_btn: ChromeRect,
    name_field: ChromeRect,
    api_prev: ChromeRect,
    api_next: ChromeRect,
    preset_prev: ChromeRect,
    preset_next: ChromeRect,
    specs_y: f32,
    runtime_header_y: f32,
    appearance_btn: ChromeRect,
    wallpaper_prev: ChromeRect,
    wallpaper_next: ChromeRect,
    battery_minus: ChromeRect,
    battery_plus: ChromeRect,
    charging_btn: ChromeRect,
    network_btn: ChromeRect,
    gps_btn: ChromeRect,
    vol_minus: ChromeRect,
    vol_plus: ChromeRect,
    run_btn: ChromeRect,
    clone_btn: ChromeRect,
    erase_btn: ChromeRect,
    delete_btn: ChromeRect,
    dir_caption_y: f32,
}

fn manager_layout(win_w: f32, win_h: f32, entry_count: usize, scroll: usize) -> ManagerLayout {
    let r = |x: f32, y: f32, w: f32, h: f32| ChromeRect { x, y, w, h };
    let card_h = (win_h - CARD_TOP - BOTTOM_BAR_H).max(380.0);
    let card_bottom = CARD_TOP + card_h;
    let left_card = r(LEFT_CARD_X, CARD_TOP, LEFT_CARD_W, card_h);

    // Left panel: devices list, ADB info card, New Device form.
    let new_h = 128.0;
    let new_y = card_bottom - CARD_PAD - new_h;
    let info_h = 84.0;
    let info_y = new_y - 14.0 - info_h;
    let info_box = r(
        LEFT_CARD_X + 10.0,
        info_y,
        LEFT_CARD_W - 20.0,
        info_h,
    );

    let first_row_y = CARD_TOP + 32.0;
    let list_bottom = (info_y - 10.0).max(first_row_y);
    let visible = (((list_bottom - first_row_y) / MGR_ROW_H).floor() as i32).max(0) as usize;
    let row_start = scroll.min(entry_count.saturating_sub(1));
    let row_count = visible.min(entry_count.saturating_sub(row_start)).min(24);
    let mut rows = [r(0.0, 0.0, 0.0, 0.0); 24];
    let mut run_row_btns = [r(0.0, 0.0, 0.0, 0.0); 24];
    for i in 0..row_count {
        let y = first_row_y + i as f32 * MGR_ROW_H;
        rows[i] = r(LEFT_CARD_X + 10.0, y, LEFT_CARD_W - 20.0, MGR_ROW_H - 4.0);
        run_row_btns[i] = r(
            LEFT_CARD_X + 10.0 + LEFT_CARD_W - 20.0 - 52.0,
            y + 7.0,
            44.0,
            24.0,
        );
    }

    // Right detail card: consistent 16px padding on all four sides.
    let dw = (win_w - RIGHT_CARD_X - 16.0).max(320.0);
    let right_card = r(RIGHT_CARD_X, CARD_TOP, dw, card_h);
    let inner_x = RIGHT_CARD_X + CARD_PAD;
    let inner_w = dw - CARD_PAD * 2.0;
    let ctrl_x = inner_x + LABEL_COL_W;
    let ctrl_w = (inner_w - LABEL_COL_W).max(160.0);
    let ctrl_right = ctrl_x + ctrl_w;

    let mut y = CARD_TOP + 38.0;
    let name_field = r(ctrl_x, y, ctrl_w, 28.0);
    y += 36.0;
    // Full-width selector rows so labels like "33 (Android 13)" never collide with "<".
    let api_prev = r(ctrl_x, y, 28.0, 28.0);
    let api_next = r(ctrl_right - 28.0, y, 28.0, 28.0);
    y += 36.0;
    let preset_prev = r(ctrl_x, y, 28.0, 28.0);
    let preset_next = r(ctrl_right - 28.0, y, 28.0, 28.0);
    let specs_y = y + 46.0;
    let runtime_header_y = specs_y + 24.0;
    y = runtime_header_y + 10.0;

    let appearance_btn = r(ctrl_x, y, ctrl_w, 28.0);
    y += 34.0;
    let wallpaper_prev = r(ctrl_x, y, 28.0, 28.0);
    let wallpaper_next = r(ctrl_right - 28.0, y, 28.0, 28.0);
    y += 34.0;
    let battery_minus = r(ctrl_x, y, 28.0, 28.0);
    let battery_plus = r(ctrl_x + 76.0, y, 28.0, 28.0);
    let charging_btn = r(ctrl_x + 114.0, y, (ctrl_w - 114.0).max(80.0), 28.0);
    y += 34.0;
    let network_btn = r(ctrl_x, y, ctrl_w, 28.0);
    y += 34.0;
    let gps_btn = r(ctrl_x, y, ctrl_w, 28.0);
    y += 34.0;
    let vol_minus = r(ctrl_x, y, 28.0, 28.0);
    let vol_plus = r(ctrl_x + 76.0, y, 28.0, 28.0);

    // Action row anchored neatly to the bottom of the card with padding.
    let dir_caption_y = card_bottom - 12.0;
    let action_y = (y + 42.0).max(card_bottom - 68.0).min(card_bottom - 60.0);
    let gap = 8.0;
    let avail = inner_w - gap * 3.0;
    let run_w = (avail * 0.34).round();
    let clone_w = (avail * 0.20).round();
    let erase_w = (avail * 0.23).round();
    let del_w = (avail - run_w - clone_w - erase_w).max(60.0);
    let run_btn = r(inner_x, action_y, run_w, 34.0);
    let clone_btn = r(run_btn.x + run_btn.w + gap, action_y, clone_w, 34.0);
    let erase_btn = r(clone_btn.x + clone_btn.w + gap, action_y, erase_w, 34.0);
    let delete_btn = r(erase_btn.x + erase_btn.w + gap, action_y, del_w, 34.0);

    ManagerLayout {
        left_card,
        right_card,
        info_box,
        new_y,
        rows,
        row_count,
        row_start,
        run_row_btns,
        new_preset_prev: r(LEFT_CARD_X + 10.0, new_y + 24.0, 28.0, 26.0),
        new_preset_next: r(LEFT_CARD_X + LEFT_CARD_W - 38.0, new_y + 24.0, 28.0, 26.0),
        new_api_prev: r(LEFT_CARD_X + 10.0, new_y + 58.0, 28.0, 26.0),
        new_api_next: r(LEFT_CARD_X + LEFT_CARD_W - 38.0, new_y + 58.0, 28.0, 26.0),
        new_device_btn: r(LEFT_CARD_X + 10.0, new_y + 92.0, LEFT_CARD_W - 20.0, 30.0),
        name_field,
        api_prev,
        api_next,
        preset_prev,
        preset_next,
        specs_y,
        runtime_header_y,
        appearance_btn,
        wallpaper_prev,
        wallpaper_next,
        battery_minus,
        battery_plus,
        charging_btn,
        network_btn,
        gps_btn,
        vol_minus,
        vol_plus,
        run_btn,
        clone_btn,
        erase_btn,
        delete_btn,
        dir_caption_y,
    }
}

impl ManagerLayout {
    fn hit(&self, x: f32, y: f32) -> Option<ManagerAction> {
        use ManagerAction::*;
        for i in 0..self.row_count {
            if self.run_row_btns[i].contains(x, y) {
                return Some(RunRow(self.row_start + i));
            }
            if self.rows[i].contains(x, y) {
                return Some(SelectRow(self.row_start + i));
            }
        }
        let hits: [(ChromeRect, ManagerAction); 24] = [
            (self.new_preset_prev, NewPresetPrev),
            (self.new_preset_next, NewPresetNext),
            (self.new_api_prev, NewApiPrev),
            (self.new_api_next, NewApiNext),
            (self.new_device_btn, NewDevice),
            (self.name_field, NameField),
            (self.api_prev, DefApiPrev),
            (self.api_next, DefApiNext),
            (self.preset_prev, DefPresetPrev),
            (self.preset_next, DefPresetNext),
            (self.appearance_btn, ToggleDark),
            (self.wallpaper_prev, WallpaperPrev),
            (self.wallpaper_next, WallpaperNext),
            (self.battery_minus, BatteryMinus),
            (self.battery_plus, BatteryPlus),
            (self.charging_btn, ToggleCharging),
            (self.network_btn, CycleNetwork),
            (self.gps_btn, CycleGps),
            (self.vol_minus, VolMinus),
            (self.vol_plus, VolPlus),
            (self.run_btn, RunSelected),
            (self.clone_btn, CloneDevice),
            (self.erase_btn, EraseSettings),
            (self.delete_btn, DeleteDevice),
        ];
        hits.into_iter()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, action)| action)
    }
}

struct ManagerApp {
    devices_dir: std::path::PathBuf,
    default_dir: std::path::PathBuf,
    entries: Vec<ManagerEntry>,
    selected: usize,
    list_scroll: usize,
    draft: ManagerDraft,
    editing_name: bool,
    confirm: Option<ManagerConfirm>,
    new_preset: usize,
    new_api: usize,
    status: String,
    window: Option<std::sync::Arc<winit::window::Window>>,
    presenter: Option<ActivePresenter>,
    composed: Option<gfx::Framebuffer>,
    win_w: f32,
    win_h: f32,
    dpr: f32,
    dirty: bool,
    cursor_pos: Option<(f64, f64)>,
    hover: Option<ManagerAction>,
    running: std::collections::HashMap<String, std::process::Child>,
    settings_mtime: Option<std::time::SystemTime>,
    device_mtime: Option<std::time::SystemTime>,
}

impl ManagerApp {
    fn reload(&mut self) {
        self.entries = manager_entries(&self.devices_dir, &self.default_dir);
        if self.selected >= self.entries.len() {
            self.selected = self.entries.len().saturating_sub(1);
        }
        self.confirm = None;
        self.editing_name = false;
        if let Some(entry) = self.entries.get(self.selected) {
            self.draft = load_draft(&entry.inst);
        }
        self.capture_mtimes();
        self.dirty = true;
    }

    fn selected_entry(&self) -> Option<&ManagerEntry> {
        self.entries.get(self.selected)
    }

    fn is_running(&self, dir: &std::path::Path) -> bool {
        self.running.contains_key(&*dir.to_string_lossy())
    }

    fn capture_mtimes(&mut self) {
        if let Some(entry) = self.entries.get(self.selected) {
            self.settings_mtime =
                mtime_of(&engine::sensors::existing_settings_path(&entry.inst.dir));
            self.device_mtime = mtime_of(&entry.inst.dir.join("device.conf"));
        }
    }

    fn save_definition(&mut self) {
        let running = self
            .selected_entry()
            .map(|e| self.is_running(&e.inst.dir.clone()))
            .unwrap_or(false);
        let Some(entry) = self.entries.get_mut(self.selected) else {
            return;
        };
        entry.inst.api_level = self.draft.api;
        entry.inst.profile = self.draft.profile;
        entry.inst.width = self.draft.width;
        entry.inst.height = self.draft.height;
        entry.inst.dpi = self.draft.dpi;
        entry.inst.ram_mb = self.draft.ram_mb;
        let name = entry.inst.name.clone();
        match entry.inst.save() {
            Ok(()) => {
                self.status = if running {
                    format!("Saved {name} definition (applies on next run)")
                } else {
                    format!("Saved {name} definition")
                }
            }
            Err(e) => self.status = format!("Save failed: {e}"),
        }
        self.capture_mtimes();
        self.dirty = true;
    }

    fn save_settings(&mut self) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        save_draft_settings(&entry.inst, &self.draft);
        let inbox = entry.inst.dir.join("inbox");
        let _ = std::fs::create_dir_all(&inbox);
        let _ = std::fs::write(inbox.join("reload_state.flag"), "1");
        self.capture_mtimes();
        self.dirty = true;
    }

    fn run_entry(&mut self, index: usize) {
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        let inst = entry.inst.clone();
        let name = inst.name.clone();
        let is_default = entry.is_default;
        let dir = inst.dir.clone();
        let key = dir.to_string_lossy().into_owned();
        if self
            .running
            .get_mut(&key)
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
        {
            let mut child = self.running.remove(&key).expect("checked above");
            let kill_res = child.kill();
            eprintln!("[manager] stop {name}: kill={kill_res:?}");
            self.status = format!("Stopped {name}");
            self.dirty = true;
            return;
        }
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => {
                self.status = format!("Run failed: {e}");
                self.dirty = true;
                return;
            }
        };
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("sim");
        if is_default {
            cmd.arg("--instance-dir").arg(&dir);
        } else {
            cmd.arg("--device")
                .arg(&name)
                .arg("--devices-dir")
                .arg(&self.devices_dir);
        }
        match cmd.spawn() {
            Ok(child) => {
                self.running.insert(key, child);
                self.status = format!("Started {name}");
            }
            Err(e) => self.status = format!("Run failed: {e}"),
        }
        self.dirty = true;
    }

    fn clone_selected(&mut self) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let src = entry.inst.clone();
        let mgr = device::DeviceManager::new(&self.devices_dir);
        for n in 2..100 {
            let new_name = format!("{} {n}", src.name);
            match mgr.create_with_specs(
                &new_name,
                src.api_level,
                src.profile,
                src.width,
                src.height,
                src.dpi,
                src.ram_mb,
            ) {
                Ok(created) => {
                    save_draft_settings(&created, &self.draft);
                    self.status = format!("Cloned to {new_name}");
                    self.reload();
                    if let Some(pos) = self.entries.iter().position(|e| e.inst.name == new_name) {
                        self.selected = pos;
                        self.draft = load_draft(&self.entries[pos].inst);
                    }
                    self.capture_mtimes();
                    self.dirty = true;
                    return;
                }
                Err(device::DeviceError::AlreadyExists(_)) => continue,
                Err(e) => {
                    self.status = format!("Clone failed: {e}");
                    self.dirty = true;
                    return;
                }
            }
        }
        self.status = "Clone failed: no free name".to_string();
        self.dirty = true;
    }

    fn handle(&mut self, action: ManagerAction) {
        use ManagerAction::*;
        let was = self.confirm;
        self.confirm = None;
        match (action, was) {
            (EraseSettings, Some(ManagerConfirm::EraseSettings)) => {
                self.erase_selected_settings();
                self.dirty = true;
                return;
            }
            (DeleteDevice, Some(ManagerConfirm::DeleteDevice)) => {
                self.delete_selected();
                self.dirty = true;
                return;
            }
            (EraseSettings, _) => {
                self.confirm = Some(ManagerConfirm::EraseSettings);
                self.status = "Click Erase again to confirm".to_string();
                self.dirty = true;
                return;
            }
            (DeleteDevice, _) => {
                self.confirm = Some(ManagerConfirm::DeleteDevice);
                self.status = "Click Delete again to confirm".to_string();
                self.dirty = true;
                return;
            }
            _ => {}
        }
        match action {
            SelectRow(i) => {
                self.selected = i;
                self.editing_name = false;
                if let Some(entry) = self.entries.get(i) {
                    self.draft = load_draft(&entry.inst);
                }
            }
            RunRow(i) => self.run_entry(i),
            RunSelected => self.run_entry(self.selected),
            CloneDevice => self.clone_selected(),
            NewPresetPrev => {
                self.new_preset = (self.new_preset + device::DEVICE_PRESETS.len() - 1)
                    % device::DEVICE_PRESETS.len();
            }
            NewPresetNext => {
                self.new_preset = (self.new_preset + 1) % device::DEVICE_PRESETS.len();
            }
            NewApiPrev => {
                let i = MANAGER_APIS
                    .iter()
                    .position(|&a| a == MANAGER_APIS[self.new_api]);
                self.new_api = i.map(|i| i.saturating_sub(1)).unwrap_or(0);
            }
            NewApiNext => {
                self.new_api = (self.new_api + 1).min(MANAGER_APIS.len() - 1);
            }
            NewDevice => self.create_device(),
            NameField => {
                self.editing_name = true;
                self.status = "Type a name, Enter to save, Esc to cancel".to_string();
            }
            DefApiPrev => {
                let i = MANAGER_APIS
                    .iter()
                    .position(|&a| a == self.draft.api)
                    .unwrap_or(3);
                self.draft.api = MANAGER_APIS[i.saturating_sub(1)];
                self.save_definition();
            }
            DefApiNext => {
                let i = MANAGER_APIS
                    .iter()
                    .position(|&a| a == self.draft.api)
                    .unwrap_or(3);
                self.draft.api = MANAGER_APIS[(i + 1).min(MANAGER_APIS.len() - 1)];
                self.save_definition();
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
                self.draft.profile = if p.width >= 600 {
                    device::DeviceProfile::Tablet
                } else if p.width >= 400 {
                    device::DeviceProfile::Phablet
                } else {
                    device::DeviceProfile::Phone
                };
                self.save_definition();
            }
            ToggleDark => {
                self.draft.dark = !self.draft.dark;
                self.save_settings();
            }
            WallpaperPrev => {
                self.draft.sensors.wallpaper_id = (self.draft.sensors.wallpaper_id + 3) % 4;
                self.save_settings();
            }
            WallpaperNext => {
                self.draft.sensors.wallpaper_id = (self.draft.sensors.wallpaper_id + 1) % 4;
                self.save_settings();
            }
            BatteryMinus => {
                self.draft.sensors.battery_pct = self.draft.sensors.battery_pct.saturating_sub(10);
                self.save_settings();
            }
            BatteryPlus => {
                self.draft.sensors.battery_pct = (self.draft.sensors.battery_pct + 10).min(100);
                self.save_settings();
            }
            ToggleCharging => {
                self.draft.sensors.battery_charging = !self.draft.sensors.battery_charging;
                self.save_settings();
            }
            CycleNetwork => {
                use engine::sensors::NetworkMode;
                let order = [
                    NetworkMode::Wifi,
                    NetworkMode::FiveG,
                    NetworkMode::Lte,
                    NetworkMode::Slow3G,
                    NetworkMode::Offline,
                ];
                let cur = order
                    .iter()
                    .position(|&m| m == self.draft.sensors.network)
                    .unwrap_or(0);
                self.draft.sensors.network = order[(cur + 1) % order.len()];
                self.save_settings();
            }
            CycleGps => {
                self.draft.sensors.cycle_gps_preset();
                self.save_settings();
            }
            VolMinus => {
                self.draft.vol = self.draft.vol.saturating_sub(1);
                self.save_settings();
            }
            VolPlus => {
                self.draft.vol = (self.draft.vol + 1).min(15);
                self.save_settings();
            }
            EraseSettings | DeleteDevice => {}
        }
        self.capture_mtimes();
        self.dirty = true;
    }

    fn create_device(&mut self) {
        let preset = &device::DEVICE_PRESETS[self.new_preset];
        let api = MANAGER_APIS[self.new_api];
        let profile = if preset.width >= 600 {
            device::DeviceProfile::Tablet
        } else if preset.width >= 400 {
            device::DeviceProfile::Phablet
        } else {
            device::DeviceProfile::Phone
        };
        let mgr = device::DeviceManager::new(&self.devices_dir);
        for n in 1..100 {
            let name = if n == 1 {
                preset.name.to_string()
            } else {
                format!("{} {n}", preset.name)
            };
            match mgr.create_with_specs(
                &name,
                api,
                profile,
                preset.width,
                preset.height,
                preset.dpi,
                preset.ram_mb,
            ) {
                Ok(_) => {
                    self.status = format!("Created {name}");
                    self.reload();
                    if let Some(pos) = self.entries.iter().position(|e| e.inst.name == name) {
                        self.selected = pos;
                        self.draft = load_draft(&self.entries[pos].inst);
                    }
                    self.dirty = true;
                    return;
                }
                Err(device::DeviceError::AlreadyExists(_)) => continue,
                Err(e) => {
                    self.status = format!("Create failed: {e}");
                    self.dirty = true;
                    return;
                }
            }
        }
        self.status = "Create failed: too many similar devices".to_string();
        self.dirty = true;
    }

    fn erase_selected_settings(&mut self) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let inst = entry.inst.clone();
        if self.is_running(&inst.dir) {
            self.status = "Stop the simulator first".to_string();
            self.dirty = true;
            return;
        }
        let dir = inst.dir.clone();
        for f in [
            engine::sensors::SETTINGS_FILE,
            engine::sensors::LEGACY_STATE_FILE,
        ] {
            let _ = std::fs::remove_file(dir.join(f));
        }
        for sub in ["apps", "data", "screenshots"] {
            let p = dir.join(sub);
            let _ = std::fs::remove_dir_all(&p);
            let _ = std::fs::create_dir_all(&p);
        }
        self.status = "Settings erased (apps/data cleared)".to_string();
        self.draft = load_draft(&inst);
        self.capture_mtimes();
    }

    fn delete_selected(&mut self) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        if entry.is_default {
            self.status = "Default device cannot be deleted — Erase instead".to_string();
            self.dirty = true;
            return;
        }
        let name = entry.inst.name.clone();
        if self.is_running(&entry.inst.dir.clone()) {
            self.status = "Stop the simulator first".to_string();
            self.dirty = true;
            return;
        }
        let mgr = device::DeviceManager::new(&self.devices_dir);
        match mgr.delete(&name) {
            Ok(()) => {
                self.status = format!("Deleted {name}");
                self.reload();
            }
            Err(e) => {
                self.status = format!("Delete failed: {e}");
                self.dirty = true;
            }
        }
    }

    fn commit_name_edit(&mut self) {
        self.editing_name = false;
        let new_name = self.draft.name.trim().to_string();
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let inst = entry.inst.clone();
        let is_default = entry.is_default;
        if new_name.is_empty() || new_name == inst.name {
            self.draft.name = inst.name.clone();
            self.dirty = true;
            return;
        }
        if is_default {
            let mut renamed = inst;
            renamed.name = new_name;
            match renamed.save() {
                Ok(()) => {
                    self.status = "Renamed device".to_string();
                    self.reload();
                }
                Err(e) => self.status = format!("Rename failed: {e}"),
            }
        } else {
            let old = inst.name.clone();
            let mgr = device::DeviceManager::new(&self.devices_dir);
            match mgr.rename(&old, &new_name) {
                Ok(_) => {
                    self.status = format!("Renamed to {new_name}");
                    self.reload();
                    if let Some(pos) = self.entries.iter().position(|e| e.inst.name == new_name) {
                        self.selected = pos;
                        self.draft = load_draft(&self.entries[pos].inst);
                    }
                }
                Err(e) => {
                    self.draft = load_draft(&inst);
                    self.status = format!("Rename failed: {e}");
                }
            }
        }
        self.dirty = true;
    }
}

fn mgr_button(
    fb: &mut gfx::Framebuffer,
    rect: ChromeRect,
    label: &str,
    bg: u32,
    fg: u32,
    hovered: bool,
) {
    let fill = if hovered {
        lift_argb(bg, 18)
    } else {
        bg
    };
    fb.fill_round_rect(rect.x, rect.y, rect.w, rect.h, 7.0, fill);
    if hovered {
        fb.stroke_round_rect(rect.x, rect.y, rect.w, rect.h, 7.0, 1.0, 0x33FFFFFF);
    }
    let tw = fb.measure_text(label, 12.0);
    fb.draw_text(
        label,
        rect.center_x() - tw * 0.5,
        rect.center_y() + 4.5,
        12.0,
        fg,
    );
}

fn lift_argb(color: u32, amount: u8) -> u32 {
    let a = color & 0xFF00_0000;
    let r = (((color >> 16) & 0xFF) as u16 + amount as u16).min(255) as u32;
    let g = (((color >> 8) & 0xFF) as u16 + amount as u16).min(255) as u32;
    let b = ((color & 0xFF) as u16 + amount as u16).min(255) as u32;
    a | (r << 16) | (g << 8) | b
}

fn draw_selector_value(
    fb: &mut gfx::Framebuffer,
    prev: ChromeRect,
    next: ChromeRect,
    text: &str,
    color: u32,
    bg: u32,
) {
    let gap_x = prev.x + prev.w + 4.0;
    let gap_w = (next.x - 4.0 - gap_x).max(0.0);
    fb.fill_round_rect(gap_x, prev.y, gap_w, prev.h, 7.0, bg);
    let shown = gfx::home::truncate_label(fb, text, 12.0, (gap_w - 14.0).max(20.0));
    let tw = fb.measure_text(&shown, 12.0);
    fb.draw_text(
        &shown,
        gap_x + (gap_w - tw) * 0.5,
        prev.center_y() + 4.5,
        12.0,
        color,
    );
}

fn draw_manager_frame(state: &mut ManagerApp) {
    let c = desktop::DesktopTheme::Dark.colors();
    let scale = state.dpr.max(1.0);
    let (pw, ph) = (
        (state.win_w * scale).round().max(1.0) as u32,
        (state.win_h * scale).round().max(1.0) as u32,
    );
    let out = match &mut state.composed {
        Some(fb) if fb.width == pw && fb.height == ph && (fb.scale - scale).abs() < 0.001 => fb,
        slot => slot.insert(gfx::Framebuffer::new_hidpi(
            state.win_w.max(1.0) as u32,
            state.win_h.max(1.0) as u32,
            scale,
            c.desk,
        )),
    };
    let fb = out;
    fb.fill_gradient_v(c.desk, c.desk_bottom);
    let lay = manager_layout(state.win_w, state.win_h, state.entries.len(), state.list_scroll);
    let hover = state.hover;
    let running_keys: std::collections::HashSet<String> = state.running.keys().cloned().collect();

    // Header
    fb.draw_text("NyawitDroid Device Manager", 20.0, 34.0, 19.0, c.text_primary);
    fb.draw_text(
        "Create, configure and run devices — each keeps its own settings & ADB port.",
        20.0,
        52.0,
        11.0,
        c.text_secondary,
    );

    // Left panel
    fb.fill_round_rect(
        lay.left_card.x,
        lay.left_card.y,
        lay.left_card.w,
        lay.left_card.h,
        12.0,
        c.panel,
    );
    fb.stroke_round_rect(
        lay.left_card.x,
        lay.left_card.y,
        lay.left_card.w,
        lay.left_card.h,
        12.0,
        1.0,
        c.panel_border,
    );
    fb.draw_text("DEVICES", LEFT_CARD_X + 14.0, CARD_TOP + 20.0, 10.5, c.text_secondary);

    for i in 0..lay.row_count {
        let entry = &state.entries[lay.row_start + i];
        let rect = lay.rows[i];
        let selected = lay.row_start + i == state.selected;
        let row_hovered = hover == Some(ManagerAction::SelectRow(lay.row_start + i));
        if selected {
            fb.fill_round_rect(rect.x, rect.y, rect.w, rect.h, 8.0, c.button_active);
        } else if row_hovered {
            fb.fill_round_rect(rect.x, rect.y, rect.w, rect.h, 8.0, c.button);
        }
        let running = running_keys.contains(&*entry.inst.dir.to_string_lossy());
        let dot = if running { 0xFF22_C55E } else { 0xFF64_748B };
        fb.fill_circle(rect.x + 12.0, rect.y + 15.0, 4.0, dot);
        if running {
            fb.stroke_circle(rect.x + 12.0, rect.y + 15.0, 6.2, 1.2, dot);
        }
        let max_name_w = (lay.run_row_btns[i].x - rect.x - 30.0).max(40.0);
        let name_txt = gfx::home::truncate_label(fb, &entry.inst.name, 12.5, max_name_w);
        let sub = format!(
            "API {} · {}×{} · {}dpi{}",
            entry.inst.api_level,
            entry.inst.width,
            entry.inst.height,
            entry.inst.dpi,
            if entry.is_default { " · default" } else { "" }
        );
        let sub_txt = gfx::home::truncate_label(fb, &sub, 10.0, max_name_w);
        fb.draw_text(
            &name_txt,
            rect.x + 24.0,
            rect.y + 17.0,
            12.5,
            if selected { c.accent_text } else { c.text_primary },
        );
        fb.draw_text(
            &sub_txt,
            rect.x + 24.0,
            rect.y + 31.0,
            10.0,
            if selected { c.accent_text } else { c.text_secondary },
        );
        let btn_hovered = hover == Some(ManagerAction::RunRow(lay.row_start + i));
        if running {
            mgr_button(fb, lay.run_row_btns[i], "STOP", 0xFFB9_1C1C, 0xFFFF_FFFF, btn_hovered);
        } else {
            let run_bg = if selected { 0x38FF_FFFF } else { c.accent };
            mgr_button(fb, lay.run_row_btns[i], "RUN", run_bg, c.accent_text, btn_hovered);
        }
    }

    // ADB / Android Studio info box
    let ib = lay.info_box;
    fb.fill_round_rect(ib.x, ib.y, ib.w, ib.h, 10.0, c.button);
    fb.stroke_round_rect(ib.x, ib.y, ib.w, ib.h, 10.0, 1.0, c.panel_border);
    fb.draw_text("ADB / ANDROID STUDIO", ib.x + 12.0, ib.y + 17.0, 10.0, c.accent);
    for (line, dy) in [
        ("Running devices auto-register as", 33.0),
        ("emulator-#### (no adb connect).", 47.0),
        ("Runtime settings sync live with", 61.0),
        ("the active simulator window.", 75.0),
    ] {
        fb.draw_text(line, ib.x + 12.0, ib.y + dy, 10.5, c.text_secondary);
    }

    // New device section
    let new_y = lay.new_y;
    fb.draw_text("NEW DEVICE", LEFT_CARD_X + 14.0, new_y + 14.0, 10.5, c.text_secondary);
    mgr_button(fb, lay.new_preset_prev, "<", c.button, c.text_primary, hover == Some(ManagerAction::NewPresetPrev));
    mgr_button(fb, lay.new_preset_next, ">", c.button, c.text_primary, hover == Some(ManagerAction::NewPresetNext));
    draw_selector_value(
        fb,
        lay.new_preset_prev,
        lay.new_preset_next,
        device::DEVICE_PRESETS[state.new_preset].name,
        c.text_primary,
        c.desk,
    );
    mgr_button(fb, lay.new_api_prev, "<", c.button, c.text_primary, hover == Some(ManagerAction::NewApiPrev));
    mgr_button(fb, lay.new_api_next, ">", c.button, c.text_primary, hover == Some(ManagerAction::NewApiNext));
    draw_selector_value(
        fb,
        lay.new_api_prev,
        lay.new_api_next,
        &format!("Android API {}", MANAGER_APIS[state.new_api]),
        c.text_primary,
        c.desk,
    );
    mgr_button(
        fb,
        lay.new_device_btn,
        "+ New Device",
        c.accent,
        c.accent_text,
        hover == Some(ManagerAction::NewDevice),
    );

    // Detail panel
    let rc = lay.right_card;
    let lx = rc.x + CARD_PAD;
    fb.fill_round_rect(rc.x, rc.y, rc.w, rc.h, 12.0, c.panel);
    fb.stroke_round_rect(rc.x, rc.y, rc.w, rc.h, 12.0, 1.0, c.panel_border);
    if let Some(entry) = state.entries.get(state.selected) {
        let d = &state.draft;
        let selected_running = running_keys.contains(&*entry.inst.dir.to_string_lossy());
        fb.draw_text("DEVICE SETTINGS", lx, CARD_TOP + 20.0, 10.5, c.text_secondary);
        if selected_running {
            fb.fill_circle(lx + 118.0, CARD_TOP + 16.0, 4.0, 0xFF22_C55E);
            fb.draw_text("RUNNING", lx + 128.0, CARD_TOP + 20.0, 10.5, 0xFF22_C55E);
        }

        // Name field with focus highlight and visible caret
        fb.draw_text("Name", lx, lay.name_field.center_y() + 4.5, 12.0, c.text_secondary);
        let field_bg = if state.editing_name { c.desk } else { c.button };
        fb.fill_round_rect(
            lay.name_field.x,
            lay.name_field.y,
            lay.name_field.w,
            lay.name_field.h,
            7.0,
            field_bg,
        );
        if state.editing_name {
            fb.stroke_round_rect(
                lay.name_field.x,
                lay.name_field.y,
                lay.name_field.w,
                lay.name_field.h,
                7.0,
                1.4,
                c.accent,
            );
        } else if hover == Some(ManagerAction::NameField) {
            fb.stroke_round_rect(
                lay.name_field.x,
                lay.name_field.y,
                lay.name_field.w,
                lay.name_field.h,
                7.0,
                1.0,
                c.panel_border,
            );
        }
        let shown_name = gfx::home::truncate_label(fb, &d.name, 12.5, (lay.name_field.w - 28.0).max(40.0));
        fb.draw_text(&shown_name, lay.name_field.x + 10.0, lay.name_field.center_y() + 4.5, 12.5, c.text_primary);
        if state.editing_name {
            let nw = fb.measure_text(&shown_name, 12.5);
            let cx = lay.name_field.x + 12.0 + nw;
            fb.draw_line(cx, lay.name_field.y + 6.0, cx, lay.name_field.y + lay.name_field.h - 6.0, 1.5, c.accent);
        } else {
            let hint = "Click to rename";
            let hw = fb.measure_text(hint, 10.0);
            if hw + fb.measure_text(&shown_name, 12.5) + 32.0 < lay.name_field.w {
                fb.draw_text(
                    hint,
                    lay.name_field.x + lay.name_field.w - hw - 10.0,
                    lay.name_field.center_y() + 3.5,
                    10.0,
                    c.text_secondary,
                );
            }
        }

        // API row (full-width selector, zero overlap!)
        fb.draw_text("API level", lx, lay.api_prev.center_y() + 4.5, 12.0, c.text_secondary);
        mgr_button(fb, lay.api_prev, "<", c.button, c.text_primary, hover == Some(ManagerAction::DefApiPrev));
        mgr_button(fb, lay.api_next, ">", c.button, c.text_primary, hover == Some(ManagerAction::DefApiNext));
        let rel = SDK_PRESETS
            .iter()
            .find(|(a, _)| *a == d.api)
            .map(|(_, r)| *r)
            .unwrap_or("");
        draw_selector_value(
            fb,
            lay.api_prev,
            lay.api_next,
            &format!("API {} ({})", d.api, rel),
            c.text_primary,
            c.desk,
        );

        // Preset row
        fb.draw_text("Preset", lx, lay.preset_prev.center_y() + 4.5, 12.0, c.text_secondary);
        mgr_button(fb, lay.preset_prev, "<", c.button, c.text_primary, hover == Some(ManagerAction::DefPresetPrev));
        mgr_button(fb, lay.preset_next, ">", c.button, c.text_primary, hover == Some(ManagerAction::DefPresetNext));
        draw_selector_value(
            fb,
            lay.preset_prev,
            lay.preset_next,
            device::DEVICE_PRESETS[d.preset_idx].name,
            c.text_primary,
            c.desk,
        );
        fb.draw_text(
            &format!(
                "{}×{} · {} dpi · {} MB · {}",
                d.width,
                d.height,
                d.dpi,
                d.ram_mb,
                d.profile.as_str()
            ),
            lx,
            lay.specs_y,
            11.0,
            c.text_secondary,
        );

        // Divider + Runtime Settings
        fb.fill_rect(lx, lay.specs_y + 9.0, rc.x + rc.w - CARD_PAD, lay.specs_y + 10.0, c.panel_border);
        fb.draw_text("RUNTIME SETTINGS", lx, lay.runtime_header_y, 10.5, c.text_secondary);

        fb.draw_text("Appearance", lx, lay.appearance_btn.center_y() + 4.5, 12.0, c.text_secondary);
        mgr_button(
            fb,
            lay.appearance_btn,
            if d.dark { "Dark" } else { "Light" },
            c.button,
            c.text_primary,
            hover == Some(ManagerAction::ToggleDark),
        );

        fb.draw_text("Wallpaper", lx, lay.wallpaper_prev.center_y() + 4.5, 12.0, c.text_secondary);
        mgr_button(fb, lay.wallpaper_prev, "<", c.button, c.text_primary, hover == Some(ManagerAction::WallpaperPrev));
        mgr_button(fb, lay.wallpaper_next, ">", c.button, c.text_primary, hover == Some(ManagerAction::WallpaperNext));
        let wall_names = ["Aurora", "Ocean", "Sunset", "Slate"];
        draw_selector_value(
            fb,
            lay.wallpaper_prev,
            lay.wallpaper_next,
            &format!(
                "Preset {} ({})",
                d.sensors.wallpaper_id + 1,
                wall_names[(d.sensors.wallpaper_id as usize) % 4]
            ),
            c.text_primary,
            c.desk,
        );

        fb.draw_text("Battery", lx, lay.battery_minus.center_y() + 4.5, 12.0, c.text_secondary);
        mgr_button(fb, lay.battery_minus, "-", c.button, c.text_primary, hover == Some(ManagerAction::BatteryMinus));
        mgr_button(fb, lay.battery_plus, "+", c.button, c.text_primary, hover == Some(ManagerAction::BatteryPlus));
        let bat = format!("{}%", d.sensors.battery_pct);
        let btw = fb.measure_text(&bat, 12.0);
        fb.draw_text(
            &bat,
            (lay.battery_minus.x + lay.battery_minus.w + lay.battery_plus.x - btw) * 0.5,
            lay.battery_minus.center_y() + 4.5,
            12.0,
            c.text_primary,
        );
        mgr_button(
            fb,
            lay.charging_btn,
            if d.sensors.battery_charging {
                "Charging: On"
            } else {
                "Charging: Off"
            },
            c.button,
            c.text_primary,
            hover == Some(ManagerAction::ToggleCharging),
        );

        fb.draw_text("Network", lx, lay.network_btn.center_y() + 4.5, 12.0, c.text_secondary);
        mgr_button(
            fb,
            lay.network_btn,
            d.sensors.network.as_str(),
            c.button,
            c.text_primary,
            hover == Some(ManagerAction::CycleNetwork),
        );

        fb.draw_text("Location", lx, lay.gps_btn.center_y() + 4.5, 12.0, c.text_secondary);
        let gps = format!(
            "{} ({:.3}, {:.3})",
            d.sensors.gps_label, d.sensors.gps_lat, d.sensors.gps_lon
        );
        mgr_button(fb, lay.gps_btn, &gps, c.button, c.text_primary, hover == Some(ManagerAction::CycleGps));

        fb.draw_text("Volume", lx, lay.vol_minus.center_y() + 4.5, 12.0, c.text_secondary);
        mgr_button(fb, lay.vol_minus, "-", c.button, c.text_primary, hover == Some(ManagerAction::VolMinus));
        mgr_button(fb, lay.vol_plus, "+", c.button, c.text_primary, hover == Some(ManagerAction::VolPlus));
        let vol_txt = format!("{}", d.vol);
        let vw = fb.measure_text(&vol_txt, 12.0);
        fb.draw_text(
            &vol_txt,
            (lay.vol_minus.x + lay.vol_minus.w + lay.vol_plus.x - vw) * 0.5,
            lay.vol_minus.center_y() + 4.5,
            12.0,
            c.text_primary,
        );

        // Action row (inside card margins!)
        if selected_running {
            mgr_button(
                fb,
                lay.run_btn,
                "STOP SIMULATOR",
                0xFFB9_1C1C,
                0xFFFF_FFFF,
                hover == Some(ManagerAction::RunSelected),
            );
        } else {
            mgr_button(
                fb,
                lay.run_btn,
                "RUN SIMULATOR",
                c.accent,
                c.accent_text,
                hover == Some(ManagerAction::RunSelected),
            );
        }
        mgr_button(
            fb,
            lay.clone_btn,
            "Clone",
            c.button,
            c.text_primary,
            hover == Some(ManagerAction::CloneDevice),
        );
        let erase_label = if state.confirm == Some(ManagerConfirm::EraseSettings) {
            "Confirm?"
        } else {
            "Erase"
        };
        mgr_button(
            fb,
            lay.erase_btn,
            erase_label,
            0xFFB4_5309,
            0xFFFF_FFFF,
            hover == Some(ManagerAction::EraseSettings),
        );
        let delete_label = if state.confirm == Some(ManagerConfirm::DeleteDevice) {
            "Confirm?"
        } else {
            "Delete"
        };
        mgr_button(
            fb,
            lay.delete_btn,
            delete_label,
            0xFFB9_1C1C,
            0xFFFF_FFFF,
            hover == Some(ManagerAction::DeleteDevice),
        );

        let dir_txt = format!(
            "{} · device.conf + settings.conf",
            entry.inst.dir.display()
        );
        let dir_shown = gfx::home::truncate_label(fb, &dir_txt, 10.0, rc.w - CARD_PAD * 2.0);
        fb.draw_text(&dir_shown, lx, lay.dir_caption_y, 10.0, c.text_secondary);
    }

    // Status line
    let status_y = state.win_h - 16.0;
    let status_text = if !state.status.is_empty() {
        state.status.clone()
    } else if running_keys.is_empty() {
        "No device running — select a device and press RUN".to_string()
    } else {
        format!(
            "● {} device(s) running (buttons toggle STOP)",
            running_keys.len()
        )
    };
    fb.draw_text(&status_text, 20.0, status_y, 11.5, c.accent);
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
                name: "Pixel 7".to_string(),
                slug: device::slugify("Pixel 7"),
                api_level: 33,
                profile: device::DeviceProfile::Phablet,
                width: 412,
                height: 915,
                dpi: 420,
                ram_mb: 8192,
                dir: default_dir.clone(),
            })
        });
    let new_preset = device::DEVICE_PRESETS
        .iter()
        .position(|p| p.name == "Pixel 7")
        .unwrap_or(0);
    let mut state = ManagerApp {
        devices_dir,
        default_dir,
        entries,
        selected: 0,
        list_scroll: 0,
        draft,
        editing_name: false,
        confirm: None,
        new_preset,
        new_api: MANAGER_APIS.iter().position(|&a| a == 33).unwrap_or(3),
        status: String::new(),
        window: None,
        presenter: None,
        composed: None,
        win_w: 860.0,
        win_h: 590.0,
        dpr: 1.0,
        dirty: true,
        cursor_pos: None,
        hover: None,
        running: std::collections::HashMap::new(),
        settings_mtime: None,
        device_mtime: None,
    };

    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    event_loop
        .run(move |event, elwt| match event {
            Event::Resumed => {
                if state.window.is_none() {
                    let attrs = winit::window::WindowBuilder::new()
                        .with_title("NyawitDroid Device Manager")
                        .with_min_inner_size(winit::dpi::LogicalSize::new(720.0, 520.0))
                        .with_inner_size(winit::dpi::LogicalSize::new(state.win_w, state.win_h));
                    if let Ok(window) = attrs.build(elwt) {
                        let window = std::sync::Arc::new(window);
                        state.dpr = window.scale_factor().max(1.0) as f32;
                        let phys = window.inner_size();
                        state.presenter =
                            ActivePresenter::new(window.clone(), phys.width, phys.height, false)
                                .ok();
                        state.window = Some(window);
                    }
                }
            }
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => elwt.exit(),
                WindowEvent::Resized(size) => {
                    if let Some(win) = &state.window {
                        let dpr = win.scale_factor().max(1.0);
                        state.dpr = dpr as f32;
                        state.win_w =
                            (size.width as f64 / dpr).round().max(400.0) as u32 as f32;
                        state.win_h =
                            (size.height as f64 / dpr).round().max(320.0) as u32 as f32;
                    }
                    if let Some(p) = &mut state.presenter {
                        p.resize(size.width, size.height);
                    }
                    state.dirty = true;
                }
                WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                    state.dpr = scale_factor.max(1.0) as f32;
                    state.dirty = true;
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    let dy = match delta {
                        winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                        winit::event::MouseScrollDelta::PixelDelta(pos) => (pos.y / 24.0) as f32,
                    };
                    if dy < 0.0 {
                        state.list_scroll =
                            (state.list_scroll + 1).min(state.entries.len().saturating_sub(1));
                    } else if dy > 0.0 {
                        state.list_scroll = state.list_scroll.saturating_sub(1);
                    }
                    state.dirty = true;
                }
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Left,
                    ..
                } => {
                    if let (Some((cx, cy)), Some(win)) = (state.cursor_pos, state.window.clone()) {
                        let inner = win.inner_size();
                        let lx = cx * state.win_w as f64 / inner.width.max(1) as f64;
                        let ly = cy * state.win_h as f64 / inner.height.max(1) as f64;
                        let lay = manager_layout(
                            state.win_w,
                            state.win_h,
                            state.entries.len(),
                            state.list_scroll,
                        );
                        if let Some(action) = lay.hit(lx as f32, ly as f32) {
                            state.handle(action);
                        }
                    }
                }
                WindowEvent::CursorMoved { position, .. } => {
                    state.cursor_pos = Some((position.x, position.y));
                    if let Some(win) = &state.window {
                        let inner = win.inner_size();
                        let lx = position.x * state.win_w as f64 / inner.width.max(1) as f64;
                        let ly = position.y * state.win_h as f64 / inner.height.max(1) as f64;
                        let lay = manager_layout(
                            state.win_w,
                            state.win_h,
                            state.entries.len(),
                            state.list_scroll,
                        );
                        let new_hover = lay.hit(lx as f32, ly as f32);
                        if new_hover != state.hover {
                            state.hover = new_hover;
                            state.dirty = true;
                        }
                    }
                }
                WindowEvent::KeyboardInput {
                    event: key_event, ..
                } => {
                    if key_event.state != ElementState::Pressed {
                        return;
                    }
                    if state.editing_name {
                        match key_event.physical_key {
                            PhysicalKey::Code(KeyCode::Backspace) => {
                                state.draft.name.pop();
                            }
                            PhysicalKey::Code(KeyCode::Enter) => {
                                state.commit_name_edit();
                                return;
                            }
                            PhysicalKey::Code(KeyCode::Escape) => {
                                state.editing_name = false;
                                if let Some(entry) = state.entries.get(state.selected) {
                                    state.draft.name = entry.inst.name.clone();
                                }
                            }
                            _ => {
                                if let Some(txt) = &key_event.text {
                                    for ch in txt.chars() {
                                        if !ch.is_control()
                                            && state.draft.name.chars().count() < 48
                                        {
                                            state.draft.name.push(ch);
                                        }
                                    }
                                }
                            }
                        }
                        state.dirty = true;
                        return;
                    }
                    match key_event.physical_key {
                        PhysicalKey::Code(KeyCode::Escape) => elwt.exit(),
                        PhysicalKey::Code(KeyCode::KeyS) => {
                            if let Some(fb) = &state.composed {
                                let _ = std::fs::create_dir_all(".nyawit");
                                if fb
                                    .write_png(std::path::Path::new(".nyawit/manager-shot.png"))
                                    .is_ok()
                                {
                                    state.status = "Saved .nyawit/manager-shot.png".to_string();
                                }
                                state.dirty = true;
                            }
                        }
                        _ => {}
                    }
                }
                WindowEvent::RedrawRequested => {
                    draw_manager_frame(&mut state);
                    if let (Some(p), Some(fb)) = (&mut state.presenter, state.composed.as_ref()) {
                        if let Err(e) = p.present(fb) {
                            eprintln!("present failed: {e}");
                        }
                    }
                    state.dirty = false;
                }
                _ => {}
            },
            Event::AboutToWait => {
                let before = state.running.len();
                state
                    .running
                    .retain(|_, child| matches!(child.try_wait(), Ok(None)));
                if state.running.len() != before {
                    state.dirty = true;
                }
                if !state.editing_name {
                    if let Some(entry) = state.entries.get(state.selected) {
                        let dir = entry.inst.dir.clone();
                        let s_m = mtime_of(&engine::sensors::existing_settings_path(&dir));
                        let d_m = mtime_of(&dir.join("device.conf"));
                        if (s_m.is_some() && s_m != state.settings_mtime)
                            || (d_m.is_some() && d_m != state.device_mtime)
                        {
                            if let Ok(inst) = device::DeviceInstance::load_from_dir(&dir) {
                                state.entries[state.selected].inst = inst;
                            }
                            if let Some(e2) = state.entries.get(state.selected) {
                                let inst2 = e2.inst.clone();
                                state.draft = load_draft(&inst2);
                            }
                            state.capture_mtimes();
                            state.status = "Updated from running device".to_string();
                            state.dirty = true;
                        }
                    }
                }
                if state.dirty {
                    if let Some(win) = &state.window {
                        win.request_redraw();
                    }
                }
                let interval = if state.running.is_empty() { 1500 } else { 500 };
                elwt.set_control_flow(ControlFlow::WaitUntil(
                    std::time::Instant::now() + std::time::Duration::from_millis(interval),
                ));
            }
            _ => {}
        })
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod manager_tests {
    use super::*;

    #[test]
    fn entries_separate_default_and_named_devices() {
        let root = std::env::temp_dir().join(format!("nyawit-mgr-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let devices = root.join("devices");
        let default_dir = root.join("instances").join("default");
        let mgr = device::DeviceManager::new(&devices);
        mgr.create_with_specs(
            "Pixel 9",
            34,
            device::DeviceProfile::Phablet,
            411,
            892,
            460,
            12288,
        )
        .unwrap();
        let record = device::DeviceInstance {
            name: "Pixel 7".to_string(),
            slug: "pixel-7".to_string(),
            api_level: 33,
            profile: device::DeviceProfile::Phablet,
            width: 412,
            height: 915,
            dpi: 420,
            ram_mb: 8192,
            dir: default_dir.clone(),
        };
        record.save().unwrap();

        let entries = manager_entries(&devices, &default_dir);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_default);
        assert_eq!(entries[1].inst.name, "Pixel 9");

        let mut d_named = load_draft(&entries[1].inst);
        d_named.sensors.battery_pct = 42;
        save_draft_settings(&entries[1].inst, &d_named);
        let reloaded = load_draft(&entries[1].inst);
        assert_eq!(reloaded.sensors.battery_pct, 42);
        let other = load_draft(&entries[0].inst);
        assert_ne!(other.sensors.battery_pct, 42);
        assert!(entries[1].inst.dir.join("settings.conf").is_file());
        assert!(!default_dir.join("settings.conf").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn manager_layout_has_no_overlaps_or_overflows() {
        for (w, h) in [(720.0, 520.0), (820.0, 560.0), (860.0, 590.0), (1080.0, 720.0)] {
            let lay = manager_layout(w, h, 4, 0);
            let rc = lay.right_card;
            // All selector rows have generous room for labels ("API 33 (Android 13)").
            for (name, prev, next) in [
                ("api", lay.api_prev, lay.api_next),
                ("preset", lay.preset_prev, lay.preset_next),
                ("wallpaper", lay.wallpaper_prev, lay.wallpaper_next),
            ] {
                let gap = next.x - (prev.x + prev.w);
                assert!(gap >= 140.0, "{w}x{h} {name} gap too narrow: {gap}");
                assert!(
                    next.x + next.w <= rc.x + rc.w - CARD_PAD + 0.5,
                    "{w}x{h} {name}_next overflows right card"
                );
            }
            // Action buttons sit strictly inside the right card with padding.
            let btns = [lay.run_btn, lay.clone_btn, lay.erase_btn, lay.delete_btn];
            assert!(btns[0].x >= rc.x + CARD_PAD - 0.5, "{w}x{h} run_btn left edge");
            assert!(
                btns[3].x + btns[3].w <= rc.x + rc.w - CARD_PAD + 0.5,
                "{w}x{h} delete_btn overflows right card"
            );
            for pair in btns.windows(2) {
                assert!(
                    pair[0].x + pair[0].w < pair[1].x,
                    "{w}x{h} action buttons overlap"
                );
            }
            assert!(
                btns[0].y + btns[0].h <= lay.dir_caption_y - 10.0,
                "{w}x{h} action buttons collide with dir caption"
            );
        }
    }

    #[test]
    fn render_manager_screenshot_smoke() {
        let mut fb = gfx::Framebuffer::new(860, 590, 0xFF15_1820);
        let dir = std::env::temp_dir().join(format!("nyawit-mgr-shot-{}", std::process::id()));
        let inst = device::DeviceInstance {
            name: "Pixel 7".to_string(),
            slug: "pixel-7".to_string(),
            api_level: 33,
            profile: device::DeviceProfile::Phablet,
            width: 412,
            height: 915,
            dpi: 420,
            ram_mb: 8192,
            dir: dir.clone(),
        };
        let mut app = ManagerApp {
            devices_dir: dir.clone(),
            default_dir: dir.clone(),
            entries: vec![ManagerEntry {
                inst: inst.clone(),
                is_default: true,
            }],
            selected: 0,
            list_scroll: 0,
            draft: load_draft(&inst),
            editing_name: false,
            confirm: None,
            new_preset: 1,
            new_api: 3,
            status: String::new(),
            window: None,
            presenter: None,
            composed: Some(fb),
            win_w: 860.0,
            win_h: 590.0,
            dpr: 1.0,
            dirty: true,
            cursor_pos: None,
            hover: None,
            running: std::collections::HashMap::new(),
            settings_mtime: None,
            device_mtime: None,
        };
        draw_manager_frame(&mut app);
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("fase-a-manager.png");
        if let Some(rendered) = app.composed.as_ref() {
            let _ = rendered.write_png(&out);
            fb = rendered.clone();
            assert_eq!(fb.width, 860);
        }
    }
}
