//! Render a preview of the new chrome + home screen to a PNG.
//!
//! Usage: `cargo run -p gfx --example chrome_preview -- <out.png> [light|dark]`
//! The guest screen is a mock home screen (wallpaper, status bar, dense
//! grid with built-in + installed apps, search pill, dock) inside the
//! single-layer chrome, so the whole composition can be eyeballed.

use gfx::chrome::{
    draw_bezel, draw_desk, draw_menu_panel, draw_menu_row, draw_punch_hole, draw_status_bar,
    draw_toolbar, ChromeLayout, ChromeRect, ChromeTheme, StatusBarState, ToolbarAction,
};
use gfx::home::{draw_home_grid, draw_search_and_dock, merge_home_items, HomeLayout};
use gfx::skin::{draw_icon_shape, AndroidSkin};
use gfx::Framebuffer;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out_path = args
        .get(1)
        .map(String::as_str)
        .unwrap_or("chrome_preview.png");
    let light = args.get(2).map(String::as_str) != Some("dark");
    let theme = if light {
        ChromeTheme::Light
    } else {
        ChromeTheme::Dark
    };
    let guest_dark = !light;

    let (dev_w, dev_h) = (412.0f32, 915.0f32);
    let (win_w, win_h) = ChromeLayout::window_size_for(dev_w, dev_h, 0.78, true);
    let layout = ChromeLayout::compute(win_w, win_h, dev_w, dev_h, true);

    // Guest home screen at native size, in the Android 13 era skin.
    let skin = AndroidSkin::for_api(33);
    let mut guest = Framebuffer::new(dev_w as u32, dev_h as u32, 0xFF10_1826);
    guest.fill_skin_wallpaper(guest_dark, &skin, 0);
    draw_status_bar(
        &mut guest,
        dev_w,
        &StatusBarState {
            api_level: skin.api,
            time: "09:41",
            network_label: None,
            battery_pct: 82,
            charging: false,
            dark_backdrop: guest_dark,
            // Host chrome draws the one punch-hole; guest must not.
            draw_cutout: false,
        },
    );
    let fg = if guest_dark { 0xFFFF_FFFF } else { 0xFF0F_172A };
    guest.draw_text("Thu, Dec 31", 20.0, 62.0, 20.0, fg);
    guest.draw_text("24°C · Jakarta", 20.0, 84.0, 13.0, fg);

    let builtin = [
        "Clock", "Calc", "Notes", "Gallery", "Phone", "Messages", "Browser", "Camera", "Files",
        "Settings", "About", "Weather",
    ];
    let installed = ["Nyawit Music", "Game", "Bank", "Chat"];
    let items = merge_home_items(&builtin, &installed);
    let home = HomeLayout::compute(dev_w, dev_h);
    let palette = [
        0xFF0EA5E9, 0xFF14B8A6, 0xFFEAB308, 0xFF0284C7, 0xFF22C55E, 0xFF3B82F6, 0xFF10B981,
        0xFF1E293B, 0xFFF59E0B, 0xFF475569, 0xFF0D9488, 0xFF38BDF8, 0xFFA855F7, 0xFFEF4444,
        0xFF6366F1, 0xFFEC4899,
    ];
    draw_home_grid(
        &mut guest,
        &home,
        &items,
        guest_dark,
        |fb, item, cx, cy, r| {
            let color = palette[(item.source_index
                + if item.kind == gfx::home::HomeItemKind::Installed {
                    12
                } else {
                    0
                })
                % palette.len()];
            draw_icon_shape(fb, cx, cy, r, color, &skin);
            let initial: String = item.label.chars().take(1).collect();
            let tw = fb.measure_text(&initial, 20.0);
            fb.draw_text(&initial, cx - tw * 0.5, cy + 7.0, 20.0, 0xFFFF_FFFF);
        },
    );
    draw_search_and_dock(&mut guest, &home, guest_dark, "", &skin);
    for (slot, label) in ["Camera", "Files", "Settings", "About"].iter().enumerate() {
        let (cx, cy) = home.dock_slot_center(slot as u32).unwrap();
        draw_icon_shape(&mut guest, cx, cy, 20.0, palette[7 + slot], &skin);
        let initial: String = label.chars().take(1).collect();
        let tw = guest.measure_text(&initial, 15.0);
        guest.draw_text(&initial, cx - tw * 0.5, cy + 5.5, 15.0, 0xFFFF_FFFF);
        let lw = guest.measure_text(label, 9.5);
        guest.draw_text(label, cx - lw * 0.5, home.dock.y + 58.0, 9.5, fg);
    }

    // Host window: desk, one toolbar, one bezel ring, guest, one camera.
    let mut out = Framebuffer::new(win_w as u32, win_h as u32, 0xFF00_0000);
    draw_desk(&mut out, theme);
    draw_toolbar(
        &mut out,
        &layout,
        theme,
        "Pixel 7 · API 33",
        &[ToolbarAction::Bezel],
        None,
    );
    draw_bezel(&mut out, &layout, theme);
    out.blit_rounded_scaled(
        &guest,
        layout.screen.x,
        layout.screen.y,
        layout.screen.w,
        layout.screen.h,
        layout.screen_radius,
    );
    draw_punch_hole(&mut out, &layout);

    // Open device menu, to prove light-theme readability.
    let menu = ChromeRect {
        x: 10.0,
        y: 42.0,
        w: 224.0,
        h: 118.0,
    };
    draw_menu_panel(&mut out, theme, menu);
    out.draw_text(
        "DEVICE",
        menu.x + 14.0,
        menu.y + 20.0,
        9.5,
        theme.palette().text_secondary,
    );
    for (i, (name, dim, selected)) in [
        ("Pixel 7", "412×915", true),
        ("Pixel 9 Pro", "428×952", false),
        ("Pixel Tablet", "800×1280", false),
    ]
    .iter()
    .enumerate()
    {
        draw_menu_row(
            &mut out,
            theme,
            ChromeRect {
                x: menu.x,
                y: menu.y + 28.0 + i as f32 * 28.0,
                w: menu.w,
                h: 28.0,
            },
            name,
            dim,
            *selected,
        );
    }

    out.write_png(std::path::Path::new(out_path))
        .expect("write preview png");
    println!("wrote {out_path} ({win_w:.0}x{win_h:.0})");
}
