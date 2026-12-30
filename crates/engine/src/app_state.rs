//! State models for built-in system apps (Settings hierarchy, Clock tabs,
//! Notes, Phone, Messages, Browser, Gallery, Calculator history, Search,
//! and long-press context menu).

use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    Root,
    Network,
    Display,
    Sound,
    Battery,
    Developer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockTab {
    Alarm,
    Clock,
    Timer,
    Stopwatch,
}

#[derive(Debug, Clone)]
pub struct AlarmItem {
    pub hour: u8,
    pub minute: u8,
    pub label: String,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct NoteItem {
    pub id: u32,
    pub title: String,
    pub body: String,
    pub pinned: bool,
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub from_me: bool,
    pub text: String,
    pub time: String,
}

#[derive(Debug, Clone)]
pub struct ContextMenu {
    pub app_label: String,
    pub target_id: String,
    pub x: f32,
    pub y: f32,
    pub is_apk: bool,
}

#[derive(Debug, Clone)]
pub struct RecentCard {
    pub id: String,
    pub title: String,
    pub thumb: Option<(u32, u32, Vec<u32>)>,
}

#[derive(Debug, Clone)]
pub struct GalleryEntry {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug)]
pub struct SystemAppsState {
    // Launcher & navigation helpers
    pub home_page: usize,
    pub drawer_open: bool,
    pub drawer_scroll: f32,
    pub search_active: bool,
    pub search_query: String,
    pub context_menu: Option<ContextMenu>,

    // Settings
    pub settings_page: SettingsPage,
    pub settings_scroll: f32,

    // Clock
    pub clock_tab: ClockTab,
    pub alarms: Vec<AlarmItem>,
    pub timer_secs_total: u32,
    pub timer_running: bool,
    pub timer_started_at: Option<Instant>,
    pub timer_elapsed_before: f32,
    pub sw_running: bool,
    pub sw_started_at: Option<Instant>,
    pub sw_elapsed_before: f32,
    pub sw_laps: Vec<String>,

    // Calculator
    pub calc_history: Vec<String>,

    // Camera extra options
    pub cam_grid: bool,
    pub cam_timer_s: u8,
    pub cam_recording: bool,

    // Gallery & Files
    pub files_scroll: f32,
    pub files_preview: Option<(String, String)>,
    pub gallery_entries: Vec<GalleryEntry>,
    pub gallery_selected: Option<usize>,
    pub gallery_preview: Option<(u32, u32, Vec<u32>)>,
    pub gallery_zoom: f32,

    // Notes
    pub notes: Vec<NoteItem>,
    pub notes_next_id: u32,
    pub note_editing: Option<usize>,
    pub note_draft: String,

    // Phone
    pub dial_number: String,
    pub in_call: bool,
    pub call_log: Vec<String>,

    // Messages
    pub messages: Vec<ChatMessage>,
    pub msg_draft: String,

    // Browser
    pub browser_url: String,
    pub browser_history: Vec<String>,
    pub browser_editing: bool,

    // Clipboard (mirrored with host OS)
    pub clipboard: String,

    // Recents thumbnails
    pub recent_cards: Vec<RecentCard>,
}

impl Default for SystemAppsState {
    fn default() -> Self {
        Self {
            home_page: 0,
            drawer_open: false,
            drawer_scroll: 0.0,
            search_active: false,
            search_query: String::new(),
            context_menu: None,

            settings_page: SettingsPage::Root,
            settings_scroll: 0.0,

            clock_tab: ClockTab::Clock,
            alarms: vec![
                AlarmItem {
                    hour: 7,
                    minute: 0,
                    label: "Wake up".to_owned(),
                    enabled: true,
                },
                AlarmItem {
                    hour: 9,
                    minute: 30,
                    label: "Standup".to_owned(),
                    enabled: false,
                },
            ],
            timer_secs_total: 60,
            timer_running: false,
            timer_started_at: None,
            timer_elapsed_before: 0.0,
            sw_running: false,
            sw_started_at: None,
            sw_elapsed_before: 0.0,
            sw_laps: Vec::new(),

            calc_history: Vec::new(),

            cam_grid: true,
            cam_timer_s: 0,
            cam_recording: false,

            files_scroll: 0.0,
            files_preview: None,
            gallery_entries: Vec::new(),
            gallery_selected: None,
            gallery_preview: None,
            gallery_zoom: 1.0,

            notes: vec![NoteItem {
                id: 1,
                title: "Welcome to NyawitDroid".to_owned(),
                body: "Type directly from keyboard. Press Ctrl+V to paste!".to_owned(),
                pinned: true,
            }],
            notes_next_id: 2,
            note_editing: None,
            note_draft: String::new(),

            dial_number: String::new(),
            in_call: false,
            call_log: vec!["+62 812-3456-7890 · Outgoing".to_owned()],

            messages: vec![
                ChatMessage {
                    from_me: false,
                    text: "Hey! Try typing a reply below.".to_owned(),
                    time: "09:41".to_owned(),
                },
                ChatMessage {
                    from_me: true,
                    text: "Keyboard input works smoothly!".to_owned(),
                    time: "09:42".to_owned(),
                },
            ],
            msg_draft: String::new(),

            browser_url: "nyawit://home".to_owned(),
            browser_history: vec!["nyawit://home".to_owned()],
            browser_editing: false,

            clipboard: String::new(),
            recent_cards: Vec::new(),
        }
    }
}

