//! `Galeri Frame Perangkat Android` — exact UI matching the user's reference
//! gallery showing all 11 hardware frames across Mobile, Tablet, Foldable,
//! Android TV, and Car / Auto.

use gfx::chrome::{draw_floating_capsule, draw_form_icon, draw_macos_dots, draw_mini_search, ChromeRect};
use gfx::frames::{
    count_category, draw_hardware_frame, layout_frame, FrameCategory, FrameSpec, HARDWARE_FRAMES,
};
use gfx::Framebuffer;

const BG_WHITE: u32 = 0xFFFF_FFFF;
const BG_SIDEBAR: u32 = 0xFFEE_F5F0;
const BG_SAGE_SOFT: u32 = 0xFFE8_F1EB;
const SEL_BG: u32 = 0xFFDC_E8DF;
const BORDER_SB: u32 = 0xFFD5_E2DA;
const BORDER_CARD: u32 = 0xFFC5_D7CB;
const INK: u32 = 0xFF14_231B;
const MUTED: u32 = 0xFF5A_6E61;
const FOREST: u32 = 0xFF0B_5D38;

pub const GALLERY_SIDEBAR_W: f32 = 210.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GalleryFilter {
    All,
    Category(FrameCategory),
}

impl GalleryFilter {
    pub const ALL_TABS: [GalleryFilter; 6] = [
        GalleryFilter::All,
        GalleryFilter::Category(FrameCategory::Mobile),
        GalleryFilter::Category(FrameCategory::Tablet),
        GalleryFilter::Category(FrameCategory::Foldable),
        GalleryFilter::Category(FrameCategory::Tv),
        GalleryFilter::Category(FrameCategory::Car),
    ];

    pub fn label(self) -> String {
        match self {
            GalleryFilter::All => format!("Semua ({})", HARDWARE_FRAMES.len()),
            GalleryFilter::Category(c) => format!("{} ({})", c.label(), count_category(c)),
        }
    }
}

pub fn filtered_frames(filter: GalleryFilter) -> Vec<&'static FrameSpec> {
    HARDWARE_FRAMES
        .iter()
        .filter(|f| match filter {
            GalleryFilter::All => true,
            GalleryFilter::Category(c) => f.category == c,
        })
        .collect()
}

