//! Two-stage Android Notification Shade & Quick Settings + heads-up banner.

use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShadeStage {
    Closed,
    Notifications,
    QuickSettings,
}

#[derive(Debug, Clone)]
pub struct Notification {
    pub id: u32,
    pub app: String,
    pub title: String,
    pub body: String,
    pub time_label: String,
    pub accent: u32,
}

#[derive(Debug)]
pub struct ShadeState {
    pub stage: ShadeStage,
    pub items: Vec<Notification>,
    pub next_id: u32,
    pub heads_up: Option<(Notification, Instant)>,
    pub scroll_y: f32,
}

impl Default for ShadeState {
    fn default() -> Self {
        Self {
            stage: ShadeStage::Closed,
            items: vec![
                Notification {
                    id: 1,
                    app: "System".to_owned(),
                    title: "NyawitDroid Ready".to_owned(),
                    body: "Swipe down twice for full Quick Settings".to_owned(),
                    time_label: "now".to_owned(),
                    accent: 0xFF6366F1,
                },
                Notification {
                    id: 2,
                    app: "Messages".to_owned(),
                    title: "Alex".to_owned(),
                    body: "Welcome to your standalone Android simulator!".to_owned(),
                    time_label: "2m".to_owned(),
                    accent: 0xFF0EA5E9,
                },
            ],
            next_id: 3,
            heads_up: None,
            scroll_y: 0.0,
        }
    }
}

impl ShadeState {
    pub fn push(&mut self, app: &str, title: &str, body: &str, time_label: &str, accent: u32) {
        let notif = Notification {
            id: self.next_id,
            app: app.to_owned(),
            title: title.to_owned(),
            body: body.to_owned(),
            time_label: time_label.to_owned(),
            accent,
        };
        self.next_id += 1;
        self.heads_up = Some((notif.clone(), Instant::now()));
        self.items.insert(0, notif);
        if self.items.len() > 24 {
            self.items.truncate(24);
        }
    }

    pub fn dismiss(&mut self, idx: usize) {
        if idx < self.items.len() {
            self.items.remove(idx);
        }
    }

    pub fn clear_all(&mut self) {
        self.items.clear();
        self.scroll_y = 0.0;
    }

    pub fn has_active_heads_up(&self) -> bool {
        matches!(&self.heads_up, Some((_, at)) if at.elapsed().as_secs_f32() < 3.5)
    }
}