impl SystemAppsState {
    pub fn timer_remaining(&self) -> f32 {
        let live = self
            .timer_started_at
            .map_or(0.0, |t| t.elapsed().as_secs_f32());
        (self.timer_secs_total as f32 - (self.timer_elapsed_before + live)).max(0.0)
    }

    pub fn stopwatch_secs(&self) -> f32 {
        let live = self
            .sw_started_at
            .map_or(0.0, |t| t.elapsed().as_secs_f32());
        self.sw_elapsed_before + live
    }

    pub fn has_live_tick(&self) -> bool {
        self.timer_running || self.sw_running || self.cam_recording
    }

    pub fn save_notes(&self, instance_dir: &Path) {
        let dir = instance_dir.join("data");
        let _ = std::fs::create_dir_all(&dir);
        let mut out = String::new();
        for n in &self.notes {
            let safe_title = n.title.replace('\n', " ");
            let safe_body = n.body.replace('\n', "\\n");
            out.push_str(&format!(
                "{}|{}|{}|{}\n",
                n.id,
                if n.pinned { 1 } else { 0 },
                safe_title,
                safe_body
            ));
        }
        let _ = std::fs::write(dir.join("notes.txt"), out);
    }

    pub fn load_notes(&mut self, instance_dir: &Path) {
        let path = instance_dir.join("data").join("notes.txt");
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let mut loaded = Vec::new();
        let mut max_id = 0u32;
        for line in text.lines() {
            let parts: Vec<&str> = line.splitn(4, '|').collect();
            if parts.len() == 4 {
                if let Ok(id) = parts[0].parse::<u32>() {
                    max_id = max_id.max(id);
                    loaded.push(NoteItem {
                        id,
                        pinned: parts[1] == "1",
                        title: parts[2].to_owned(),
                        body: parts[3].replace("\\n", "\n"),
                    });
                }
            }
        }
        if !loaded.is_empty() {
            self.notes = loaded;
            self.notes_next_id = max_id + 1;
        }
    }

    pub fn refresh_gallery(&mut self, instance_dir: &Path) {
        let dir = instance_dir.join("screenshots");
        let mut list = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for entry in rd.flatten() {
                let path = entry.path();
                let is_img = path.extension().is_some_and(|e| {
                    ["png", "jpg", "jpeg", "webp", "gif"]
                        .iter()
                        .any(|x| e.eq_ignore_ascii_case(x))
                });
                if is_img {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    list.push(GalleryEntry {
                        name,
                        path: path.to_string_lossy().into_owned(),
                        size_bytes,
                    });
                }
            }
        }
        list.sort_by(|a, b| b.name.cmp(&a.name));
        self.gallery_entries = list;
    }

    pub fn open_gallery_image(&mut self, idx: usize) {
        let Some(entry) = self.gallery_entries.get(idx) else {
            return;
        };
        if let Ok(bytes) = std::fs::read(&entry.path) {
            if let Some(decoded) = gfx::decode_png(&bytes) {
                self.gallery_preview = Some(decoded);
                self.gallery_selected = Some(idx);
                self.gallery_zoom = 1.0;
            }
        }
    }

    pub fn upsert_recent(&mut self, id: &str, title: &str, thumb: Option<(u32, u32, Vec<u32>)>) {
        self.recent_cards.retain(|c| c.id != id);
        self.recent_cards.insert(
            0,
            RecentCard {
                id: id.to_owned(),
                title: title.to_owned(),
                thumb,
            },
        );
        if self.recent_cards.len() > 8 {
            self.recent_cards.truncate(8);
        }
    }
}

pub fn eval_math_expr(expr: &str) -> String {
    let cleaned = expr.trim().replace('×', "*").replace('÷', "/");
    if let Some(pct) = cleaned.strip_suffix('%') {
        if let Ok(v) = pct.trim().parse::<f64>() {
            return format_num(v / 100.0);
        }
    }
    for op in ['+', '-', '*', '/'] {
        if let Some((a, b)) = cleaned.rsplit_once(op) {
            // Avoid splitting leading negative sign
            if op == '-' && a.trim().is_empty() {
                continue;
            }
            if let (Ok(lhs), Ok(rhs)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
                let res = match op {
                    '+' => lhs + rhs,
                    '-' => lhs - rhs,
                    '*' => lhs * rhs,
                    '/' if rhs != 0.0 => lhs / rhs,
                    _ => return "Err".to_owned(),
                };
                return format_num(res);
            }
        }
    }
    cleaned
}

fn format_num(v: f64) -> String {
    if !v.is_finite() {
        return "Err".to_owned();
    }
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e14 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}