#[allow(dead_code)]
pub struct GalleryHits {
    pub close_or_back: ChromeRect,
    pub tabs: Vec<(GalleryFilter, ChromeRect)>,
    pub sidebar_cats: Vec<(FrameCategory, ChromeRect)>,
    pub cards: Vec<(&'static FrameSpec, ChromeRect)>,
}

/// Render the complete `Galeri Frame Perangkat Android` matching the reference image.
#[allow(dead_code)]
pub fn draw_frame_gallery(
    fb: &mut Framebuffer,
    win_w: f32,
    win_h: f32,
    filter: GalleryFilter,
) -> GalleryHits {
    fb.clear(BG_WHITE);

    // 1. Left `#EEF5F0` sage sidebar: `Kategori Frame (11)`
    fb.fill_rect(0.0, 0.0, GALLERY_SIDEBAR_W, win_h, BG_SIDEBAR);
    fb.fill_rect(GALLERY_SIDEBAR_W - 1.0, 0.0, GALLERY_SIDEBAR_W, win_h, BORDER_SB);
    draw_macos_dots(fb, 20.0, 26.0);
    let add_group = ChromeRect { x: GALLERY_SIDEBAR_W - 104.0, y: 11.0, w: 58.0, h: 30.0 };
    draw_floating_capsule(fb, add_group);
    let (px, py) = (add_group.x + 17.0, add_group.center_y());
    fb.draw_line(px - 4.5, py, px + 4.5, py, 1.4, INK);
    fb.draw_line(px, py - 4.5, px, py + 4.5, 1.4, INK);
    let (fx, fy) = (add_group.x + 42.0, add_group.center_y());
    fb.draw_line(fx - 5.0, fy - 3.0, fx + 5.0, fy - 3.0, 1.3, INK);
    fb.draw_line(fx - 3.2, fy, fx + 3.2, fy, 1.3, INK);
    fb.draw_line(fx - 1.6, fy + 3.0, fx + 1.6, fy + 3.0, 1.3, INK);
    let back_btn = ChromeRect { x: GALLERY_SIDEBAR_W - 40.0, y: 11.0, w: 30.0, h: 30.0 };
    draw_floating_capsule(fb, back_btn);
    fb.stroke_round_rect(back_btn.x + 8.5, back_btn.y + 9.0, 13.0, 12.0, 2.5, 1.3, INK);
    fb.draw_line(back_btn.x + 13.0, back_btn.y + 9.0, back_btn.x + 13.0, back_btn.y + 21.0, 1.1, INK);

    let sr = ChromeRect { x: 12.0, y: 54.0, w: GALLERY_SIDEBAR_W - 24.0, h: 28.0 };
    fb.fill_round_rect(sr.x, sr.y, sr.w, sr.h, 14.0, BG_WHITE);
    fb.stroke_round_rect(sr.x, sr.y, sr.w, sr.h, 14.0, 1.0, BORDER_CARD);
    draw_mini_search(fb, sr.x + 14.0, sr.center_y(), MUTED);
    fb.draw_text("Cari frame...", sr.x + 26.0, sr.center_y() + 3.8, 11.0, MUTED);

    fb.draw_text("Kategori Frame (11)", 16.0, 106.0, 11.0, MUTED);
    let mut sidebar_cats = Vec::new();
    for (i, cat) in FrameCategory::ALL.iter().enumerate() {
        let ry = 118.0 + i as f32 * 36.0;
        let row = ChromeRect { x: 8.0, y: ry, w: GALLERY_SIDEBAR_W - 16.0, h: 32.0 };
        let selected = matches!(filter, GalleryFilter::Category(c) if c == *cat)
            || (matches!(filter, GalleryFilter::All) && i == 0);
        if selected {
            fb.fill_round_rect(row.x, row.y, row.w, row.h, 8.0, SEL_BG);
        }
        let kind = match cat {
            FrameCategory::Mobile => 0,
            FrameCategory::Tablet => 1,
            FrameCategory::Foldable => 2,
            FrameCategory::Tv => 1,
            FrameCategory::Car => 1,
        };
        draw_form_icon(fb, row.x + 16.0, row.center_y(), kind, if selected { FOREST } else { INK });
        fb.draw_text(cat.sidebar_label(), row.x + 32.0, row.center_y() + 3.8, 11.5, INK);
        let cnt = format!("{}", count_category(*cat));
        let cw = fb.measure_text(&cnt, 10.5);
        fb.draw_text(&cnt, row.x + row.w - 10.0 - cw, row.center_y() + 3.5, 10.5, MUTED);
        sidebar_cats.push((*cat, row));
    }

    // 2. Main header + view toggle capsule
    let pad = 26.0;
    let mx = GALLERY_SIDEBAR_W + pad;
    let mw = (win_w - GALLERY_SIDEBAR_W - pad * 2.0).max(600.0);
    fb.draw_text("Galeri Frame Perangkat Android", mx, 38.0, 21.0, INK);
    fb.draw_text(
        "11 frame perangkat keras siap pakai untuk simulasi Mobile, Tablet, Fold, Android TV, dan Android Automotive.",
        mx,
        58.0,
        11.2,
        MUTED,
    );
    let view_pill = ChromeRect { x: mx + mw - 66.0, y: 20.0, w: 66.0, h: 32.0 };
    draw_floating_capsule(fb, view_pill);
    fb.fill_circle(view_pill.x + 19.0, view_pill.center_y(), 12.0, BG_SAGE_SOFT);
    for dx in [-3.0f32, 3.0] {
        for dy in [-3.0f32, 3.0] {
            fb.fill_round_rect(view_pill.x + 19.0 + dx - 1.8, view_pill.center_y() + dy - 1.8, 3.6, 3.6, 0.8, FOREST);
        }
    }
    fb.draw_line(view_pill.x + 44.0, view_pill.center_y() + 3.0, view_pill.x + 52.0, view_pill.center_y() - 3.0, 1.3, INK);

    // 3. Segmented filter bar: `Semua (11) | Mobile (3) | Tablet (2) | Fold (2) | TV (2) | Car (2)`
    let bar_y = 76.0;
    let bar_h = 34.0;
    let tab_ws = [86.0f32, 74.0, 74.0, 66.0, 58.0, 62.0];
    let bar_w: f32 = tab_ws.iter().sum::<f32>() + 8.0;
    fb.fill_round_rect(mx, bar_y, bar_w, bar_h, 17.0, BG_SAGE_SOFT);
    let mut tabs = Vec::new();
    let mut tx = mx + 4.0;
    for (tab, &tw) in GalleryFilter::ALL_TABS.iter().zip(&tab_ws) {
        let tr = ChromeRect { x: tx, y: bar_y + 3.0, w: tw, h: bar_h - 6.0 };
        let active = filter == *tab;
        if active {
            fb.fill_round_rect(tr.x, tr.y, tr.w, tr.h, tr.h * 0.5, BG_WHITE);
            fb.stroke_round_rect(tr.x, tr.y, tr.w, tr.h, tr.h * 0.5, 0.8, BORDER_SB);
        }
        let lbl = tab.label();
        let lw = fb.measure_text(&lbl, 10.8);
        fb.draw_text(&lbl, tr.center_x() - lw * 0.5, tr.center_y() + 3.8, 10.8, if active { INK } else { MUTED });
        tabs.push((*tab, tr));
        tx += tw;
    }

    // 4. 3-column hardware frame preview card grid
    let list = filtered_frames(filter);
    let cols = 3usize;
    let gap = 16.0;
    let card_w = (mw - gap * (cols as f32 - 1.0)) / cols as f32;
    let card_h = 228.0;
    let grid_y = 128.0;
    let mut cards = Vec::new();
    for (idx, spec) in list.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let cx = mx + col as f32 * (card_w + gap);
        let cy = grid_y + row as f32 * (card_h + gap);
        if cy + card_h > win_h + 4.0 {
            continue;
        }
        fb.fill_round_rect(cx, cy, card_w, card_h, 14.0, BG_WHITE);
        fb.stroke_round_rect(cx, cy, card_w, card_h, 14.0, 1.0, BORDER_CARD);

        // Card header: number + name + subtitle + category badge
        fb.draw_text(&format!("{}. {}", spec.num, spec.name), cx + 14.0, cy + 23.0, 12.2, INK);
        fb.draw_text(
            &format!("{} · {} · API {}", spec.category.label(), spec.res_label, spec.api),
            cx + 14.0,
            cy + 37.0,
            9.5,
            MUTED,
        );
        let (bbg, bfg, bbd) = spec.category.badge_colors();
        let blbl = spec.category.label();
        let btw = fb.measure_text(blbl, 9.5) + 16.0;
        let bx = cx + card_w - 12.0 - btw;
        fb.fill_round_rect(bx, cy + 12.0, btw, 19.0, 9.5, bbg);
        if bbd != 0 {
            fb.stroke_round_rect(bx, cy + 12.0, btw, 19.0, 9.5, 0.9, bbd);
        }
        fb.draw_text(blbl, bx + 8.0, cy + 24.5, 9.5, bfg);

        // Live hardware frame preview centered inside card middle!
        let cf = layout_frame(spec, cx + 16.0, cy + 44.0, card_w - 32.0, card_h - 88.0);
        draw_hardware_frame(fb, spec, &cf, None);

        // Card footer: spec text + forest `Pilih Frame` pill
        fb.draw_text(spec.spec_footer, cx + 14.0, cy + card_h - 16.0, 9.6, MUTED);
        let pick = ChromeRect {
            x: cx + card_w - 94.0,
            y: cy + card_h - 33.0,
            w: 82.0,
            h: 24.0,
        };
        fb.fill_round_rect(pick.x, pick.y, pick.w, pick.h, 12.0, FOREST);
        let ptw = fb.measure_text("Pilih Frame", 10.0);
        fb.draw_text("Pilih Frame", pick.center_x() - ptw * 0.5, pick.center_y() + 3.4, 10.0, BG_WHITE);
        cards.push((*spec, pick));
    }

    GalleryHits {
        close_or_back: back_btn,
        tabs,
        sidebar_cats,
        cards,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_exact_frame_gallery_screenshot() {
        let mut fb = Framebuffer::new(1080, 1140, BG_WHITE);
        let hits = draw_frame_gallery(&mut fb, 1080.0, 1140.0, GalleryFilter::All);
        assert_eq!(hits.cards.len(), 11);
        let target = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/exact-frame-gallery.png");
        std::fs::write(&target, fb.encode_png().expect("png")).expect("write");
    }
}
