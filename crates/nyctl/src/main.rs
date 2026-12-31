//! `nyctl` â€” NyawitDroid CLI.
//!
//! Fase 0 surface: `run` a DEX file's `main` in our own interpreter and
//! `dump` a DEX file's structure. Later phases add `inspect` (APK),
//! `image`/`device`/`boot` (plan sections 2.3, 5).

use std::io::Write;
use std::process::ExitCode;

mod avd_backend;
mod clipboard;
mod desktop;
mod gallery;
mod manager;
mod drop_import;
mod snapshot;

const USAGE: &str = "\
nyctl - NyawitDroid Simulator CLI

Usage:
  nyctl                              open Device Manager (create/configure devices, then run)
  nyctl sim [options]                alias for opening Device Manager when no device is given
  nyctl boot [file.apk]              boot a simulator directly (named --device, --instance-dir, or an APK); plain boot with no flags opens Device Manager
      --device <name>                boot a named device profile from --devices-dir
      --devices-dir <dir>            devices root dir (default: .nyawit/devices)
      --headless                     render without a window (CI; --screenshot/--frames/--tap/--script)
      --script <file.txt>            run headless CI script (boot/install/launch/tap/screenshot/shutdown)
      --framework <framework.dex>    framework DEX (default: framework/framework.dex if present)
      --instance-dir <dir>           installed-apps dir (default: .nyawit/instances/default)
      --gpu                          use wgpu GPU presenter instead of lightweight GDI (Windows)
  nyctl run <file.dex> [ClassName]   run <class>.main(String[]) in the NyawitDroid VM
                                     --framework <framework.dex> load framework DEX first
  nyctl dump <file.dex>              print DEX structure (strings/types/methods/code)
  nyctl inspect <file.apk>           print APK manifest/resource summary
  nyctl device list|create|clone|rename|erase|delete [--devices-dir <dir>]
  nyctl image list|install|uninstall [--images-dir <dir>] [--framework <framework.dex>]
  nyctl adb [--bind 127.0.0.1:5555] [--framework <framework.dex>] [--instance-dir <dir>]
  nyctl openurl <uri> [--instance-dir <dir>]
  nyctl push <title> <body> [--app <name>] [--instance-dir <dir>]
  nyctl location <lat,lon> [label] [--instance-dir <dir>]
  nyctl battery <pct> [charging] [--instance-dir <dir>]
  nyctl status-bar [--time HH:MM] [--reset] [--instance-dir <dir>]
  nyctl privacy reset <pkg> [--instance-dir <dir>]
  nyctl new-window [--device <src>] [--devices-dir <dir>]  boot another simulator in parallel (fresh device+settings); legacy: [--instance-dir <dir>]
  nyctl snapshot save|list|restore|delete [name] [--instance-dir <dir>]
  nyctl <file.dex>                   shorthand for `run`
";

enum MainError {
    Usage,
    Failure(String),
}

impl From<std::io::Error> for MainError {
    fn from(e: std::io::Error) -> Self {
        MainError::Failure(e.to_string())
    }
}
impl From<dex::DexError> for MainError {
    fn from(e: dex::DexError) -> Self {
        MainError::Failure(e.to_string())
    }
}
impl From<vm::VmError> for MainError {
    fn from(e: vm::VmError) -> Self {
        MainError::Failure(e.to_string())
    }
}
impl From<apk::ApkError> for MainError {
    fn from(e: apk::ApkError) -> Self {
        MainError::Failure(e.to_string())
    }
}
impl From<engine::EngineError> for MainError {
    fn from(e: engine::EngineError) -> Self {
        MainError::Failure(e.to_string())
    }
}
impl From<device::DeviceError> for MainError {
    fn from(e: device::DeviceError) -> Self {
        MainError::Failure(e.to_string())
    }
}
impl From<ndimg::ImageError> for MainError {
    fn from(e: ndimg::ImageError) -> Self {
        MainError::Failure(e.to_string())
    }
}

type CmdResult<T> = Result<T, MainError>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(MainError::Usage) => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
        Err(MainError::Failure(msg)) => {
            eprintln!("nyctl: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> CmdResult<()> {
    match args {
        [] => cmd_boot(&[]),
        [arg] if arg == "--help" || arg == "-h" || arg == "help" => {
            print!("{USAGE}");
            Ok(())
        }
        [cmd, rest @ ..] => match cmd.as_str() {
            "run" => cmd_run(rest),
            "dump" => cmd_dump(rest),
            "inspect" => cmd_inspect(rest),
            "boot" | "sim" => cmd_boot(rest),
            "device" => cmd_device(rest),
            "image" => cmd_image(rest),
            "avd" => cmd_avd(rest),
            "adb" => cmd_adb(rest),
            "openurl" => cmd_openurl(rest),
            "push" => cmd_push(rest),
            "location" => cmd_location(rest),
            "battery" => cmd_battery(rest),
            "status-bar" => cmd_status_bar(rest),
            "privacy" => cmd_privacy(rest),
            "new-window" => cmd_new_window(rest),
            "snapshot" => cmd_snapshot(rest),
            other if other.ends_with(".dex") => {
                let mut all = vec![other.to_owned()];
                all.extend(rest.iter().cloned());
                cmd_run(&all)
            }
            _ => Err(MainError::Usage),
        },
    }
}

/// Center `window` neatly on the primary monitor (fixes multi-monitor spawning on secondary screens).
pub fn center_window_on_primary(window: &winit::window::Window) {
    let Some(monitor) = window
        .primary_monitor()
        .or_else(|| window.current_monitor())
    else {
        return;
    };
    let mpos = monitor.position();
    let msize = monitor.size();
    let wsize = window.outer_size();
    let x = mpos.x + (msize.width as i32 - wsize.width as i32) / 2;
    let y = mpos.y + (msize.height as i32 - wsize.height as i32) / 2;
    window.set_outer_position(winit::dpi::PhysicalPosition::new(x.max(mpos.x), y.max(mpos.y)));
}

fn cmd_avd(args: &[String]) -> CmdResult<()> {
    let sdk = avd_backend::find_android_sdk().ok_or_else(|| {
        MainError::Failure(
            "Android SDK tidak ditemukan. Set ANDROID_SDK_ROOT atau install Android Studio.".into(),
        )
    })?;
    let sub = args.first().map(String::as_str).unwrap_or("list");
    if sub == "list" {
        println!("SDK: {}", sdk.display());
        println!("Accel: {}", avd_backend::accel_status(&sdk));
        println!("System images:");
        for img in avd_backend::list_system_images(&sdk) {
            println!("  {} / {} / {}", img.api_dir, img.tag, img.abi);
        }
        println!("AVDs:");
        for avd in avd_backend::list_avds(&sdk) {
            println!(
                "  {} (API {}, {}x{}, {} MB, {}{})",
                avd.name,
                avd.api_level,
                avd.width,
                avd.height,
                avd.ram_mb,
                avd.abi,
                if avd.has_play_store { ", Google Play" } else { "" }
            );
        }
        return Ok(());
    }
    let avds = avd_backend::list_avds(&sdk);
    let avd = avds
        .into_iter()
        .find(|a| a.name.eq_ignore_ascii_case(sub))
        .ok_or_else(|| MainError::Failure(format!("AVD '{sub}' tidak ditemukan")))?;
    run_avd_window(&sdk, &avd).map_err(MainError::Failure)
}

fn run_avd_window(sdk: &std::path::Path, avd: &avd_backend::AvdInfo) -> Result<(), String> {
    use winit::event::{ElementState, Event, MouseButton, WindowEvent};
    use winit::event_loop::{ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};

    let session = avd_backend::AvdSession::start(sdk, avd, 5556)?;
    let frame_spec = gfx::frames::frame_by_name(&avd.name)
        .unwrap_or(&gfx::frames::HARDWARE_FRAMES[0]);
    let mut show_inspector = true;
    let mut inspector_tab = gfx::chrome::InspectorTab::Logcat;
    let mut log_filter = gfx::chrome::LogLevelFilter::All;
    let mut win_w = 960u32 + if show_inspector { gfx::chrome::DEV_INSPECTOR_W as u32 } else { 0 };
    let mut win_h = 740u32;
    let mut dpr = 1.0f32;
    let mut presenter: Option<ActivePresenter> = None;
    let mut window: Option<std::sync::Arc<winit::window::Window>> = None;
    let mut cursor: Option<(f64, f64)> = None;
    let mut drag_start: Option<(i32, i32)> = None;
    let mut drop_hover = false;
    let mut insp_hits: Option<(gfx::chrome::ChromeRect, [gfx::chrome::ChromeRect; 3], gfx::chrome::ChromeRect)> = None;
    let mut dock_hits: [gfx::chrome::ChromeRect; 6] = [gfx::chrome::ChromeRect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }; 6];
    let mut last_screen = gfx::chrome::ChromeRect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };

    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop
        .run(move |event, elwt| match event {
            Event::Resumed => {
                if window.is_none() {
                    let attrs = winit::window::WindowBuilder::new()
                        .with_title(format!("NyawitDroid AVD — {} (API {} · WHPX)", avd.name, avd.api_level))
                        .with_inner_size(winit::dpi::LogicalSize::new(win_w, win_h));
                    if let Ok(w) = attrs.build(elwt) {
                        let w = std::sync::Arc::new(w);
                        dpr = w.scale_factor().max(1.0) as f32;
                        let phys = w.inner_size();
                        presenter = ActivePresenter::new(w.clone(), phys.width, phys.height, false).ok();
                        center_window_on_primary(&w);
                        window = Some(w);
                    }
                }
            }
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => elwt.exit(),
                WindowEvent::HoveredFile(_) => drop_hover = true,
                WindowEvent::HoveredFileCancelled => drop_hover = false,
                WindowEvent::DroppedFile(path) => {
                    drop_hover = false;
                    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("apk")) {
                        session.install_apk(path);
                    }
                }
                WindowEvent::Resized(sz) => {
                    win_w = (sz.width as f32 / dpr.max(1.0)).round().max(640.0) as u32;
                    win_h = (sz.height as f32 / dpr.max(1.0)).round().max(480.0) as u32;
                    if let Some(p) = &mut presenter {
                        p.resize(sz.width, sz.height);
                    }
                }
                WindowEvent::CursorMoved { position, .. } => cursor = Some((position.x, position.y)),
                WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                    if let (Some((cx, cy)), Some(w)) = (cursor, &window) {
                        let inner = w.inner_size();
                        let lx = (cx * win_w as f64 / inner.width.max(1) as f64) as f32;
                        let ly = (cy * win_h as f64 / inner.height.max(1) as f64) as f32;
                        if let Some((close_r, tabs, clear_r)) = insp_hits {
                            if close_r.contains(lx, ly) {
                                show_inspector = false;
                                return;
                            }
                            if inspector_tab == gfx::chrome::InspectorTab::Logcat
                                && gfx::chrome::inspector_filter_rect(win_w as f32 - gfx::chrome::DEV_INSPECTOR_W).contains(lx, ly)
                            {
                                log_filter = log_filter.next();
                                return;
                            }
                            if clear_r.contains(lx, ly) && inspector_tab == gfx::chrome::InspectorTab::Logcat {
                                if let Ok(mut b) = session.logs.lock() { b.clear(); }
                                return;
                            }
                            for (i, r) in tabs.iter().enumerate() {
                                if r.contains(lx, ly) {
                                    inspector_tab = match i {
                                        0 => gfx::chrome::InspectorTab::Logcat,
                                        1 => gfx::chrome::InspectorTab::Controls,
                                        _ => gfx::chrome::InspectorTab::Info,
                                    };
                                    return;
                                }
                            }
                        }
                        for (i, r) in dock_hits.iter().enumerate() {
                            if r.contains(lx, ly) {
                                match i {
                                    0 => session.keyevent(4),   // BACK
                                    1 => session.keyevent(3),   // HOME
                                    2 => session.keyevent(187), // RECENTS
                                    3 => session.keyevent(120), // SYSRQ
                                    4 => session.keyevent(26),  // POWER
                                    _ => show_inspector = !show_inspector,
                                }
                                return;
                            }
                        }
                        if lx >= last_screen.x && lx < last_screen.x + last_screen.w
                            && ly >= last_screen.y && ly < last_screen.y + last_screen.h
                        {
                            let gx = ((lx - last_screen.x) * avd.width as f32 / last_screen.w.max(1.0)) as i32;
                            let gy = ((ly - last_screen.y) * avd.height as f32 / last_screen.h.max(1.0)) as i32;
                            drag_start = Some((gx, gy));
                        }
                    }
                }
                WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => {
                    if let (Some((x0, y0)), Some((cx, cy)), Some(w)) = (drag_start.take(), cursor, &window) {
                        let inner = w.inner_size();
                        let lx = (cx * win_w as f64 / inner.width.max(1) as f64) as f32;
                        let ly = (cy * win_h as f64 / inner.height.max(1) as f64) as f32;
                        let x1 = ((lx - last_screen.x) * avd.width as f32 / last_screen.w.max(1.0)) as i32;
                        let y1 = ((ly - last_screen.y) * avd.height as f32 / last_screen.h.max(1.0)) as i32;
                        if (x1 - x0).abs() > 16 || (y1 - y0).abs() > 16 {
                            session.swipe(x0, y0, x1, y1);
                        } else {
                            session.tap(x0, y0);
                        }
                    }
                }
                WindowEvent::KeyboardInput { event: ke, .. } => {
                    if ke.state == ElementState::Pressed {
                        match ke.physical_key {
                            PhysicalKey::Code(KeyCode::Escape) => session.keyevent(4),
                            PhysicalKey::Code(KeyCode::KeyH) => session.keyevent(3),
                            PhysicalKey::Code(KeyCode::Enter) => session.keyevent(66),
                            PhysicalKey::Code(KeyCode::Backspace) => session.keyevent(67),
                            _ => {
                                if let Some(txt) = ke.text.as_deref() {
                                    let clean: String = txt.chars().filter(|c| !c.is_control()).collect();
                                    if !clean.is_empty() {
                                        session.send_text(&clean);
                                    }
                                }
                            }
                        }
                    }
                }
                WindowEvent::RedrawRequested => {
                    let mut fb = gfx::Framebuffer::new(win_w, win_h, 0xFFFF_FFFF);
                    let insp_w = if show_inspector { gfx::chrome::DEV_INSPECTOR_W } else { 0.0 };
                    let sb_w = gfx::chrome::SIM_SIDEBAR_W;
                    let canvas_w = (win_w as f32 - sb_w - insp_w).max(280.0);
                    let st = session.status.lock().map(|s| s.clone()).unwrap_or_default();
                    let sb_items = [gfx::chrome::SidebarDevice {
                        name: &avd.name,
                        subtitle: if st.contains("Aktif") { "AVD · WHPX Aktif" } else { "AVD · Booting" },
                        version: &format!("{}.0", avd.api_level.saturating_sub(21)),
                        form_kind: 0,
                        selected: true,
                        active: true,
                    }];
                    gfx::chrome::draw_sage_sidebar(&mut fb, sb_w, win_h as f32, "", &sb_items);
                    fb.draw_text(&avd.name, sb_w + 22.0, 26.0, 14.5, 0xFF14_231B);
                    fb.draw_text(
                        &format!("Android {} · API {} · WHPX · {}", avd.api_level.saturating_sub(21), avd.api_level, st),
                        sb_w + 22.0,
                        41.0,
                        10.2,
                        0xFF5A_6E61,
                    );
                    let cf = gfx::frames::layout_frame(
                        frame_spec,
                        sb_w + 30.0,
                        60.0,
                        canvas_w - 60.0,
                        win_h as f32 - 134.0,
                    );
                    last_screen = gfx::chrome::ChromeRect {
                        x: cf.screen.x,
                        y: cf.screen.y,
                        w: cf.screen.w,
                        h: cf.screen.h,
                    };
                    let guest_opt = session.frame.lock().ok().and_then(|g| g.clone());
                    gfx::frames::draw_hardware_frame(&mut fb, frame_spec, &cf, guest_opt.as_ref());
                    dock_hits = gfx::chrome::draw_bottom_emulator_dock(
                        &mut fb,
                        sb_w + canvas_w * 0.5,
                        (cf.bezel.y + cf.bezel.h + 16.0).min(win_h as f32 - 48.0),
                    );
                    insp_hits = if show_inspector {
                        let raw_logs: Vec<avd_backend::LiveLog> = session
                            .logs
                            .lock()
                            .map(|b| b.iter().rev().take(12).cloned().collect())
                            .unwrap_or_default();
                        let view_logs: Vec<gfx::chrome::InspectorLog<'_>> = raw_logs
                            .iter()
                            .map(|l| gfx::chrome::InspectorLog {
                                level: l.level,
                                tag: &l.tag,
                                time: &l.time,
                                message: &l.message,
                            })
                            .collect();
                        let hi = gfx::chrome::draw_dev_inspector_ex(
                            &mut fb,
                            win_w as f32 - insp_w,
                            win_h as f32,
                            inspector_tab,
                            log_filter,
                            &view_logs,
                            &avd.name,
                            avd.api_level,
                            &format!("{}×{}", avd.width, avd.height),
                        );
                        Some((hi.close, hi.tabs, hi.clear_logs))
                    } else {
                        None
                    };
                    if drop_hover {
                        desktop::draw_drop_overlay(
                            &mut fb,
                            desktop::DesktopTheme::Light,
                            Some("Drop APK to install on live AVD"),
                        );
                    }
                    if drop_hover {
                        desktop::draw_drop_overlay(
                            &mut fb,
                            desktop::DesktopTheme::Light,
                            Some("Drop APK to install on live AVD"),
                        );
                    }
                    if let Some(p) = &mut presenter {
                        let _ = p.present(&fb);
                    }
                }
                _ => {}
            },
            Event::AboutToWait => {
                if let Some(w) = &window {
                    w.request_redraw();
                }
                elwt.set_control_flow(ControlFlow::WaitUntil(
                    std::time::Instant::now() + std::time::Duration::from_millis(200),
                ));
            }
            _ => {}
        })
        .map_err(|e| e.to_string())
}

fn cmd_run(args: &[String]) -> CmdResult<()> {
    // Split `--framework <path>` / `--framework=<path>` flags from positionals.
    let mut framework_path: Option<String> = None;
    let mut positional: Vec<&String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--framework" {
            let Some(value) = args.get(i + 1) else {
                return Err(MainError::Usage);
            };
            framework_path = Some(value.clone());
            i += 2;
        } else if let Some(value) = arg.strip_prefix("--framework=") {
            framework_path = Some(value.to_owned());
            i += 1;
        } else {
            positional.push(arg);
            i += 1;
        }
    }
    let Some(path) = positional.first() else {
        return Err(MainError::Usage);
    };
    let bytes = std::fs::read(path)?;
    let dex_file = dex::DexFile::parse(&bytes)?;
    let class_desc = match positional.get(1) {
        Some(name) => normalize_class(name),
        None => detect_main_class(&dex_file).ok_or_else(|| {
            MainError::Failure(
                "no class with main([Ljava/lang/String;)V found; pass a class name".to_owned(),
            )
        })?,
    };
    let stdout = std::io::stdout();
    let mut locked = stdout.lock();
    match &framework_path {
        Some(fw_path) => {
            let fw_bytes = std::fs::read(fw_path)?;
            let framework = dex::DexFile::parse(&fw_bytes)?;
            let mut machine = vm::Vm::new_with_dexes(vec![framework, dex_file], &mut locked);
            machine.run_main(&class_desc)?;
        }
        None => {
            let mut machine = vm::Vm::new(dex_file, &mut locked);
            machine.run_main(&class_desc)?;
        }
    }
    locked.flush()?;
    Ok(())
}

fn cmd_dump(args: &[String]) -> CmdResult<()> {
    let Some(path) = args.first() else {
        return Err(MainError::Usage);
    };
    let bytes = std::fs::read(path)?;
    let dex_file = dex::DexFile::parse(&bytes)?;
    print!("{}", dex_file.dump());
    Ok(())
}

fn cmd_inspect(args: &[String]) -> CmdResult<()> {
    let Some(path) = args.first() else {
        return Err(MainError::Usage);
    };
    let bytes = std::fs::read(path)?;
    let archive = apk::ApkArchive::parse(&bytes)?;
    if let Some(err) = &archive.resources_error {
        eprintln!("nyctl: warning: resources.arsc not fully parsed: {err}");
    }
    print!("{}", archive.info.format_inspect());
    Ok(())
}

struct BootArgs {
    apk: Option<String>,
    framework: Option<String>,
    device: Option<String>,
    devices_dir: String,
    headless: bool,
    use_gpu: bool,
    script: Option<String>,
    screenshot: Option<String>,
    width: u32,
    height: u32,
    frames: usize,
    tap: Option<(f32, f32)>,
    /// Explicit `--instance-dir`, if given. `None` keeps the default
    /// instance, whose device definition lives in its own
    /// `device.conf` next to (not inside) its `settings.conf`.
    instance_dir: Option<String>,
}

fn parse_boot_args(args: &[String]) -> Result<BootArgs, MainError> {
    let mut out = BootArgs {
        apk: None,
        framework: None,
        device: None,
        devices_dir: ".nyawit/devices".to_owned(),
        headless: false,
        use_gpu: false,
        script: None,
        screenshot: None,
        width: 412,
        height: 915,
        frames: 3,
        tap: None,
        instance_dir: None,
    };
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let (flag, inline_val): (&str, Option<String>) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_owned())),
            _ => (arg.as_str(), None),
        };
        let take_value = |i: &mut usize| -> Result<String, MainError> {
            if let Some(v) = &inline_val {
                return Ok(v.clone());
            }
            let v = args.get(*i + 1).ok_or(MainError::Usage)?;
            *i += 1;
            Ok(v.clone())
        };
        match flag {
            "--framework" => out.framework = Some(take_value(&mut i)?),
            "--device" => out.device = Some(take_value(&mut i)?),
            "--devices-dir" => out.devices_dir = take_value(&mut i)?,
            "--script" => out.script = Some(take_value(&mut i)?),
            "--screenshot" => out.screenshot = Some(take_value(&mut i)?),
            "--width" => out.width = take_value(&mut i)?.parse().map_err(|_| MainError::Usage)?,
            "--height" => {
                out.height = take_value(&mut i)?.parse().map_err(|_| MainError::Usage)?;
            }
            "--frames" => out.frames = take_value(&mut i)?.parse().map_err(|_| MainError::Usage)?,
            "--tap" => {
                let v = take_value(&mut i)?;
                let (x, y) = v.split_once(',').ok_or(MainError::Usage)?;
                out.tap = Some((
                    x.parse().map_err(|_| MainError::Usage)?,
                    y.parse().map_err(|_| MainError::Usage)?,
                ));
            }
            "--instance-dir" => out.instance_dir = Some(take_value(&mut i)?),
            "--headless" => out.headless = true,
            "--gpu" => out.use_gpu = true,
            _ if flag.starts_with("--") => return Err(MainError::Usage),
            other => {
                if out.apk.is_some() {
                    return Err(MainError::Usage);
                }
                out.apk = Some(other.to_owned());
            }
        }
        i += 1;
    }
    Ok(out)
}

fn resolve_framework_bytes(explicit: &Option<String>) -> CmdResult<Option<Vec<u8>>> {
    let path = match explicit {
        Some(p) => Some(p.clone()),
        None => {
            let default = "framework/framework.dex";
            if std::path::Path::new(default).exists() {
                Some(default.to_owned())
            } else {
                None
            }
        }
    };
    match path {
        Some(p) => Ok(Some(std::fs::read(&p)?)),
        None => Ok(None),
    }
}

fn cmd_boot(args: &[String]) -> CmdResult<()> {
    let opts = parse_boot_args(args)?;
    let mut instance_dir = opts
        .instance_dir
        .as_deref()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(".nyawit/instances/default"));
    let mut dev_name = "Pixel 7".to_owned();
    let mut dev_api = 33u32;
    let mut dev_w = opts.width;
    let mut dev_h = opts.height;
    if let Some(ref named) = opts.device {
        let mgr = device::DeviceManager::new(&opts.devices_dir);
        let inst = mgr.get(named)?;
        instance_dir = inst.dir.clone();
        dev_name = inst.name;
        dev_api = inst.api_level;
        dev_w = inst.width;
        dev_h = inst.height;
    } else {
        // Device definition and runtime settings are separate files
        // in the instance dir: `device.conf` (hardware, loaded or
        // created once here) vs `settings.conf` (session settings,
        // owned by the engine). A stored definition wins over the
        // built-in defaults so each instance boots as itself.
        match device::DeviceInstance::load_from_dir(&instance_dir) {
            Ok(rec) => {
                dev_name = rec.name;
                dev_api = rec.api_level;
                dev_w = rec.width;
                dev_h = rec.height;
            }
            Err(_) => {
                let (dpi, ram_mb) = device::DevicePreset::by_name(&dev_name)
                    .map(|p| (p.dpi, p.ram_mb))
                    .unwrap_or((420, 8192));
                let profile = if dev_w >= 600 {
                    device::DeviceProfile::Tablet
                } else if dev_w >= 400 {
                    device::DeviceProfile::Phablet
                } else {
                    device::DeviceProfile::Phone
                };
                let record = device::DeviceInstance {
                    name: dev_name.clone(),
                    slug: device::slugify(&dev_name),
                    api_level: dev_api,
                    profile,
                    width: dev_w,
                    height: dev_h,
                    dpi,
                    ram_mb,
                    dir: instance_dir.clone(),
                };
                let _ = record.save();
            }
        }
    }
    let framework_bytes = resolve_framework_bytes(&opts.framework)?;

    if opts.headless {
        if let Some(script_path) = &opts.script {
            let text = std::fs::read_to_string(script_path)?;
            let cmds = engine::script::parse_script(&text)?;
            let report = engine::script::run_script(
                &instance_dir,
                framework_bytes.as_deref(),
                dev_w,
                dev_h,
                &cmds,
            )?;
            println!(
                "script: commands={} launched={:?} screenshots={} recents={:?}",
                report.executed_commands,
                report.launched_activities,
                report.screenshots.len(),
                report.recents
            );
            return Ok(());
        }
        let Some(apk_path) = &opts.apk else {
            return Err(MainError::Usage);
        };
        let apk_bytes = std::fs::read(apk_path)?;
        let boot_opts = engine::BootOptions {
            width: dev_w,
            height: dev_h,
            frame_count: opts.frames,
            tap: opts.tap,
            screenshot: opts.screenshot.as_ref().map(std::path::PathBuf::from),
        };
        let report = engine::boot_headless(&apk_bytes, framework_bytes.as_deref(), &boot_opts)?;
        println!(
            "boot: activity={} frames={} avg_frame_ms={:.2} recents={:?}",
            report.activity, report.frames, report.avg_frame_ms, report.recents
        );
        if let Some(path) = &opts.screenshot {
            println!("screenshot: {path}");
        }
        return Ok(());
    }

    // Entry flow: a plain boot (no device, no instance, no APK, no
    // custom size) opens the Device Manager first — devices are
    // created/configured there and run from there, like starting
    // from a device list instead of a single hardwired emulator.
    if opts.device.is_none()
        && opts.instance_dir.is_none()
        && opts.apk.is_none()
        && opts.width == 412
        && opts.height == 915
    {
        return manager::run_manager_window(
            std::path::PathBuf::from(&opts.devices_dir),
            instance_dir.clone(),
        )
        .map_err(MainError::Failure);
    }

    // Windowed standalone simulator: opens directly to SpringBoard Home Screen
    // even with zero APKs installed, or installs & launches `opts.apk` if passed.
    if let Some(apk_path) = &opts.apk {
        let info = engine::install_apk(&instance_dir, std::path::Path::new(apk_path))?;
        println!("installed {} ({})", info.package, apk_path);
    }
    let installed = engine::list_installed_apps(&instance_dir)?;
    let framework_dex = match &framework_bytes {
        Some(bytes) => Some(dex::DexFile::parse(bytes)?),
        None => None,
    };
    let mut session =
        engine::DeviceSession::new(framework_dex, installed, dev_w, dev_h, std::io::stdout());
    session.set_device_info(dev_name, dev_api);
    session.set_instance_dir(instance_dir.clone());
    // Materialize this instance's settings file up front so the
    // device/settings split is visible on disk from the first boot.
    session.save_state();
    // Auto-start the ADB sidecar and register with the host adb
    // server exactly like a real emulator (`host:emulator:<port>`),
    // so the device shows up in `adb devices` / Android Studio
    // without a manual `adb connect` first.
    let framework_path = opts
        .framework
        .clone()
        .unwrap_or_else(|| "framework/framework.dex".to_owned());
    if let Some(adb_port) = start_adb_sidecar(
        instance_dir.clone(),
        std::path::PathBuf::from(framework_path),
        session.device_name().to_owned(),
        dev_api,
        dev_w as i32,
        dev_h as i32,
    ) {
        session.show_toast(format!(
            "ADB emulator-{} · 127.0.0.1:{adb_port}",
            adb_port - 1
        ));
    }
    session.set_webcam_enabled(true);
    // Real DPR is applied when the window is created (see run_window);
    // start at 1.0 instead of forcing a supersampled 2x render.
    session.set_render_scale(1.0);
    if let Some(apk_path) = &opts.apk {
        let apk_bytes = std::fs::read(apk_path)?;
        let activity = session.launch_apk(apk_bytes)?;
        println!("launched {activity}");
    }
    run_window(
        session,
        instance_dir,
        std::path::PathBuf::from(&opts.devices_dir),
        opts.use_gpu,
    )
    .map_err(MainError::Failure)
}

/// Toolbar zones left of the icon-button cluster: the device title
/// opens the device/SDK picker, the plain "Features" label opens the
/// features menu (named after the iOS Simulator's Features menu).
/// Everything else in the strip is the icon cluster drawn by
/// `gfx::chrome::draw_toolbar` — one slim layer, no text pills.
const PICKER_ZONE_W: f64 = 118.0;
const TOOLS_ZONE_X: f32 = 118.0;
const TOOLS_ZONE_W: f64 = 78.0;

/// Device picker entries come from the device crate so the picker,
/// the presented bezel/camera, and density all describe the same
/// hardware preset.
const DEVICE_PRESETS: &[device::DevicePreset] = device::DEVICE_PRESETS;
pub(crate) const SDK_PRESETS: [(u32, &str); 6] = [
    (30, "Android 11"),
    (31, "Android 12"),
    (32, "Android 12L"),
    (33, "Android 13"),
    (34, "Android 14"),
    (35, "Android 15"),
];

/// Window zoom that shows a preset at a sensible on-screen height
/// (compact phones a little larger, tablets shrunk to fit).
fn preset_zoom(preset: &device::DevicePreset) -> f32 {
    (660.0 / preset.height as f32).clamp(0.45, 0.9)
}
const PICKER_X: f32 = 10.0;
const PICKER_Y: f32 = gfx::chrome::TOOLBAR_H + 6.0;
const PICKER_W: f32 = 224.0;
const PICKER_ROW_H: f32 = 28.0;
const TOOLS_X: f32 = 176.0;
const TOOLS_W: f32 = 216.0;
const TOOLS_ROW_H: f32 = 26.0;
const TOOLS_ITEMS: [&str; 18] = [
    "Battery: Cycle %",
    "Battery: Toggle Charge",
    "Network: Cycle Mode",
    "GPS: Cycle City",
    "Biometric: Match",
    "Biometric: Fail",
    "Push Notification",
    "Shake Device",
    "Nav: Gesture / 3-Btn",
    "Wallpaper: Next",
    "Debug: FPS HUD",
    "Debug: Slow Anim / Bounds",
    "New Simulator Window",
    "Status Bar: Clean 09:41",
    "Reduce Motion: Toggle",
    "Appearance: Toggle Guest",
    "Window Theme: Toggle Host",
    "Screenshot: Copy Screen",
];

/// Window geometry: the single-layer `gfx::chrome` layout (one 36px
/// toolbar, proportional bezel, one punch-hole) plus the guest size
/// it was computed for. Drawing and hit-testing share this value.
struct SimulatorLayout {
    chrome: gfx::chrome::ChromeLayout,
    dev_w: u32,
    /// Active hardware preset whose bezel/corner/camera proportions
    /// were applied to `chrome`, if the device matches a preset.
    preset: Option<&'static device::DevicePreset>,
}

impl SimulatorLayout {
    fn win_w(&self) -> u32 {
        self.chrome.win_w.round() as u32
    }

    fn win_h(&self) -> u32 {
        self.chrome.win_h.round() as u32
    }

    /// True when the host chrome draws the punch-hole camera, so the
    /// guest status bar must not draw its own (exactly one camera).
    /// Tablets have no centered cutout even in portrait.
    fn host_draws_cutout(&self) -> bool {
        let preset_has_camera = !matches!(
            self.preset.map(|preset| preset.camera),
            Some(device::CameraCutout::None)
        );
        preset_has_camera && self.chrome.punch_hole.is_some() && self.dev_w < 600
    }
}

fn compute_layout_fit(
    win_w: u32,
    win_h: u32,
    dev_w: u32,
    dev_h: u32,
    show_bezel: bool,
    preset: Option<&'static device::DevicePreset>,
) -> SimulatorLayout {
    let mut chrome = gfx::chrome::ChromeLayout::compute(
        win_w as f32,
        win_h as f32,
        dev_w as f32,
        dev_h as f32,
        show_bezel,
    );
    if let Some(preset) = preset {
        apply_device_preset(&mut chrome, preset, dev_w);
    }
    SimulatorLayout {
        chrome,
        dev_w,
        preset,
    }
}

/// Bend the baseline chrome toward one device preset without
/// touching `ChromeLayout::compute`: the bezel ring grows/shrinks
/// around the (unchanged) guest screen, the screen corner radius is
/// scaled, and the punch-hole moves left or disappears per preset.
/// Landscape and bezel-off layouts keep no host cutout.
fn apply_device_preset(
    chrome: &mut gfx::chrome::ChromeLayout,
    preset: &device::DevicePreset,
    dev_w: u32,
) {
    if chrome.bezel_thickness <= 0.0 {
        return;
    }
    let thickness = (chrome.bezel_thickness * preset.bezel_scale).clamp(4.0, 18.0);
    let delta = thickness - chrome.bezel_thickness;
    chrome.bezel.x -= delta;
    chrome.bezel.y -= delta;
    chrome.bezel.w += delta * 2.0;
    chrome.bezel.h += delta * 2.0;
    chrome.bezel_thickness = thickness;
    chrome.screen_radius = (chrome.screen_radius * preset.corner_scale)
        .clamp(4.0, chrome.screen.w.min(chrome.screen.h) * 0.25);
    chrome.bezel_radius = chrome.screen_radius + thickness;

    let portrait = chrome.screen.h > chrome.screen.w;
    let cam_cy = gfx::chrome::punch_hole_center_y(chrome.screen.y, chrome.screen.w, dev_w as f32);
    let cam_r = gfx::chrome::punch_hole_radius(chrome.screen.w);
    chrome.punch_hole = match preset.camera {
        device::CameraCutout::None => None,
        device::CameraCutout::Center if portrait => Some((chrome.screen.center_x(), cam_cy, cam_r)),
        device::CameraCutout::Left if portrait => {
            Some((chrome.screen.x + chrome.screen.w * 0.09, cam_cy, cam_r))
        }
        _ => None,
    };
}

fn default_window_for_device(dev_w: u32, dev_h: u32, zoom: f32, show_bezel: bool) -> (u32, u32) {
    let (w, h) = gfx::chrome::ChromeLayout::window_size_with_rail(
        dev_w as f32,
        dev_h as f32,
        zoom,
        show_bezel,
    );
    (w.ceil() as u32, h.ceil() as u32)
}

fn exact_window_for_device(
    dev_w: u32,
    dev_h: u32,
    show_sidebar: bool,
) -> (u32, u32) {
    let sb = if show_sidebar { gfx::chrome::SIM_SIDEBAR_W } else { 0.0 };
    if dev_w > dev_h {
        ((sb + 780.0).ceil() as u32, 620)
    } else {
        ((sb + 760.0).ceil() as u32, 740)
    }
}

/// Interactive hit regions of the Reference Image 2 simulator shell.
#[derive(Debug, Clone)]
struct SimShellHit {
    sidebar_add: gfx::chrome::ChromeRect,
    sidebar_toggle: gfx::chrome::ChromeRect,
    sidebar_rows: Vec<(usize, gfx::chrome::ChromeRect)>,
    title_zone: gfx::chrome::ChromeRect,
    header_buttons: [(gfx::chrome::SimHeaderAction, gfx::chrome::ChromeRect); 11],
    dock_buttons: [gfx::chrome::ChromeRect; 6],
}

fn sim_device_form_kind(name: &str, w: u32) -> u8 {
    let lower = name.to_ascii_lowercase();
    if lower.contains("watch") || lower.contains("wear") {
        3
    } else if lower.contains("fold") {
        2
    } else if w >= 600 || lower.contains("tablet") {
        1
    } else {
        0
    }
}

#[allow(clippy::too_many_arguments)]
fn compose_exact_sim_frame(
    out_slot: &mut Option<gfx::Framebuffer>,
    screen: &gfx::Framebuffer,
    layout: &SimulatorLayout,
    device_name: &str,
    api_level: u32,
    show_sidebar: bool,
    show_bezel: bool,
    picker_open: bool,
    tools_open: bool,
    hover_header: Option<gfx::chrome::SimHeaderAction>,
    drop_active: bool,
    anim_scale: f32,
    guest_light: bool,
) -> SimShellHit {
    let scale = screen.scale;
    let pw = (layout.chrome.win_w * scale).round().max(1.0) as u32;
    let ph = (layout.chrome.win_h * scale).round().max(1.0) as u32;
    let out = match out_slot {
        Some(fb) if fb.width == pw && fb.height == ph && (fb.scale - scale).abs() < 0.001 => fb,
        slot => slot.insert(gfx::Framebuffer::new_hidpi(
            layout.win_w(),
            layout.win_h(),
            scale,
            0xFFFF_FFFF,
        )),
    };
    out.clear(0xFFFF_FFFF);

    let sb_w = if show_sidebar { gfx::chrome::SIM_SIDEBAR_W } else { 0.0 };
    let (sidebar_add, sidebar_toggle, sidebar_rows) = if show_sidebar {
        let ver_s = match api_level {
            30 => "11.0",
            31 => "12.0",
            32 => "12L",
            33 => "13.0",
            34 => "14.0",
            35 => "15.0",
            _ => "16.0",
        };
        let sb_items: Vec<gfx::chrome::SidebarDevice<'_>> = DEVICE_PRESETS
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let sel = p.name == device_name || (i == 0 && !DEVICE_PRESETS.iter().any(|x| x.name == device_name));
                gfx::chrome::SidebarDevice {
                    name: p.name,
                    subtitle: if sel { "Emulator · Aktif" } else { "Emulator" },
                    version: if sel { ver_s } else if p.width >= 600 { "15.0" } else { "14.0" },
                    form_kind: sim_device_form_kind(p.name, p.width),
                    selected: sel,
                    active: sel,
                }
            })
            .collect();
        let (add_r, tog_r, _) =
            gfx::chrome::draw_sage_sidebar(out, sb_w, layout.chrome.win_h, "", &sb_items);
        let rows = (0..DEVICE_PRESETS.len())
            .map(|i| {
                (
                    i,
                    gfx::chrome::ChromeRect {
                        x: 8.0,
                        y: 116.0 + i as f32 * 44.0,
                        w: sb_w - 16.0,
                        h: 40.0,
                    },
                )
            })
            .collect();
        (add_r, tog_r, rows)
    } else {
        // Minimal floating sidebar toggle when collapsed.
        let tog = gfx::chrome::ChromeRect {
            x: 12.0,
            y: 14.0,
            w: 30.0,
            h: 30.0,
        };
        gfx::chrome::draw_floating_capsule(out, tog);
        out.stroke_round_rect(tog.x + 8.5, tog.y + 9.0, 13.0, 12.0, 2.5, 1.3, 0xFF14_231B);
        out.draw_line(tog.x + 13.0, tog.y + 9.0, tog.x + 13.0, tog.y + 21.0, 1.1, 0xFF14_231B);
        (
            gfx::chrome::ChromeRect { x: -10.0, y: -10.0, w: 0.0, h: 0.0 },
            tog,
            Vec::new(),
        )
    };

    // Main pure-white header: bold device name + Android X · API Y subtitle.
    let title_x = if show_sidebar { sb_w + 22.0 } else { 52.0 };
    let rel = match api_level {
        36 => "Android 16",
        _ => SDK_PRESETS
            .iter()
            .find(|(a, _)| *a == api_level)
            .map(|(_, r)| *r)
            .unwrap_or("Android 13"),
    };
    out.draw_text(device_name, title_x, 26.0, 14.5, 0xFF14_231B);
    out.draw_text(
        &format!("{rel} · API {api_level}"),
        title_x,
        41.0,
        10.5,
        0xFF5A_6E61,
    );
    let title_zone = gfx::chrome::ChromeRect {
        x: title_x - 6.0,
        y: 6.0,
        w: 190.0,
        h: 44.0,
    };

    // 4 floating white capsule pill groups right-aligned in header.
    let canvas_w = (layout.chrome.win_w - sb_w).max(200.0);
    let header_buttons = gfx::chrome::draw_sim_header_capsules(
        out,
        sb_w,
        canvas_w,
        show_bezel,
        guest_light,
        tools_open,
        hover_header,
    );

    // Centered hardware frame wrapping the real guest screen (supports all 11 frames!).
    let scaled = scaled_chrome_layout(&layout.chrome, anim_scale);
    let special_frame = gfx::frames::frame_by_name(device_name)
        .filter(|s| s.id != "pixel-9-pro");
    if show_bezel {
        if let Some(spec) = special_frame {
            let cf = gfx::frames::layout_frame(
                spec,
                sb_w + 32.0,
                gfx::chrome::SIM_HEADER_H + 14.0,
                canvas_w - 64.0,
                layout.chrome.win_h - gfx::chrome::SIM_HEADER_H - gfx::chrome::SIM_DOCK_AREA_H - 22.0,
            );
            gfx::frames::draw_hardware_frame(out, spec, &cf, Some(screen));
        } else {
            gfx::chrome::draw_bezel(out, &scaled, gfx::chrome::ChromeTheme::Light);
            out.blit_rounded_scaled(
                screen,
                scaled.screen.x,
                scaled.screen.y,
                scaled.screen.w,
                scaled.screen.h,
                scaled.screen_radius,
            );
            if layout.host_draws_cutout() {
                gfx::chrome::draw_punch_hole(out, &scaled);
            }
        }
    } else {
        out.blit_rounded_scaled(
            screen,
            scaled.screen.x,
            scaled.screen.y,
            scaled.screen.w,
            scaled.screen.h,
            scaled.screen_radius,
        );
    }

    // Bottom floating capsule dock centered beneath the bezel.
    let dock_cx = sb_w + canvas_w * 0.5;
    let dock_y = (scaled.bezel.y + scaled.bezel.h + 18.0)
        .min(layout.chrome.win_h - 48.0)
        .max(scaled.bezel.y + scaled.bezel.h + 8.0);
    let dock_buttons = gfx::chrome::draw_bottom_emulator_dock(out, dock_cx, dock_y);

    // Optional picker / features dropdown menus (light theme).
    let theme = gfx::chrome::ChromeTheme::Light;
    let palette = theme.palette();
    if picker_open {
        let px = title_x;
        let py = gfx::chrome::SIM_HEADER_H - 4.0;
        let total_h = 26.0
            + DEVICE_PRESETS.len() as f32 * PICKER_ROW_H
            + 26.0
            + SDK_PRESETS.len() as f32 * PICKER_ROW_H
            + 12.0;
        gfx::chrome::draw_menu_panel(
            out,
            theme,
            gfx::chrome::ChromeRect { x: px, y: py, w: PICKER_W, h: total_h },
        );
        out.draw_text("DEVICE", px + 14.0, py + 18.0, 9.5, palette.text_secondary);
        let mut y = py + 26.0;
        for preset in DEVICE_PRESETS {
            let dim = format!("{}×{} {}dpi", preset.width, preset.height, preset.dpi);
            gfx::chrome::draw_menu_row(
                out,
                theme,
                gfx::chrome::ChromeRect { x: px, y, w: PICKER_W, h: PICKER_ROW_H },
                preset.name,
                &dim,
                preset.name == device_name,
            );
            y += PICKER_ROW_H;
        }
        out.draw_text("ANDROID SDK", px + 14.0, y + 18.0, 9.5, palette.text_secondary);
        y += 26.0;
        for (api, rel_s) in SDK_PRESETS {
            gfx::chrome::draw_menu_row(
                out,
                theme,
                gfx::chrome::ChromeRect { x: px, y, w: PICKER_W, h: PICKER_ROW_H },
                &format!("API {api}"),
                rel_s,
                api == api_level,
            );
            y += PICKER_ROW_H;
        }
    }
    if tools_open {
        let total_h = 26.0 + TOOLS_ITEMS.len() as f32 * TOOLS_ROW_H + 8.0;
        let tx = (layout.chrome.win_w - TOOLS_W - 18.0).max(sb_w + 8.0);
        let ty = gfx::chrome::SIM_HEADER_H - 4.0;
        gfx::chrome::draw_menu_panel(
            out,
            theme,
            gfx::chrome::ChromeRect { x: tx, y: ty, w: TOOLS_W, h: total_h },
        );
        out.draw_text("FEATURES / I/O / DEBUG", tx + 14.0, ty + 18.0, 9.2, palette.text_secondary);
        let mut y = ty + 26.0;
        for label in TOOLS_ITEMS {
            gfx::chrome::draw_menu_row(
                out,
                theme,
                gfx::chrome::ChromeRect { x: tx, y, w: TOOLS_W, h: TOOLS_ROW_H },
                label,
                "",
                false,
            );
            y += TOOLS_ROW_H;
        }
    }
    if drop_active {
        desktop::draw_drop_overlay(
            out,
            desktop::DesktopTheme::Light,
            Some("APK installs · photo to Gallery · file to Downloads · link opens"),
        );
    }

    SimShellHit {
        sidebar_add,
        sidebar_toggle,
        sidebar_rows,
        title_zone,
        header_buttons,
        dock_buttons,
    }
}

fn chrome_theme(theme: desktop::DesktopTheme) -> gfx::chrome::ChromeTheme {
    match theme {
        desktop::DesktopTheme::Dark => gfx::chrome::ChromeTheme::Dark,
        desktop::DesktopTheme::Light => gfx::chrome::ChromeTheme::Light,
    }
}

/// Chrome layout shrunk around the device center for the rotation
/// animation (bezel, screen, radii, and punch-hole scale together).
fn scaled_chrome_layout(
    layout: &gfx::chrome::ChromeLayout,
    anim: f32,
) -> gfx::chrome::ChromeLayout {
    let anim = anim.clamp(0.85, 1.0);
    if (anim - 1.0).abs() < f32::EPSILON {
        return *layout;
    }
    let (cx, cy) = (layout.bezel.center_x(), layout.bezel.center_y());
    let scale_rect = |r: gfx::chrome::ChromeRect| gfx::chrome::ChromeRect {
        x: cx + (r.x - cx) * anim,
        y: cy + (r.y - cy) * anim,
        w: r.w * anim,
        h: r.h * anim,
    };
    gfx::chrome::ChromeLayout {
        bezel: scale_rect(layout.bezel),
        screen: scale_rect(layout.screen),
        bezel_thickness: layout.bezel_thickness * anim,
        screen_radius: layout.screen_radius * anim,
        bezel_radius: layout.bezel_radius * anim,
        punch_hole: layout
            .punch_hole
            .map(|(px, py, r)| (cx + (px - cx) * anim, cy + (py - cy) * anim, r * anim)),
        ..*layout
    }
}

/// Map a physical cursor position into logical window coordinates.
fn window_point(
    cursor: (f64, f64),
    inner_w: u32,
    inner_h: u32,
    layout: &SimulatorLayout,
) -> (f64, f64) {
    (
        cursor.0 * layout.chrome.win_w as f64 / inner_w.max(1) as f64,
        cursor.1 * layout.chrome.win_h as f64 / inner_h.max(1) as f64,
    )
}

/// Map a logical window point into guest coordinates, clamped to the
/// guest screen so a live drag that leaves the screen still reports
/// the nearest edge position instead of dropping the stream.
fn guest_point(layout: &SimulatorLayout, wx: f64, wy: f64, dev_w: u32, dev_h: u32) -> (f32, f32) {
    let screen = layout.chrome.screen;
    let gx = (wx - screen.x as f64) * dev_w as f64 / screen.w.max(1.0) as f64;
    let gy = (wy - screen.y as f64) * dev_h as f64 / screen.h.max(1.0) as f64;
    (
        gx.clamp(0.0, dev_w as f64) as f32,
        gy.clamp(0.0, dev_h as f64) as f32,
    )
}

/// Presses that belong to shell gestures (edge back, shade pull-down,
/// bottom home/recents, Alt-pinch) rather than the foreground app's
/// live touch stream. Everywhere else the presenter streams
/// down/move/up to the app as the pointer moves.
fn starts_shell_gesture(x: f32, y: f32, w: f32, h: f32, alt: bool) -> bool {
    alt || x < 28.0 || x > w - 28.0 || y < 48.0 || y > h - 48.0
}

#[allow(clippy::too_many_arguments)]
fn compose_simulator_frame(
    out_slot: &mut Option<gfx::Framebuffer>,
    screen: &gfx::Framebuffer,
    layout: &SimulatorLayout,
    device_name: &str,
    api_level: u32,
    show_bezel: bool,
    picker_open: bool,
    tools_open: bool,
    desktop_theme: desktop::DesktopTheme,
    hover: Option<gfx::chrome::ToolbarAction>,
    drop_active: bool,
    anim_scale: f32,
    guest_light: bool,
) {
    let theme = chrome_theme(desktop_theme);
    let palette = theme.palette();
    let scale = screen.scale;
    let pw = (layout.chrome.win_w * scale).round().max(1.0) as u32;
    let ph = (layout.chrome.win_h * scale).round().max(1.0) as u32;
    let out = match out_slot {
        Some(fb) if fb.width == pw && fb.height == ph && (fb.scale - scale).abs() < 0.001 => fb,
        slot => slot.insert(gfx::Framebuffer::new_hidpi(
            layout.win_w(),
            layout.win_h(),
            scale,
            palette.desk_top,
        )),
    };

    // One chrome layer: desk gradient, one toolbar strip with the
    // device title (picker) and icon buttons, one bezel ring, and
    // exactly one punch-hole camera drawn by the host.
    gfx::chrome::draw_desk(out, theme);
    let mut active = Vec::new();
    if show_bezel {
        active.push(gfx::chrome::ToolbarAction::Bezel);
    }
    // The Theme toolbar button reflects the *guest* appearance
    // (like the iOS Simulator's separate Toggle Appearance); the host
    // window theme is independent and toggled from Features.
    if guest_light {
        active.push(gfx::chrome::ToolbarAction::Theme);
    }
    // Draw device name without Unicode U+25BE (missing on some host fonts),
    // followed by a crisp vector down-chevron.
    gfx::chrome::draw_toolbar(out, &layout.chrome, theme, device_name, &active, hover);
    let name_w = out.measure_text(device_name, 12.0);
    let ch_x = (12.0 + name_w + 9.0).min(PICKER_ZONE_W as f32 - 10.0);
    let ch_y = gfx::chrome::TOOLBAR_H * 0.5 + 1.0;
    out.draw_line(ch_x - 3.5, ch_y - 2.0, ch_x, ch_y + 1.8, 1.4, palette.text_secondary);
    out.draw_line(ch_x, ch_y + 1.8, ch_x + 3.5, ch_y - 2.0, 1.4, palette.text_secondary);
    // Features menu trigger: plain toolbar text, accent when open.
    let tools_color = if tools_open {
        palette.accent
    } else {
        palette.text_secondary
    };
    out.draw_text(
        "Features",
        TOOLS_ZONE_X,
        gfx::chrome::TOOLBAR_H * 0.5 + 4.5,
        12.0,
        tools_color,
    );
    if tools_open {
        let tw = out.measure_text("Features", 12.0);
        out.fill_rect(
            TOOLS_ZONE_X,
            gfx::chrome::TOOLBAR_H - 2.0,
            TOOLS_ZONE_X + tw,
            gfx::chrome::TOOLBAR_H,
            palette.accent,
        );
    }

    let scaled = scaled_chrome_layout(&layout.chrome, anim_scale);
    gfx::chrome::draw_bezel(out, &scaled, theme);
    out.blit_rounded_scaled(
        screen,
        scaled.screen.x,
        scaled.screen.y,
        scaled.screen.w,
        scaled.screen.h,
        scaled.screen_radius,
    );
    if layout.host_draws_cutout() {
        gfx::chrome::draw_punch_hole(out, &scaled);
    }
    gfx::chrome::draw_side_rail(out, &layout.chrome, theme, None);

    if picker_open {
        let total_h = 26.0
            + DEVICE_PRESETS.len() as f32 * PICKER_ROW_H
            + 26.0
            + SDK_PRESETS.len() as f32 * PICKER_ROW_H
            + 12.0;
        let panel = gfx::chrome::ChromeRect {
            x: PICKER_X,
            y: PICKER_Y,
            w: PICKER_W,
            h: total_h,
        };
        gfx::chrome::draw_menu_panel(out, theme, panel);
        out.draw_text(
            "DEVICE",
            PICKER_X + 14.0,
            PICKER_Y + 18.0,
            9.5,
            palette.text_secondary,
        );
        let mut y = PICKER_Y + 26.0;
        for preset in DEVICE_PRESETS {
            let dim = format!("{}×{} {}dpi", preset.width, preset.height, preset.dpi);
            gfx::chrome::draw_menu_row(
                out,
                theme,
                gfx::chrome::ChromeRect {
                    x: PICKER_X,
                    y,
                    w: PICKER_W,
                    h: PICKER_ROW_H,
                },
                preset.name,
                &dim,
                preset.name == device_name,
            );
            y += PICKER_ROW_H;
        }
        out.draw_text(
            "ANDROID SDK",
            PICKER_X + 14.0,
            y + 18.0,
            9.5,
            palette.text_secondary,
        );
        y += 26.0;
        for (api, rel) in SDK_PRESETS {
            let label = format!("API {api}");
            gfx::chrome::draw_menu_row(
                out,
                theme,
                gfx::chrome::ChromeRect {
                    x: PICKER_X,
                    y,
                    w: PICKER_W,
                    h: PICKER_ROW_H,
                },
                &label,
                rel,
                api == api_level,
            );
            y += PICKER_ROW_H;
        }
    }

    if tools_open {
        let total_h = 26.0 + TOOLS_ITEMS.len() as f32 * TOOLS_ROW_H + 8.0;
        let tx = TOOLS_X.min(layout.chrome.win_w - TOOLS_W - 8.0).max(8.0);
        gfx::chrome::draw_menu_panel(
            out,
            theme,
            gfx::chrome::ChromeRect {
                x: tx,
                y: PICKER_Y,
                w: TOOLS_W,
                h: total_h,
            },
        );
        out.draw_text(
            "FEATURES / I/O / DEBUG",
            tx + 14.0,
            PICKER_Y + 18.0,
            9.2,
            palette.text_secondary,
        );
        let mut y = PICKER_Y + 26.0;
        for label in TOOLS_ITEMS {
            gfx::chrome::draw_menu_row(
                out,
                theme,
                gfx::chrome::ChromeRect {
                    x: tx,
                    y,
                    w: TOOLS_W,
                    h: TOOLS_ROW_H,
                },
                label,
                "",
                false,
            );
            y += TOOLS_ROW_H;
        }
    }
    if drop_active {
        desktop::draw_drop_overlay(
            out,
            desktop_theme,
            Some("APK installs · photo to Gallery · file to Downloads · link opens"),
        );
    }
}

pub(crate) enum ActivePresenter {
    #[cfg(target_os = "windows")]
    Gdi(gfx::GdiPresenter),
    Gpu(Box<gfx::GpuPresenter>),
}

impl ActivePresenter {
    fn new(
        window: std::sync::Arc<winit::window::Window>,
        width: u32,
        height: u32,
        use_gpu: bool,
    ) -> Result<Self, String> {
        #[cfg(target_os = "windows")]
        if !use_gpu {
            return gfx::GdiPresenter::new(window).map(ActivePresenter::Gdi);
        }
        let _ = use_gpu;
        gfx::GpuPresenter::new(window, width, height).map(|p| ActivePresenter::Gpu(Box::new(p)))
    }

    fn resize(&mut self, width: u32, height: u32) {
        match self {
            #[cfg(target_os = "windows")]
            ActivePresenter::Gdi(p) => p.resize(width, height),
            ActivePresenter::Gpu(p) => p.resize(width, height),
        }
    }

    fn present(&mut self, fb: &gfx::Framebuffer) -> Result<(), String> {
        match self {
            #[cfg(target_os = "windows")]
            ActivePresenter::Gdi(p) => p.present(fb),
            ActivePresenter::Gpu(p) => p.present(fb),
        }
    }
}

struct BootWindowApp {
    session: engine::DeviceSession<std::io::Stdout>,
    instance_dir: std::path::PathBuf,
    /// Root holding named device definitions; "New Simulator Window"
    /// clones the current hardware definition into a fresh device
    /// record here so parallel windows never share settings.
    devices_dir: std::path::PathBuf,
    presenter: Option<ActivePresenter>,
    use_gpu: bool,
    window: Option<std::sync::Arc<winit::window::Window>>,
    composed_buf: Option<gfx::Framebuffer>,
    cursor: Option<(f64, f64)>,
    drag_start: Option<(f32, f32)>,
    /// True while a live touch stream (down/move/up) is being
    /// delivered to the foreground app for the current press.
    live_touch: bool,
    press_at: Option<std::time::Instant>,
    modifiers: winit::keyboard::ModifiersState,
    show_bezel: bool,
    show_sidebar: bool,
    picker_open: bool,
    tools_open: bool,
    dirty: bool,
    zoom: f32,
    win_logical_w: u32,
    win_logical_h: u32,
    shot_counter: u32,
    last_inbox_poll: std::time::Instant,
    desktop_theme: desktop::DesktopTheme,
    zoom_preset: desktop::ZoomPreset,
    drop_overlay: desktop::DropOverlay,
    reduce_motion: bool,
    rotation_anim: Option<desktop::RotationAnimation>,
    /// Hardware preset chosen in the picker (or matched from the
    /// boot device name); drives bezel/corner/camera proportions.
    active_preset: Option<&'static device::DevicePreset>,
    sim_hits: Option<SimShellHit>,
    hover_header: Option<gfx::chrome::SimHeaderAction>,
    show_inspector: bool,
    inspector_tab: gfx::chrome::InspectorTab,
    log_filter: gfx::chrome::LogLevelFilter,
    inspector_hits: Option<(gfx::chrome::ChromeRect, [gfx::chrome::ChromeRect; 3], gfx::chrome::ChromeRect)>,
    inspector_ctrl_hits: Option<[gfx::chrome::ChromeRect; 11]>,
    always_on_top: bool,
    recording: bool,
    record_dir: Option<std::path::PathBuf>,
    record_seq: u32,
    live_logs: Vec<avd_backend::LiveLog>,
}

impl BootWindowApp {
    fn push_log(&mut self, level: char, tag: &str, message: impl Into<String>) {
        if self.live_logs.len() >= 120 {
            self.live_logs.remove(0);
        }
        self.live_logs.push(avd_backend::LiveLog {
            level,
            tag: tag.to_string(),
            time: engine::timeutil::LocalClock::now().hh_mm(),
            message: message.into(),
        });
    }
    fn layout(&self) -> SimulatorLayout {
        if self.desktop_theme == desktop::DesktopTheme::Light {
            let sb = if self.show_sidebar {
                gfx::chrome::SIM_SIDEBAR_W
            } else {
                0.0
            };
            let insp = if self.show_inspector {
                gfx::chrome::DEV_INSPECTOR_W
            } else {
                0.0
            };
            let mut chrome = gfx::chrome::compute_sim_canvas_chrome(
                (self.win_logical_w as f32 - insp).max(sb + 260.0),
                self.win_logical_h as f32,
                sb,
                self.session.width() as f32,
                self.session.height() as f32,
                self.show_bezel,
            );
            chrome.win_w = self.win_logical_w as f32;
            if self.show_bezel {
                if let Some(spec) = gfx::frames::frame_by_name(self.session.device_name())
                    .filter(|s| s.id != "pixel-9-pro")
                {
                    let canvas_w = (self.win_logical_w as f32 - sb - insp).max(200.0);
                    let cf = gfx::frames::layout_frame(
                        spec,
                        sb + 32.0,
                        gfx::chrome::SIM_HEADER_H + 14.0,
                        canvas_w - 64.0,
                        self.win_logical_h as f32 - gfx::chrome::SIM_HEADER_H - gfx::chrome::SIM_DOCK_AREA_H - 22.0,
                    );
                    chrome.bezel = gfx::chrome::ChromeRect { x: cf.bezel.x, y: cf.bezel.y, w: cf.bezel.w, h: cf.bezel.h };
                    chrome.screen = gfx::chrome::ChromeRect { x: cf.screen.x, y: cf.screen.y, w: cf.screen.w, h: cf.screen.h };
                    chrome.screen_radius = cf.inner_r;
                    chrome.bezel_radius = cf.outer_r;
                    chrome.bezel_thickness = cf.bezel_t;
                    chrome.punch_hole = None;
                }
            }
            if let Some(preset) = self.active_preset {
                apply_device_preset(&mut chrome, preset, self.session.width());
            }
            SimulatorLayout {
                chrome,
                dev_w: self.session.width(),
                preset: self.active_preset,
            }
        } else {
            compute_layout_fit(
                self.win_logical_w,
                self.win_logical_h,
                self.session.width(),
                self.session.height(),
                self.show_bezel,
                self.active_preset,
            )
        }
    }

    fn sync_window_size(&mut self) {
        let (nw, nh) = if self.desktop_theme == desktop::DesktopTheme::Light {
            let (base_w, h) = exact_window_for_device(
                self.session.width(),
                self.session.height(),
                self.show_sidebar,
            );
            let extra = if self.show_inspector {
                gfx::chrome::DEV_INSPECTOR_W as u32
            } else {
                0
            };
            (base_w + extra, h)
        } else {
            default_window_for_device(
                self.session.width(),
                self.session.height(),
                self.zoom,
                self.show_bezel,
            )
        };
        self.win_logical_w = nw;
        self.win_logical_h = nh;
        if let Some(win) = &self.window {
            let _ = win.request_inner_size(winit::dpi::LogicalSize::new(nw, nh));
            let dpr = win.scale_factor() as f32;
            self.session.set_render_scale(dpr.max(1.0));
            let phys = win.inner_size();
            if let Some(p) = &mut self.presenter {
                p.resize(phys.width, phys.height);
            }
        }
    }

    fn rotate(&mut self) {
        self.session.toggle_orientation();
        self.rotation_anim = Some(desktop::RotationAnimation::start(self.reduce_motion));
        self.sync_window_size();
        self.dirty = true;
    }

    fn cycle_zoom_preset(&mut self) {
        self.zoom_preset = self.zoom_preset.next();
        self.zoom = match self.zoom_preset.factor() {
            Some(f) => f,
            None => {
                if self.session.width() >= 600 {
                    0.52
                } else {
                    0.72
                }
            }
        };
        self.sync_window_size();
        self.session
            .show_toast(format!("Zoom {}", self.zoom_preset.label()));
        self.dirty = true;
    }

    /// Toggle only the guest appearance (the iOS Simulator's
    /// Features > Toggle Appearance; host window theme is separate).
    fn toggle_guest_theme(&mut self) {
        self.session.toggle_dark_mode();
        self.dirty = true;
    }

    /// Toggle only the host window/desk theme.
    fn toggle_host_theme(&mut self) {
        self.desktop_theme.toggle();
        self.dirty = true;
    }

    /// Copy the current guest screen to the host clipboard as an
    /// image (the iOS Simulator's Edit > Copy Screen).
    fn copy_screen_to_clipboard(&mut self) {
        let copied = match self.session.draw_frame() {
            Ok(fb) => {
                let (w, h, pixels) = (fb.width, fb.height, fb.pixels.clone());
                clipboard::write_image_argb(w, h, &pixels)
            }
            Err(_) => false,
        };
        self.session.show_toast(if copied {
            "Screen copied"
        } else {
            "Copy Screen failed"
        });
        self.dirty = true;
    }

    fn take_screenshot(&mut self) {
        let dir = self.instance_dir.join("screenshots");
        let _ = std::fs::create_dir_all(&dir);
        self.shot_counter += 1;
        let path = dir.join(format!("shot-{}.png", self.shot_counter));
        if let Ok(png) = self.session.screenshot_png() {
            if std::fs::write(&path, png).is_ok() {
                println!("screenshot saved: {}", path.display());
                self.session
                    .show_toast(format!("Saved shot-{}.png", self.shot_counter));
            }
        }
        // Framed variant: the whole simulator window incl. bezel/desktop.
        if let Some(fb) = &self.composed_buf {
            if let Ok(png) = fb.encode_png() {
                let framed = dir.join(format!("shot-{}-framed.png", self.shot_counter));
                let _ = std::fs::write(&framed, png);
            }
        }
    }
}

fn run_window(
    session: engine::DeviceSession<std::io::Stdout>,
    instance_dir: std::path::PathBuf,
    devices_dir: std::path::PathBuf,
    use_gpu: bool,
) -> Result<(), String> {
    use winit::event::{ElementState, Event, MouseButton, WindowEvent};
    use winit::event_loop::{ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};

    let active_preset = device::DevicePreset::by_name(session.device_name());
    let init_zoom = match active_preset {
        Some(preset) => preset_zoom(preset),
        None if session.width() >= 600 => 0.52,
        None => 0.72,
    };
    let (init_w, init_h) = exact_window_for_device(session.width(), session.height(), true);
    let mut state = BootWindowApp {
        session,
        instance_dir,
        devices_dir,
        presenter: None,
        use_gpu,
        window: None,
        composed_buf: None,
        cursor: None,
        drag_start: None,
        live_touch: false,
        press_at: None,
        modifiers: winit::keyboard::ModifiersState::empty(),
        show_bezel: true,
        show_sidebar: true,
        picker_open: false,
        tools_open: false,
        dirty: true,
        zoom: init_zoom,
        win_logical_w: init_w,
        win_logical_h: init_h,
        shot_counter: 0,
        last_inbox_poll: std::time::Instant::now(),
        desktop_theme: desktop::DesktopTheme::Light,
        zoom_preset: desktop::ZoomPreset::Fit,
        drop_overlay: desktop::DropOverlay::new(),
        reduce_motion: std::env::var_os("NYAWIT_REDUCE_MOTION").is_some(),
        rotation_anim: None,
        active_preset,
        sim_hits: None,
        hover_header: None,
        show_inspector: false,
        inspector_tab: gfx::chrome::InspectorTab::Logcat,
        log_filter: gfx::chrome::LogLevelFilter::All,
        inspector_hits: None,
        inspector_ctrl_hits: None,
        always_on_top: false,
        recording: false,
        record_dir: None,
        record_seq: 0,
        live_logs: vec![
            avd_backend::LiveLog { level: 'I', tag: "ActivityTaskManager".into(), time: "init".into(), message: "NyawitDroid Simulator ready".into() },
            avd_backend::LiveLog { level: 'I', tag: "ADB".into(), time: "init".into(), message: "emulator-5554 · Terhubung".into() },
        ],
    };

    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    event_loop
        .run(move |event, elwt| {
            let make_window = |state: &mut BootWindowApp| {
                if state.window.is_some() {
                    return;
                }
                let lay = state.layout();
                let title = format!(
                    "NyawitDroid Simulator — {} (API {})",
                    state.session.device_name(),
                    state.session.api_level()
                );
                let attrs = winit::window::WindowBuilder::new()
                    .with_title(title)
                    .with_inner_size(winit::dpi::LogicalSize::new(lay.win_w(), lay.win_h()));
                match attrs.build(elwt) {
                    Ok(window) => {
                        let window = std::sync::Arc::new(window);
                        let dpr = window.scale_factor() as f32;
                        state.session.set_render_scale(dpr.max(1.0));
                        let phys = window.inner_size();
                        state.presenter = match ActivePresenter::new(
                            window.clone(),
                            phys.width,
                            phys.height,
                            state.use_gpu,
                        ) {
                            Ok(p) => Some(p),
                            Err(e) => {
                                eprintln!("Presenter unavailable: {e}");
                                None
                            }
                        };
                        state.window = Some(window);
                        if let Some(w) = &state.window {
                            center_window_on_primary(w);
                        }
                    }
                    Err(e) => {
                        eprintln!("failed to create window: {e}");
                        elwt.exit();
                    }
                }
            };

            match event {
                Event::Resumed => make_window(&mut state),
                Event::WindowEvent { event, .. } => {
                    make_window(&mut state);
                    match event {
                        WindowEvent::CloseRequested => elwt.exit(),
                        WindowEvent::Resized(size) => {
                            if let Some(win) = &state.window {
                                let dpr = win.scale_factor().max(1.0);
                                state.win_logical_w =
                                    (size.width as f64 / dpr).round().max(400.0) as u32;
                                state.win_logical_h =
                                    (size.height as f64 / dpr).round().max(320.0) as u32;
                            }
                            if let Some(p) = &mut state.presenter {
                                p.resize(size.width, size.height);
                            }
                            state.dirty = true;
                        }
                        WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                            state
                                .session
                                .set_render_scale((scale_factor as f32).max(1.0));
                            state.dirty = true;
                        }
                        WindowEvent::ModifiersChanged(mods) => {
                            state.modifiers = mods.state();
                        }
                        WindowEvent::MouseWheel { delta, .. } => {
                            let dy = match delta {
                                winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                                winit::event::MouseScrollDelta::PixelDelta(pos) => {
                                    (pos.y / 24.0) as f32
                                }
                            };
                            if state.modifiers.alt_key() {
                                state.session.pinch(dy * 0.15);
                            } else {
                                state.session.scroll(dy);
                            }
                            state.dirty = true;
                        }
                        WindowEvent::HoveredFile(_) => {
                            if state.drop_overlay.on_hover() {
                                state.dirty = true;
                            }
                        }
                        WindowEvent::HoveredFileCancelled => {
                            if state.drop_overlay.on_leave() {
                                state.dirty = true;
                            }
                        }
                        WindowEvent::DroppedFile(path) => {
                            state.drop_overlay.on_drop();
                            match drop_import::classify(&path) {
                                drop_import::DropKind::Apk => {
                                    match engine::install_apk(&state.instance_dir, &path) {
                                        Ok(info) => {
                                            if let Ok(bytes) = std::fs::read(&path) {
                                                let pkg = info.package.clone();
                                                state.session.add_installed(engine::InstalledApp {
                                                    info,
                                                    apk_bytes: bytes.clone(),
                                                });
                                                let _ = state.session.launch_apk(bytes);
                                                state
                                                    .session
                                                    .show_toast(format!("Installed {pkg}"));
                                                println!("installed via drop: {pkg}");
                                            }
                                        }
                                        Err(e) => {
                                            eprintln!("drop install failed: {e}");
                                            state.session.show_toast("Invalid APK");
                                        }
                                    }
                                }
                                drop_import::DropKind::Image => {
                                    match drop_import::import_image(&state.instance_dir, &path) {
                                        Ok(_) => {
                                            state.session.open_gallery();
                                            state.session.show_toast("Imported photo");
                                        }
                                        Err(e) => state.session.show_toast(e),
                                    }
                                }
                                drop_import::DropKind::Text => {
                                    if let Ok(content) = std::fs::read_to_string(&path) {
                                        let id = state.session.apps.notes_next_id;
                                        state.session.apps.notes_next_id += 1;
                                        let title = path
                                            .file_name()
                                            .map(|n| n.to_string_lossy().into_owned())
                                            .unwrap_or_else(|| "Dropped Note".into());
                                        state.session.apps.notes.insert(
                                            0,
                                            engine::app_state::NoteItem {
                                                id,
                                                title,
                                                body: content,
                                                pinned: false,
                                            },
                                        );
                                        state.session.save_state();
                                        state.session.open_notes();
                                        state.session.show_toast("Imported note");
                                    }
                                }
                                drop_import::DropKind::Gpx => {
                                    if let Ok(text) = std::fs::read_to_string(&path) {
                                        if let Some((lat, lon)) = parse_gpx_first_point(&text) {
                                            state.session.sensors.gps_lat = lat;
                                            state.session.sensors.gps_lon = lon;
                                            state.session.sensors.gps_label = "GPX".to_owned();
                                            state.session.save_state();
                                            state
                                                .session
                                                .show_toast(format!("GPS {lat:.3}, {lon:.3}"));
                                        }
                                    }
                                }
                                drop_import::DropKind::Link => {
                                    match drop_import::parse_link_file(&path) {
                                        Ok(url) => {
                                            state.session.open_url(&url);
                                            state.session.show_toast("Opened link");
                                        }
                                        Err(e) => state.session.show_toast(e),
                                    }
                                }
                                drop_import::DropKind::GenericFile => {
                                    match drop_import::import_generic(&state.instance_dir, &path) {
                                        Ok(saved) => {
                                            let name = saved
                                                .file_name()
                                                .map(|n| n.to_string_lossy().into_owned())
                                                .unwrap_or_default();
                                            state.session.open_files();
                                            state
                                                .session
                                                .show_toast(format!("Saved to Downloads: {name}"));
                                        }
                                        Err(e) => state.session.show_toast(e),
                                    }
                                }
                            }
                            state.dirty = true;
                        }
                        WindowEvent::CursorMoved { position, .. } => {
                            state.cursor = Some((position.x, position.y));
                            if let Some(win) = state.window.as_ref() {
                                let lay = state.layout();
                                let inner = win.inner_size();
                                let (wx, wy) = window_point(
                                    (position.x, position.y),
                                    inner.width,
                                    inner.height,
                                    &lay,
                                );
                                if state.live_touch {
                                    // Live drag: stream every move to
                                    // the foreground app as it happens.
                                    let (gx, gy) = guest_point(
                                        &lay,
                                        wx,
                                        wy,
                                        state.session.width(),
                                        state.session.height(),
                                    );
                                    if let Err(e) = state.session.touch_move(gx, gy) {
                                        eprintln!("touch_move failed: {e}");
                                    }
                                    state.dirty = true;
                                } else if let Some((x0, _y0)) = state.drag_start {
                                    let (x1, _y1) = guest_point(
                                        &lay,
                                        wx,
                                        wy,
                                        state.session.width(),
                                        state.session.height(),
                                    );
                                    let w = state.session.width() as f32;
                                    if x0 < 28.0 && x1 - x0 > 10.0 {
                                        state.session.set_back_peek((x1 - x0) / 90.0, true);
                                        state.dirty = true;
                                    } else if x0 > w - 28.0 && x0 - x1 > 10.0 {
                                        state.session.set_back_peek((x0 - x1) / 90.0, false);
                                        state.dirty = true;
                                    }
                                } else if wy < gfx::chrome::TOOLBAR_H as f64 {
                                    // Toolbar hover highlight.
                                    state.dirty = true;
                                }
                            }
                        }
                        WindowEvent::CursorLeft { .. } => {
                            state.cursor = None;
                            if state.live_touch {
                                if let Err(e) = state.session.touch_cancel() {
                                    eprintln!("touch_cancel failed: {e}");
                                }
                                state.live_touch = false;
                                state.drag_start = None;
                                state.press_at = None;
                                state.session.set_back_peek(0.0, false);
                                state.dirty = true;
                            }
                        }
                        WindowEvent::MouseInput {
                            state: ElementState::Pressed,
                            button: MouseButton::Left,
                            ..
                        } => {
                            if let (Some((cx, cy)), Some(win)) =
                                (state.cursor, state.window.clone())
                            {
                                let lay = state.layout();
                                let inner = win.inner_size();
                                let (wx, wy) =
                                    window_point((cx, cy), inner.width, inner.height, &lay);

                                if state.show_inspector && state.desktop_theme == desktop::DesktopTheme::Light {
                                    let (fx, fy) = (wx as f32, wy as f32);
                                    if state.inspector_tab == gfx::chrome::InspectorTab::Controls {
                                        if let Some(ctrls) = state.inspector_ctrl_hits {
                                            for (i, r) in ctrls.iter().enumerate() {
                                                if r.contains(fx, fy) {
                                                    match i {
                                                        0 => {
                                                            state.toggle_guest_theme();
                                                            state.push_log('D', "Theme", "Toggled guest dark/light");
                                                        }
                                                        1 => {
                                                            let next = state.session.sensors.battery_pct.saturating_sub(10);
                                                            state.session.set_battery_pct(next);
                                                            state.push_log('I', "Battery", format!("Level {next}%"));
                                                        }
                                                        2 => {
                                                            let next = (state.session.sensors.battery_pct + 10).min(100);
                                                            state.session.set_battery_pct(next);
                                                            state.push_log('I', "Battery", format!("Level {next}%"));
                                                        }
                                                        3 => {
                                                            state.session.cycle_network();
                                                            state.push_log('I', "Network", "Cycled network mode");
                                                        }
                                                        4 => {
                                                            state.session.cycle_gps_preset();
                                                            state.push_log('I', "GPS", state.session.sensors.gps_label.clone());
                                                        }
                                                        5 => {
                                                            let cur = state.session.sensors.animator_duration_scale;
                                                            let next = if (cur - 1.0).abs() < 0.05 { 0.2 } else if cur > 0.05 && cur < 0.5 { 0.0 } else if cur <= 0.05 { 2.0 } else { 1.0 };
                                                            state.session.sensors.animator_duration_scale = next;
                                                            state.session.sensors.transition_anim_scale = next;
                                                            state.session.sensors.window_anim_scale = next;
                                                            state.push_log('I', "Anim", format!("Scale {next:.1}x"));
                                                        }
                                                        6 => {
                                                            state.rotate();
                                                            state.push_log('I', "Display", "Rotated screen");
                                                        }
                                                        7 => {
                                                            state.session.sensors.override_time = Some("09:41".to_owned());
                                                            state.session.sensors.battery_pct = 100;
                                                            state.session.sensors.battery_charging = false;
                                                            state.session.sensors.network = engine::sensors::NetworkMode::Wifi;
                                                            state.session.save_state();
                                                            state.session.show_toast("Status bar 09:41");
                                                            state.push_log('I', "StatusBar", "Clean override 09:41 · 100%");
                                                        }
                                                        8 => {
                                                            state.always_on_top = !state.always_on_top;
                                                            if let Some(w) = &state.window {
                                                                w.set_window_level(if state.always_on_top {
                                                                    winit::window::WindowLevel::AlwaysOnTop
                                                                } else {
                                                                    winit::window::WindowLevel::Normal
                                                                });
                                                            }
                                                            state.push_log('I', "Window", if state.always_on_top { "Always on Top ON" } else { "Always on Top OFF" });
                                                        }
                                                        9 => {
                                                            state.session.push_notification("NyawitDroid", "Test Notification", "Simulasi push notif langsung!");
                                                            state.push_log('I', "Notif", "Sent test push notification");
                                                        }
                                                        _ => {
                                                            let snap_name = format!("quick-{}", state.shot_counter + 1);
                                                            let _ = snapshot::save(&state.instance_dir, &snap_name);
                                                            state.session.show_toast(format!("Snapshot {snap_name}"));
                                                            state.push_log('I', "Snapshot", format!("Saved {snap_name}"));
                                                        }
                                                    }
                                                    state.dirty = true;
                                                    return;
                                                }
                                            }
                                        }
                                    }
                                    if let Some((close_r, tabs, clear_r)) = state.inspector_hits {
                                        let (fx, fy) = (wx as f32, wy as f32);
                                        if close_r.contains(fx, fy) {
                                            state.show_inspector = false;
                                            state.sync_window_size();
                                            state.dirty = true;
                                            return;
                                        }
                                        let panel_x = (lay.chrome.win_w - gfx::chrome::DEV_INSPECTOR_W).max(0.0);
                                        if state.inspector_tab == gfx::chrome::InspectorTab::Logcat
                                            && gfx::chrome::inspector_filter_rect(panel_x).contains(fx, fy)
                                        {
                                            state.log_filter = state.log_filter.next();
                                            state.dirty = true;
                                            return;
                                        }
                                        if clear_r.contains(fx, fy) && state.inspector_tab == gfx::chrome::InspectorTab::Logcat {
                                            state.live_logs.clear();
                                            state.dirty = true;
                                            return;
                                        }
                                        for (i, r) in tabs.iter().enumerate() {
                                            if r.contains(fx, fy) {
                                                state.inspector_tab = match i {
                                                    0 => gfx::chrome::InspectorTab::Logcat,
                                                    1 => gfx::chrome::InspectorTab::Controls,
                                                    _ => gfx::chrome::InspectorTab::Info,
                                                };
                                                state.dirty = true;
                                                return;
                                            }
                                        }
                                    }
                                }

                                if state.desktop_theme == desktop::DesktopTheme::Light
                                    && !state.picker_open
                                    && !state.tools_open
                                {
                                    if let Some(hits) = state.sim_hits.clone() {
                                        let (fx, fy) = (wx as f32, wy as f32);
                                        if hits.sidebar_toggle.contains(fx, fy) {
                                            state.show_sidebar = !state.show_sidebar;
                                            state.sync_window_size();
                                            state.dirty = true;
                                            return;
                                        }
                                        if hits.sidebar_add.contains(fx, fy) {
                                            state.picker_open = true;
                                            state.tools_open = false;
                                            state.dirty = true;
                                            return;
                                        }
                                        if hits.title_zone.contains(fx, fy) {
                                            state.picker_open = true;
                                            state.tools_open = false;
                                            state.dirty = true;
                                            return;
                                        }
                                        for (idx, row) in &hits.sidebar_rows {
                                            if row.contains(fx, fy) {
                                                if let Some(preset) = DEVICE_PRESETS.get(*idx) {
                                                    let api = state.session.api_level();
                                                    state.active_preset = Some(preset);
                                                    state.session.set_device_info(preset.name, api);
                                                    state.session.set_size(preset.width, preset.height);
                                                    state.zoom = preset_zoom(preset);
                                                    state.sync_window_size();
                                                    state.session.show_toast(format!("{} aktif", preset.name));
                                                    state.dirty = true;
                                                }
                                                return;
                                            }
                                        }
                                        for (act, r) in &hits.header_buttons {
                                            if r.contains(fx, fy) {
                                                use gfx::chrome::SimHeaderAction::*;
                                                match act {
                                                    Keyboard => state.session.show_toast("Keyboard host aktif"),
                                                    Touch => state.session.show_toast("Mode sentuh aktif"),
                                                    ZoomOut => state.zoom_preset = desktop::ZoomPreset::SeventyFive,
                                                    ZoomFit => state.zoom_preset = desktop::ZoomPreset::Fit,
                                                    ZoomActual => state.zoom_preset = desktop::ZoomPreset::Hundred,
                                                    ZoomIn => state.zoom_preset = desktop::ZoomPreset::Hundred,
                                                    Bezel => {
                                                        state.show_bezel = !state.show_bezel;
                                                        state.sync_window_size();
                                                    }
                                                    Features => {
                                                        state.tools_open = !state.tools_open;
                                                        state.picker_open = false;
                                                    }
                                                    Theme => {
                                                        state.toggle_guest_theme();
                                                        state.push_log('D', "Theme", "Toggled guest dark/light mode");
                                                    }
                                                    Screenshot => {
                                                        state.show_inspector = !state.show_inspector;
                                                        state.sync_window_size();
                                                        state.push_log('I', "Inspector", if state.show_inspector { "Opened developer inspector" } else { "Closed developer inspector" });
                                                    }
                                                    Info => {
                                                        state.show_inspector = true;
                                                        state.inspector_tab = gfx::chrome::InspectorTab::Info;
                                                        state.sync_window_size();
                                                    }
                                                }
                                                state.dirty = true;
                                                return;
                                            }
                                        }
                                        for (i, r) in hits.dock_buttons.iter().enumerate() {
                                            if r.contains(fx, fy) {
                                                match i {
                                                    0 => { let _ = state.session.press_back(); }
                                                    1 => state.session.press_home(),
                                                    2 => state.session.show_recents(),
                                                    3 => state.take_screenshot(),
                                                    4 => {
                                                        state.recording = !state.recording;
                                                        if state.recording {
                                                            let dir = state.instance_dir.join("screenshots").join("rec-latest");
                                                            let _ = std::fs::create_dir_all(&dir);
                                                            state.record_dir = Some(dir);
                                                            state.record_seq = 0;
                                                            state.session.show_toast("Merekam layar...");
                                                            state.push_log('I', "Recorder", "Started frame recording");
                                                        } else {
                                                            let saved = state.record_seq;
                                                            state.record_dir = None;
                                                            state.session.show_toast(format!("Rekaman selesai ({saved} frame)"));
                                                            state.push_log('I', "Recorder", format!("Stopped ({saved} frames saved)"));
                                                        }
                                                    }
                                                    _ => state.rotate(),
                                                }
                                                state.dirty = true;
                                                return;
                                            }
                                        }
                                    }
                                }

                                if state.tools_open {
                                    let tx = TOOLS_X.min(lay.chrome.win_w - TOOLS_W - 8.0).max(8.0);
                                    let ty0 = PICKER_Y + 26.0;
                                    let ty1 = ty0 + TOOLS_ITEMS.len() as f32 * TOOLS_ROW_H;
                                    if wx >= tx as f64
                                        && wx <= (tx + TOOLS_W) as f64
                                        && wy >= ty0 as f64
                                        && wy < ty1 as f64
                                    {
                                        let idx = ((wy - ty0 as f64) / TOOLS_ROW_H as f64) as usize;
                                        match idx {
                                            0 => {
                                                let next =
                                                    if state.session.sensors.battery_pct <= 20 {
                                                        100
                                                    } else {
                                                        state.session.sensors.battery_pct - 20
                                                    };
                                                state.session.set_battery_pct(next);
                                            }
                                            1 => state.session.toggle_charging(),
                                            2 => state.session.cycle_network(),
                                            3 => state.session.cycle_gps_preset(),
                                            4 => state.session.trigger_bio(true),
                                            5 => state.session.trigger_bio(false),
                                            6 => state.session.push_notification(
                                                "CLI",
                                                "Test Notification",
                                                "Hello from Features panel!",
                                            ),
                                            7 => state.session.shake(),
                                            8 => state.session.toggle_nav_mode(),
                                            9 => state.session.cycle_wallpaper(),
                                            10 => {
                                                state.session.sensors.show_fps_hud =
                                                    !state.session.sensors.show_fps_hud;
                                                state.session.save_state();
                                            }
                                            11 => {
                                                let next = !state.session.sensors.slow_animations;
                                                state.session.sensors.slow_animations = next;
                                                state.session.sensors.layout_bounds = next;
                                                state.session.save_state();
                                            }
                                            12 => {
                                                // Clone this window's hardware
                                                // definition into a fresh named
                                                // device (own empty settings), so
                                                // simulators run side by side
                                                // without sharing state.
                                                let src_name =
                                                    state.session.device_name().to_owned();
                                                let api = state.session.api_level();
                                                let (w, h) = (
                                                    state.session.width(),
                                                    state.session.height(),
                                                );
                                                match spawn_new_device_window(
                                                    &state.devices_dir,
                                                    &src_name,
                                                    api,
                                                    w,
                                                    h,
                                                ) {
                                                    Ok(name) => state
                                                        .session
                                                        .show_toast(format!(
                                                            "New simulator: {name}"
                                                        )),
                                                    Err(e) => state
                                                        .session
                                                        .show_toast(format!(
                                                            "New simulator failed: {e}"
                                                        )),
                                                }
                                            }
                                            13 => {
                                                // Clean status bar for screenshots.
                                                state.session.sensors.override_time =
                                                    Some("09:41".to_owned());
                                                state.session.sensors.battery_pct = 100;
                                                state.session.sensors.battery_charging = false;
                                                state.session.sensors.network =
                                                    engine::sensors::NetworkMode::Wifi;
                                                state.session.save_state();
                                                state.session.show_toast("Status bar clean");
                                            }
                                            14 => {
                                                state.reduce_motion = !state.reduce_motion;
                                                state.session.show_toast(if state.reduce_motion {
                                                    "Reduce motion on"
                                                } else {
                                                    "Reduce motion off"
                                                });
                                            }
                                            15 => state.toggle_guest_theme(),
                                            16 => state.toggle_host_theme(),
                                            17 => state.copy_screen_to_clipboard(),
                                            _ => {}
                                        }
                                    }
                                    state.tools_open = false;
                                    state.dirty = true;
                                } else if state.picker_open {
                                    let py_dev = PICKER_Y + 26.0;
                                    let py_sdk =
                                        py_dev + DEVICE_PRESETS.len() as f32 * PICKER_ROW_H + 26.0;
                                    if wx >= PICKER_X as f64 && wx <= (PICKER_X + PICKER_W) as f64 {
                                        if wy >= py_dev as f64
                                            && wy
                                                < (py_dev
                                                    + DEVICE_PRESETS.len() as f32 * PICKER_ROW_H)
                                                    as f64
                                        {
                                            let idx = ((wy - py_dev as f64) / PICKER_ROW_H as f64)
                                                as usize;
                                            if let Some(preset) = DEVICE_PRESETS.get(idx).copied() {
                                                let api = state.session.api_level();
                                                state.active_preset =
                                                    device::DevicePreset::by_name(preset.name);
                                                state.session.set_device_info(preset.name, api);
                                                state.session.set_size(preset.width, preset.height);
                                                state.zoom = preset_zoom(&preset);
                                                state.sync_window_size();
                                                state.session.show_toast(format!(
                                                    "{} ({}×{}, {} dpi)",
                                                    preset.name,
                                                    preset.width,
                                                    preset.height,
                                                    preset.dpi
                                                ));
                                            }
                                        } else if wy >= py_sdk as f64
                                            && wy
                                                < (py_sdk + SDK_PRESETS.len() as f32 * PICKER_ROW_H)
                                                    as f64
                                        {
                                            let idx = ((wy - py_sdk as f64) / PICKER_ROW_H as f64)
                                                as usize;
                                            if let Some(&(api, rel)) = SDK_PRESETS.get(idx) {
                                                let name = state.session.device_name().to_owned();
                                                state.session.set_device_info(name, api);
                                                state
                                                    .session
                                                    .show_toast(format!("API {api} ({rel})"));
                                            }
                                        }
                                    }
                                    state.picker_open = false;
                                    state.dirty = true;
                                } else if wy < gfx::chrome::TOOLBAR_H as f64 {
                                    if wx < PICKER_ZONE_W {
                                        state.picker_open = true;
                                        state.tools_open = false;
                                    } else if wx < PICKER_ZONE_W + TOOLS_ZONE_W {
                                        state.tools_open = !state.tools_open;
                                        state.picker_open = false;
                                    } else if let Some(action) =
                                        lay.chrome.toolbar_hit(wx as f32, wy as f32)
                                    {
                                        use gfx::chrome::ToolbarAction;
                                        match action {
                                            ToolbarAction::Home => state.session.press_home(),
                                            ToolbarAction::Rotate => state.rotate(),
                                            ToolbarAction::Zoom => state.cycle_zoom_preset(),
                                            ToolbarAction::Theme => state.toggle_guest_theme(),
                                            ToolbarAction::Bezel => {
                                                state.show_bezel = !state.show_bezel;
                                                state.sync_window_size();
                                            }
                                            ToolbarAction::Screenshot => state.take_screenshot(),
                                        }
                                    }
                                    state.dirty = true;
                                } else if let Some(side) =
                                    lay.chrome.side_rail_hit(wx as f32, wy as f32)
                                {
                                    use gfx::chrome::SideAction;
                                    match side {
                                        SideAction::Power => state.session.toggle_power_lock(),
                                        SideAction::VolumeUp => state.session.volume_up(),
                                        SideAction::VolumeDown => state.session.volume_down(),
                                        SideAction::Rotate => state.rotate(),
                                        SideAction::Screenshot => state.take_screenshot(),
                                        SideAction::Back => {
                                            let _ = state.session.press_back();
                                        }
                                        SideAction::Home => state.session.press_home(),
                                        SideAction::Recents => state.session.show_recents(),
                                    }
                                    state.dirty = true;
                                    return;
                                } else {
                                    // Clickable hardware buttons on the
                                    // single bezel ring (volume left,
                                    // power right), matching draw_bezel.
                                    let bezel = lay.chrome.bezel;
                                    let (bx, by, bw, bh) = (
                                        bezel.x as f64,
                                        bezel.y as f64,
                                        bezel.w as f64,
                                        bezel.h as f64,
                                    );
                                    // Clickable hardware buttons on the right bezel edge
                                    // matching real Pixel hardware (Power top, Volume below).
                                    if state.show_bezel
                                        && wx >= bx + bw - 4.0
                                        && wx <= bx + bw + 10.0
                                    {
                                        if wy >= by + bh * 0.19 && wy <= by + bh * 0.27 {
                                            state.session.toggle_power_lock();
                                            state.dirty = true;
                                            return;
                                        }
                                        if wy >= by + bh * 0.28 && wy <= by + bh * 0.345 {
                                            state.session.volume_up();
                                            state.dirty = true;
                                            return;
                                        }
                                        if wy > by + bh * 0.345 && wy <= by + bh * 0.415 {
                                            state.session.volume_down();
                                            state.dirty = true;
                                            return;
                                        }
                                    }

                                    // Press inside the guest screen:
                                    // track it for tap/swipe/long-press
                                    // on shell surfaces, and start a
                                    // live touch stream when an app is
                                    // foreground (except shell-gesture
                                    // zones, which keep their gesture).
                                    if lay.chrome.screen.contains(wx as f32, wy as f32) {
                                        let (sx, sy) = guest_point(
                                            &lay,
                                            wx,
                                            wy,
                                            state.session.width(),
                                            state.session.height(),
                                        );
                                        state.drag_start = Some((sx, sy));
                                        state.press_at = Some(std::time::Instant::now());
                                        let shell_gesture = starts_shell_gesture(
                                            sx,
                                            sy,
                                            state.session.width() as f32,
                                            state.session.height() as f32,
                                            state.modifiers.alt_key(),
                                        );
                                        if !shell_gesture {
                                            match state.session.touch_down(sx, sy) {
                                                Ok(_) => {
                                                    state.live_touch =
                                                        state.session.is_touch_active();
                                                }
                                                Err(e) => {
                                                    eprintln!("touch_down failed: {e}");
                                                    state.live_touch = false;
                                                }
                                            }
                                        }
                                        state.dirty = true;
                                    }
                                }
                            }
                        }
                        WindowEvent::MouseInput {
                            state: ElementState::Released,
                            button: MouseButton::Left,
                            ..
                        } => {
                            if let (Some((x0, y0)), Some((cx, cy)), Some(win)) =
                                (state.drag_start.take(), state.cursor, state.window.clone())
                            {
                                let lay = state.layout();
                                let inner = win.inner_size();
                                let (wx, wy) =
                                    window_point((cx, cy), inner.width, inner.height, &lay);
                                let (x1, y1) = guest_point(
                                    &lay,
                                    wx,
                                    wy,
                                    state.session.width(),
                                    state.session.height(),
                                );
                                let dist = (x1 - x0).hypot(y1 - y0);
                                let held_ms =
                                    state.press_at.take().map_or(0, |t| t.elapsed().as_millis());
                                let prev_w = state.session.width();
                                let prev_h = state.session.height();
                                if state.live_touch {
                                    // The app already received down +
                                    // every move live; finish the
                                    // stream instead of synthesizing a
                                    // tap/swipe/long-press after it.
                                    state.live_touch = false;
                                    if let Err(e) = state.session.touch_up(x1, y1) {
                                        eprintln!("touch_up failed: {e}");
                                    }
                                } else if state.modifiers.alt_key() && dist >= 10.0 {
                                    state.session.pinch((y0 - y1) * 0.01);
                                } else if dist >= 28.0 {
                                    if let Err(e) = state.session.swipe(x0, y0, x1, y1) {
                                        eprintln!("swipe failed: {e}");
                                    }
                                } else if held_ms >= 420 {
                                    state.session.long_press(x1, y1);
                                } else if let Err(e) = state.session.tap(x1, y1) {
                                    eprintln!("tap failed: {e}");
                                }
                                state.session.set_back_peek(0.0, false);
                                if let Some(n) = state.session.take_camera_shutter_saved() {
                                    let dir = state.instance_dir.join("screenshots");
                                    let _ = std::fs::create_dir_all(&dir);
                                    if let Ok(png) = state.session.capture_photo_png() {
                                        let _ =
                                            std::fs::write(dir.join(format!("photo-{n}.png")), png);
                                    }
                                }
                                if state.session.width() != prev_w
                                    || state.session.height() != prev_h
                                {
                                    state.sync_window_size();
                                }
                                state.dirty = true;
                            }
                        }
                        WindowEvent::KeyboardInput { event, .. }
                            if event.state == ElementState::Pressed =>
                        {
                            let ctrl = state.modifiers.control_key();
                            if ctrl {
                                if let PhysicalKey::Code(code) = event.physical_key {
                                    match code {
                                        KeyCode::KeyV => {
                                            if let Some(png) = clipboard::read_image_png() {
                                                let dir = state.instance_dir.join("screenshots");
                                                let _ = std::fs::create_dir_all(&dir);
                                                state.shot_counter += 1;
                                                let path = dir.join(format!(
                                                    "clipboard-{}.png",
                                                    state.shot_counter
                                                ));
                                                if std::fs::write(&path, png).is_ok() {
                                                    state.session.open_gallery();
                                                    state
                                                        .session
                                                        .show_toast("Pasted image to Gallery");
                                                }
                                            } else if let Some(txt) = clipboard::read_text() {
                                                state.session.paste_clipboard(&txt);
                                            }
                                            state.dirty = true;
                                            return;
                                        }
                                        KeyCode::KeyC => {
                                            if state.modifiers.shift_key() {
                                                if let Ok(png) = state.session.screenshot_png() {
                                                    if clipboard::write_image_png(&png) {
                                                        state.session.show_toast(
                                                            "Screenshot copied as image",
                                                        );
                                                    }
                                                }
                                                state.dirty = true;
                                                return;
                                            }
                                            let txt = state.session.copy_clipboard();
                                            clipboard::write_text(&txt);
                                            state.session.show_toast("Copied");
                                            state.dirty = true;
                                            return;
                                        }
                                        KeyCode::KeyZ => {
                                            state.session.shake();
                                            state.dirty = true;
                                            return;
                                        }
                                        KeyCode::KeyS => {
                                            state.take_screenshot();
                                            state.dirty = true;
                                            return;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            if let PhysicalKey::Code(code) = event.physical_key {
                                match code {
                                    KeyCode::Backspace => state.session.backspace(),
                                    KeyCode::Enter => state.session.submit_enter(),
                                    KeyCode::Tab => state.session.show_recents(),
                                    KeyCode::F11 => {
                                        if let Some(win) = &state.window {
                                            if win.fullscreen().is_some() {
                                                win.set_fullscreen(None);
                                            } else {
                                                win.set_fullscreen(Some(
                                                    winit::window::Fullscreen::Borderless(None),
                                                ));
                                            }
                                        }
                                    }
                                    KeyCode::Escape => {
                                        if state.picker_open || state.tools_open {
                                            state.picker_open = false;
                                            state.tools_open = false;
                                        } else if let Err(e) = state.session.press_back() {
                                            eprintln!("back failed: {e}");
                                        }
                                    }
                                    KeyCode::KeyH
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none()
                                            && !state.session.apps.browser_editing =>
                                    {
                                        state.session.press_home()
                                    }
                                    KeyCode::Home => state.session.press_home(),
                                    KeyCode::KeyL
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none() =>
                                    {
                                        state.session.toggle_power_lock()
                                    }
                                    KeyCode::ArrowUp => state.session.volume_up(),
                                    KeyCode::ArrowDown => state.session.volume_down(),
                                    // Ctrl+Left/Right rotate, mirroring the
                                    // iOS Simulator's Cmd+Left/Right.
                                    KeyCode::ArrowLeft | KeyCode::ArrowRight
                                        if state.modifiers.control_key() =>
                                    {
                                        state.rotate()
                                    }
                                    KeyCode::ArrowLeft | KeyCode::ArrowRight => {}
                                    KeyCode::KeyR
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none() =>
                                    {
                                        state.rotate();
                                    }
                                    KeyCode::KeyD
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none() =>
                                    {
                                        state.toggle_guest_theme()
                                    }
                                    KeyCode::KeyB
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none() =>
                                    {
                                        state.show_bezel = !state.show_bezel;
                                        state.sync_window_size();
                                    }
                                    KeyCode::KeyS
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none() =>
                                    {
                                        state.take_screenshot()
                                    }
                                    KeyCode::Equal | KeyCode::NumpadAdd => {
                                        state.zoom = (state.zoom + 0.1).clamp(0.35, 1.5);
                                        state.sync_window_size();
                                        state.session.show_toast(format!(
                                            "{}%",
                                            (state.zoom * 100.0).round()
                                        ));
                                    }
                                    KeyCode::Minus | KeyCode::NumpadSubtract => {
                                        state.zoom = (state.zoom - 0.1).clamp(0.35, 1.5);
                                        state.sync_window_size();
                                        state.session.show_toast(format!(
                                            "{}%",
                                            (state.zoom * 100.0).round()
                                        ));
                                    }
                                    KeyCode::Digit2
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none() =>
                                    {
                                        state.zoom_preset = desktop::ZoomPreset::TwentyFive;
                                        state.zoom = 0.25;
                                        state.sync_window_size();
                                        state.session.show_toast("Zoom 25%");
                                    }
                                    KeyCode::Digit5
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none() =>
                                    {
                                        state.zoom_preset = desktop::ZoomPreset::Fifty;
                                        state.zoom = 0.5;
                                        state.sync_window_size();
                                        state.session.show_toast("Zoom 50%");
                                    }
                                    KeyCode::Digit7
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none() =>
                                    {
                                        state.zoom_preset = desktop::ZoomPreset::SeventyFive;
                                        state.zoom = 0.75;
                                        state.sync_window_size();
                                        state.session.show_toast("Zoom 75%");
                                    }
                                    KeyCode::Digit1
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none() =>
                                    {
                                        state.zoom_preset = desktop::ZoomPreset::Hundred;
                                        state.zoom = 1.0;
                                        state.sync_window_size();
                                        state.session.show_toast("Zoom 100%");
                                    }
                                    KeyCode::Digit0
                                        if !state.session.apps.search_active
                                            && state.session.apps.note_editing.is_none() =>
                                    {
                                        state.zoom = if state.session.width() >= 600 {
                                            0.52
                                        } else {
                                            0.72
                                        };
                                        state.sync_window_size();
                                        state.zoom_preset = desktop::ZoomPreset::Fit;
                                        state.session.show_toast("Zoom Fit");
                                    }
                                    _ => {
                                        if let Some(txt) = &event.text {
                                            for ch in txt.chars() {
                                                if !ch.is_control() {
                                                    state.session.text_input(ch);
                                                }
                                            }
                                        }
                                    }
                                }
                                state.dirty = true;
                            }
                        }
                        WindowEvent::RedrawRequested => {
                            let lay = state.layout();
                            let dev_name = state.session.device_name().to_owned();
                            let api_level = state.session.api_level();
                            let show_bezel = state.show_bezel;
                            let picker_open = state.picker_open;
                            let tools_open = state.tools_open;
                            let desktop_theme = state.desktop_theme;
                            let drop_active = state.drop_overlay.is_active();
                            let anim_scale = state
                                .rotation_anim
                                .map(|a| a.transform().scale)
                                .unwrap_or(1.0);
                            if state
                                .rotation_anim
                                .map(|a| a.is_finished())
                                .unwrap_or(false)
                            {
                                state.rotation_anim = None;
                            }
                            // Cap internal backing dim to keep RAM lean even when maximized.
                            let max_dim = lay.chrome.win_w.max(lay.chrome.win_h).max(1.0);
                            let desired_scale = state
                                .window
                                .as_ref()
                                .map(|w| (w.scale_factor() as f32).max(1.0))
                                .unwrap_or(1.0);
                            let safe_scale = desired_scale.min(2048.0 / max_dim).max(1.0);
                            state.session.set_render_scale(safe_scale);
                            // One punch-hole camera: when the host
                            // bezel draws it, the guest status bar
                            // must not draw its own.
                            state.session.set_host_draws_cutout(lay.host_draws_cutout());
                            let hover = match (state.cursor, state.window.as_ref()) {
                                (Some(cursor), Some(win)) => {
                                    let inner = win.inner_size();
                                    let (wx, wy) =
                                        window_point(cursor, inner.width, inner.height, &lay);
                                    lay.chrome.toolbar_hit(wx as f32, wy as f32)
                                }
                                _ => None,
                            };
                            let guest_light = !state.session.is_dark_mode();
                            match state.session.draw_frame() {
                                Ok(screen_fb) => {
                                    let rec_png = if state.recording && state.record_seq < 300 {
                                        screen_fb.encode_png().ok()
                                    } else {
                                        None
                                    };
                                    if desktop_theme == desktop::DesktopTheme::Light {
                                        let hits = compose_exact_sim_frame(
                                            &mut state.composed_buf,
                                            screen_fb,
                                            &lay,
                                            &dev_name,
                                            api_level,
                                            state.show_sidebar,
                                            show_bezel,
                                            picker_open,
                                            tools_open,
                                            state.hover_header,
                                            drop_active,
                                            anim_scale,
                                            guest_light,
                                        );
                                        state.sim_hits = Some(hits);
                                        if state.show_inspector {
                                            if let Some(out_fb) = state.composed_buf.as_mut() {
                                                let panel_x = (lay.chrome.win_w - gfx::chrome::DEV_INSPECTOR_W).max(0.0);
                                                let view_logs: Vec<gfx::chrome::InspectorLog<'_>> = state
                                                    .live_logs
                                                    .iter()
                                                    .rev()
                                                    .take(12)
                                                    .map(|l| gfx::chrome::InspectorLog {
                                                        level: l.level,
                                                        tag: &l.tag,
                                                        time: &l.time,
                                                        message: &l.message,
                                                    })
                                                    .collect();
                                                let res = format!("{}×{}", state.session.width(), state.session.height());
                                                let hits_insp = gfx::chrome::draw_dev_inspector_ex(
                                                    out_fb,
                                                    panel_x,
                                                    lay.chrome.win_h,
                                                    state.inspector_tab,
                                                    state.log_filter,
                                                    &view_logs,
                                                    &dev_name,
                                                    api_level,
                                                    &res,
                                                );
                                                state.inspector_hits = Some((
                                                    hits_insp.close,
                                                    hits_insp.tabs,
                                                    hits_insp.clear_logs,
                                                ));
                                                if state.inspector_tab == gfx::chrome::InspectorTab::Controls {
                                                    let theme_s = if state.session.is_dark_mode() { "Gelap" } else { "Terang" };
                                                    let bat_s = format!("{}%", state.session.sensors.battery_pct);
                                                    let net_s = format!("{:?}", state.session.sensors.network);
                                                    let gps_s = state.session.sensors.gps_label.clone();
                                                    let anim_s = format!("{:.1}x", state.session.sensors.animator_duration_scale);
                                                    let vals = gfx::chrome::InspectorControlValues {
                                                        theme_label: theme_s,
                                                        battery_label: &bat_s,
                                                        network_label: &net_s,
                                                        gps_label: &gps_s,
                                                        anim_label: &anim_s,
                                                        always_on_top: state.always_on_top,
                                                        recording: state.recording,
                                                    };
                                                    state.inspector_ctrl_hits = Some(
                                                        gfx::chrome::draw_inspector_controls_interactive(out_fb, panel_x, &vals),
                                                    );
                                                } else {
                                                    state.inspector_ctrl_hits = None;
                                                }
                                            }
                                        } else {
                                            state.inspector_hits = None;
                                            state.inspector_ctrl_hits = None;
                                        }
                                    } else {
                                        compose_simulator_frame(
                                            &mut state.composed_buf,
                                            screen_fb,
                                            &lay,
                                            &dev_name,
                                            api_level,
                                            show_bezel,
                                            picker_open,
                                            tools_open,
                                            desktop_theme,
                                            hover,
                                            drop_active,
                                            anim_scale,
                                            guest_light,
                                        );
                                        state.sim_hits = None;
                                    }
                                    if state.recording {
                                        if let (Some(dir), Some(out_fb)) = (&state.record_dir, state.composed_buf.as_mut()) {
                                            out_fb.fill_circle(lay.chrome.bezel.x + lay.chrome.bezel.w + 18.0, lay.chrome.bezel.y + 18.0, 5.5, 0xFFDC_2626);
                                            if let Some(png) = rec_png {
                                                let fp = dir.join(format!("frame-{:04}.png", state.record_seq));
                                                let _ = std::fs::write(fp, png);
                                                state.record_seq += 1;
                                            }
                                        }
                                    }
                                    if let (Some(p), Some(fb)) =
                                        (&mut state.presenter, state.composed_buf.as_ref())
                                    {
                                        if let Err(e) = p.present(fb) {
                                            eprintln!("present failed: {e}");
                                        }
                                    }
                                    state.dirty = false;
                                }
                                Err(e) => {
                                    eprintln!("draw failed: {e}");
                                    elwt.exit();
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Event::AboutToWait => {
                    if state.last_inbox_poll.elapsed().as_millis() >= 200 {
                        state.last_inbox_poll = std::time::Instant::now();
                        if state.session.poll_inbox() || state.session.minute_changed() {
                            state.dirty = true;
                        }
                        for (lvl, tag, msg) in state.session.drain_logs() {
                            state.push_log(lvl, &tag, msg);
                            state.dirty = true;
                        }
                    }
                    if state.dirty {
                        if let Some(win) = &state.window {
                            win.request_redraw();
                        }
                    }
                    if state.rotation_anim.is_some() {
                        elwt.set_control_flow(ControlFlow::WaitUntil(
                            std::time::Instant::now() + std::time::Duration::from_millis(16),
                        ));
                        state.dirty = true;
                    } else if state.session.needs_animation_tick() {
                        elwt.set_control_flow(ControlFlow::WaitUntil(
                            std::time::Instant::now() + std::time::Duration::from_millis(16),
                        ));
                        state.dirty = true;
                    } else if state.session.needs_webcam_tick() {
                        elwt.set_control_flow(ControlFlow::WaitUntil(
                            std::time::Instant::now() + std::time::Duration::from_millis(33),
                        ));
                        state.dirty = true;
                    } else if state.session.has_active_toast() {
                        elwt.set_control_flow(ControlFlow::WaitUntil(
                            std::time::Instant::now() + std::time::Duration::from_millis(250),
                        ));
                        state.dirty = true;
                    } else {
                        elwt.set_control_flow(ControlFlow::WaitUntil(
                            std::time::Instant::now() + std::time::Duration::from_millis(250),
                        ));
                    }
                }
                _ => {}
            }
        })
        .map_err(|e| e.to_string())
}

fn normalize_class(name: &str) -> String {
    if name.starts_with('L') {
        name.to_owned()
    } else {
        format!("L{};", name.trim_matches(';'))
    }
}

/// Find the (single) class defining `main([Ljava/lang/String;)V`.
fn detect_main_class(dex_file: &dex::DexFile) -> Option<String> {
    let mut found: Option<String> = None;
    for def in &dex_file.class_defs {
        let Some(data) = &def.class_data else {
            continue;
        };
        for m in data.all_methods() {
            if let Ok(mref) = dex_file.method_at(m.method_idx) {
                if mref.name == "main" && mref.signature() == "([Ljava/lang/String;)V" {
                    match &found {
                        None => found = Some(def.class.clone()),
                        Some(existing) if *existing != def.class => return None,
                        _ => {}
                    }
                }
            }
        }
    }
    found
}

struct AdbArgs {
    bind: String,
    framework: String,
    instance_dir: String,
    width: i32,
    height: i32,
}

fn parse_adb_args(args: &[String]) -> Result<AdbArgs, MainError> {
    let mut out = AdbArgs {
        bind: "127.0.0.1:5555".into(),
        framework: "framework/framework.dex".into(),
        instance_dir: ".nyawit/instances/default".into(),
        width: 360,
        height: 720,
    };
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--bind" => {
                i += 1;
                out.bind = args.get(i).ok_or(MainError::Usage)?.clone();
            }
            "--framework" => {
                i += 1;
                out.framework = args.get(i).ok_or(MainError::Usage)?.clone();
            }
            "--instance-dir" => {
                i += 1;
                out.instance_dir = args.get(i).ok_or(MainError::Usage)?.clone();
            }
            "--size" => {
                i += 1;
                let v = args.get(i).ok_or(MainError::Usage)?;
                let (w, h) = v.split_once('x').ok_or(MainError::Usage)?;
                out.width = w.parse().map_err(|_| MainError::Usage)?;
                out.height = h.parse().map_err(|_| MainError::Usage)?;
            }
            _ => return Err(MainError::Usage),
        }
        i += 1;
    }
    Ok(out)
}

fn cmd_device(args: &[String]) -> CmdResult<()> {
    let mut devices_dir = ".nyawit/devices".to_owned();
    let mut name: Option<String> = None;
    let mut api: u32 = 33;
    let mut profile = device::DeviceProfile::Phone;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--devices-dir" => {
                i += 1;
                devices_dir = args.get(i).ok_or(MainError::Usage)?.clone();
            }
            "--name" => {
                i += 1;
                name = Some(args.get(i).ok_or(MainError::Usage)?.clone());
            }
            "--api" => {
                i += 1;
                api = args
                    .get(i)
                    .ok_or(MainError::Usage)?
                    .parse()
                    .map_err(|_| MainError::Usage)?;
            }
            "--profile" => {
                i += 1;
                profile = device::DeviceProfile::parse(args.get(i).ok_or(MainError::Usage)?)?;
            }
            other => positional.push(other.to_owned()),
        }
        i += 1;
    }

    let mgr = device::DeviceManager::new(devices_dir);
    let Some(sub) = positional.first().map(|s| s.as_str()) else {
        return Err(MainError::Usage);
    };
    match sub {
        "list" => {
            for d in mgr.list()? {
                println!(
                    "{} (api={} profile={} {}x{} {}dpi {}MB dir={})",
                    d.name,
                    d.api_level,
                    d.profile.as_str(),
                    d.width,
                    d.height,
                    d.dpi,
                    d.ram_mb,
                    d.dir.display()
                );
            }
            Ok(())
        }
        "create" => {
            let dev_name = name
                .or_else(|| positional.get(1).cloned())
                .ok_or(MainError::Usage)?;
            let d = mgr.create(&dev_name, api, profile)?;
            println!(
                "created '{}' (api={} profile={} {}x{})",
                d.name,
                d.api_level,
                d.profile.as_str(),
                d.width,
                d.height
            );
            Ok(())
        }
        "clone" => {
            let (Some(src), Some(dst)) = (positional.get(1), positional.get(2)) else {
                return Err(MainError::Usage);
            };
            let d = mgr.clone_device(src, dst)?;
            println!("cloned '{}' -> '{}'", src, d.name);
            Ok(())
        }
        "rename" => {
            let (Some(old), Some(new)) = (positional.get(1), positional.get(2)) else {
                return Err(MainError::Usage);
            };
            let d = mgr.rename(old, new)?;
            println!("renamed '{}' -> '{}'", old, d.name);
            Ok(())
        }
        "erase" => {
            let Some(target) = positional.get(1) else {
                return Err(MainError::Usage);
            };
            mgr.erase(target)?;
            println!("erased '{target}'");
            Ok(())
        }
        "delete" => {
            let Some(target) = positional.get(1) else {
                return Err(MainError::Usage);
            };
            mgr.delete(target)?;
            println!("deleted '{target}'");
            Ok(())
        }
        _ => Err(MainError::Usage),
    }
}

fn cmd_image(args: &[String]) -> CmdResult<()> {
    let mut images_dir = ".nyawit/images".to_owned();
    let mut framework_path: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--images-dir" => {
                i += 1;
                images_dir = args.get(i).ok_or(MainError::Usage)?.clone();
            }
            "--framework" => {
                i += 1;
                framework_path = Some(args.get(i).ok_or(MainError::Usage)?.clone());
            }
            other => positional.push(other.to_owned()),
        }
        i += 1;
    }

    let mgr = ndimg::ImageManager::new(images_dir);
    let Some(sub) = positional.first().map(|s| s.as_str()) else {
        return Err(MainError::Usage);
    };
    match sub {
        "list" => {
            let images = mgr.list()?;
            if images.is_empty() {
                println!("(no SDK images installed)");
            } else {
                for img in images {
                    println!(
                        "api{} (Android {} size={}B sha64={:016x} caps={})",
                        img.api_level,
                        img.release,
                        img.size_bytes,
                        img.checksum,
                        img.capabilities.join(",")
                    );
                }
            }
            Ok(())
        }
        "install" => {
            let Some(target) = positional.get(1) else {
                return Err(MainError::Usage);
            };
            let path = std::path::Path::new(target);
            let info = if path.is_file() {
                mgr.install_from_file(path)?
            } else {
                let api = ndimg::parse_api_level(target)?;
                let fw_bytes = resolve_framework_bytes(&framework_path)?.unwrap_or_default();
                mgr.install_generated(api, fw_bytes)?
            };
            println!(
                "installed api{} (Android {} sha64={:016x} -> {})",
                info.api_level,
                info.release,
                info.checksum,
                info.path.display()
            );
            Ok(())
        }
        "uninstall" => {
            let Some(target) = positional.get(1) else {
                return Err(MainError::Usage);
            };
            let api = ndimg::parse_api_level(target)?;
            mgr.uninstall(api)?;
            println!("uninstalled api{api}");
            Ok(())
        }
        _ => Err(MainError::Usage),
    }
}

fn cmd_adb(args: &[String]) -> CmdResult<()> {
    let opts = parse_adb_args(args)?;
    let config = adb::AdbConfig {
        bind: opts.bind.clone(),
        device_name: "NyawitDroid".into(),
        framework_dex: opts.framework.into(),
        instance_dir: opts.instance_dir.into(),
        width: opts.width,
        height: opts.height,
        api_level: 33,
    };
    eprintln!(
        "nyctl: starting ADB device on {} (connect with `adb connect {}`)",
        opts.bind, opts.bind
    );
    adb::serve(config).map_err(|e| MainError::Failure(e.to_string()))?;
    Ok(())
}

fn parse_instance_flag(args: &[String]) -> (String, Vec<String>) {
    let mut instance_dir = ".nyawit/instances/default".to_owned();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--instance-dir" {
            if let Some(v) = args.get(i + 1) {
                instance_dir = v.clone();
                i += 2;
                continue;
            }
        }
        rest.push(args[i].clone());
        i += 1;
    }
    (instance_dir, rest)
}

fn queue_inbox_line(instance_dir: &str, filename: &str, line: &str) -> CmdResult<()> {
    let dir = std::path::Path::new(instance_dir).join("inbox");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(filename);
    let mut existing = std::fs::read_to_string(&path).unwrap_or_default();
    existing.push_str(line);
    existing.push('\n');
    std::fs::write(path, existing)?;
    Ok(())
}

fn touch_reload_flag(instance_dir: &str) -> CmdResult<()> {
    let dir = std::path::Path::new(instance_dir).join("inbox");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("reload_state.flag"), "1")?;
    Ok(())
}

fn cmd_openurl(args: &[String]) -> CmdResult<()> {
    let (instance_dir, rest) = parse_instance_flag(args);
    let Some(uri) = rest.first() else {
        return Err(MainError::Usage);
    };
    queue_inbox_line(&instance_dir, "openurl.queue", uri)?;
    println!("queued openurl: {uri} -> {instance_dir}");
    Ok(())
}

fn cmd_push(args: &[String]) -> CmdResult<()> {
    let (instance_dir, raw) = parse_instance_flag(args);
    let mut app = "CLI".to_owned();
    let mut pos = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == "--app" {
            if let Some(v) = raw.get(i + 1) {
                app = v.clone();
                i += 2;
                continue;
            }
        }
        pos.push(raw[i].clone());
        i += 1;
    }
    let (Some(title), Some(body)) = (pos.first(), pos.get(1)) else {
        return Err(MainError::Usage);
    };
    queue_inbox_line(
        &instance_dir,
        "notifications.queue",
        &format!("{app}|{title}|{body}"),
    )?;
    println!("queued notification: [{app}] {title}: {body}");
    Ok(())
}

fn cmd_location(args: &[String]) -> CmdResult<()> {
    let (instance_dir, rest) = parse_instance_flag(args);
    let Some(coords) = rest.first() else {
        return Err(MainError::Usage);
    };
    let (lat_s, lon_s) = coords.split_once(',').ok_or(MainError::Usage)?;
    let lat: f64 = lat_s.trim().parse().map_err(|_| MainError::Usage)?;
    let lon: f64 = lon_s.trim().parse().map_err(|_| MainError::Usage)?;
    let label = rest.get(1).map(|s| s.as_str()).unwrap_or("Custom");
    let load_path = engine::sensors::existing_settings_path(std::path::Path::new(&instance_dir));
    let state_path = engine::sensors::settings_path(std::path::Path::new(&instance_dir));
    let mut sensors = engine::sensors::SensorState::default();
    let (dark, vol) = sensors.load_from(&load_path);
    sensors.gps_lat = lat;
    sensors.gps_lon = lon;
    sensors.gps_label = label.to_owned();
    sensors.save_to(&state_path, dark.unwrap_or(true), vol.unwrap_or(9));
    touch_reload_flag(&instance_dir)?;
    println!("set location: {label} ({lat:.5}, {lon:.5})");
    Ok(())
}

fn cmd_battery(args: &[String]) -> CmdResult<()> {
    let (instance_dir, rest) = parse_instance_flag(args);
    let Some(pct_s) = rest.first() else {
        return Err(MainError::Usage);
    };
    let pct: u8 = pct_s.parse().map_err(|_| MainError::Usage)?;
    let charging = rest
        .get(1)
        .is_some_and(|s| s.eq_ignore_ascii_case("charging") || s == "true");
    let load_path = engine::sensors::existing_settings_path(std::path::Path::new(&instance_dir));
    let state_path = engine::sensors::settings_path(std::path::Path::new(&instance_dir));
    let mut sensors = engine::sensors::SensorState::default();
    let (dark, vol) = sensors.load_from(&load_path);
    sensors.battery_pct = pct.min(100);
    sensors.battery_charging = charging;
    sensors.save_to(&state_path, dark.unwrap_or(true), vol.unwrap_or(9));
    touch_reload_flag(&instance_dir)?;
    println!(
        "set battery: {}% ({})",
        sensors.battery_pct,
        if charging { "charging" } else { "discharging" }
    );
    Ok(())
}

fn cmd_status_bar(args: &[String]) -> CmdResult<()> {
    let (instance_dir, raw) = parse_instance_flag(args);
    let load_path = engine::sensors::existing_settings_path(std::path::Path::new(&instance_dir));
    let state_path = engine::sensors::settings_path(std::path::Path::new(&instance_dir));
    let mut sensors = engine::sensors::SensorState::default();
    let (dark, vol) = sensors.load_from(&load_path);
    let mut i = 0;
    while i < raw.len() {
        match raw[i].as_str() {
            "--time" => {
                i += 1;
                sensors.override_time = raw.get(i).cloned();
            }
            "--reset" => sensors.override_time = None,
            _ => return Err(MainError::Usage),
        }
        i += 1;
    }
    sensors.save_to(&state_path, dark.unwrap_or(true), vol.unwrap_or(9));
    touch_reload_flag(&instance_dir)?;
    println!("updated status-bar override: {:?}", sensors.override_time);
    Ok(())
}

fn cmd_privacy(args: &[String]) -> CmdResult<()> {
    let (instance_dir, rest) = parse_instance_flag(args);
    if rest.first().map(String::as_str) != Some("reset") {
        return Err(MainError::Usage);
    }
    let pkg = rest.get(1).map(String::as_str).unwrap_or("all");
    let _ = std::fs::remove_dir_all(std::path::Path::new(&instance_dir).join("data"));
    println!("privacy reset complete for {pkg} in {instance_dir}");
    Ok(())
}

fn cmd_new_window(args: &[String]) -> CmdResult<()> {
    // Device-based by default: clone a hardware definition into a
    // fresh named device (own settings/apps/data) and boot it in a
    // new process, so simulators run in parallel side by side.
    // An explicit `--instance-dir` keeps the legacy behavior of
    // spawning a window on a sibling instance directory.
    let mut device_name: Option<String> = None;
    let mut devices_dir = ".nyawit/devices".to_owned();
    let mut instance_dir: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let (flag, inline_val): (&str, Option<String>) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_owned())),
            _ => (arg.as_str(), None),
        };
        let take_value = |i: &mut usize| -> Result<String, MainError> {
            if let Some(v) = &inline_val {
                return Ok(v.clone());
            }
            let v = args.get(*i + 1).ok_or(MainError::Usage)?;
            *i += 1;
            Ok(v.clone())
        };
        match flag {
            "--device" => device_name = Some(take_value(&mut i)?),
            "--devices-dir" => devices_dir = take_value(&mut i)?,
            "--instance-dir" => instance_dir = Some(take_value(&mut i)?),
            _ => return Err(MainError::Usage),
        }
        i += 1;
    }
    if let Some(dir) = instance_dir {
        spawn_sim_with_instance_dir(std::path::Path::new(&dir))
            .map_err(MainError::Failure)?;
        println!("new simulator window: instance-dir {dir}");
        return Ok(());
    }
    let (src_name, api, w, h) = match &device_name {
        Some(named) => {
            let mgr = device::DeviceManager::new(&devices_dir);
            let inst = mgr.get(named)?;
            (inst.name, inst.api_level, inst.width, inst.height)
        }
        None => ("Pixel 7".to_owned(), 33, 412, 915),
    };
    let name = spawn_new_device_window(
        std::path::Path::new(&devices_dir),
        &src_name,
        api,
        w,
        h,
    )
    .map_err(MainError::Failure)?;
    println!("new simulator window: {name} (devices-dir {devices_dir})");
    Ok(())
}

/// Clone a hardware definition into a fresh named device under
/// `devices_dir` (first free `"<name>"`, `"<name> 2"`, ...), then boot
/// it in a new process. The new device gets its own empty settings,
/// apps, and data, so it runs independently of every other window.
fn spawn_new_device_window(
    devices_dir: &std::path::Path,
    source_name: &str,
    api_level: u32,
    width: u32,
    height: u32,
) -> Result<String, String> {
    let mgr = device::DeviceManager::new(devices_dir);
    let (dpi, ram_mb) = device::DevicePreset::by_name(source_name)
        .map(|p| (p.dpi, p.ram_mb))
        .unwrap_or((420, 8192));
    let profile = if width >= 600 {
        device::DeviceProfile::Tablet
    } else if width >= 400 {
        device::DeviceProfile::Phablet
    } else {
        device::DeviceProfile::Phone
    };
    for n in 1..100 {
        let name = if n == 1 {
            source_name.to_string()
        } else {
            format!("{source_name} {n}")
        };
        match mgr.create_with_specs(&name, api_level, profile, width, height, dpi, ram_mb) {
            Ok(inst) => {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                std::process::Command::new(exe)
                    .args(["sim", "--device"])
                    .arg(&inst.name)
                    .args(["--devices-dir"])
                    .arg(devices_dir)
                    .spawn()
                    .map_err(|e| e.to_string())?;
                return Ok(inst.name);
            }
            Err(device::DeviceError::AlreadyExists(_)) => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err(format!("no free simulator name near '{source_name}'"))
}

/// Host adb server port, honoring `ANDROID_ADB_SERVER_PORT`.
fn adb_server_port() -> u16 {
    std::env::var("ANDROID_ADB_SERVER_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5037)
}

/// First free emulator ADB port in the standard 5555..=5585 odd
/// range (console port is always adb_port - 1, like real emulators).
/// Returns the already-bound `TcpListener` so there is no TOCTOU race
/// when multiple simulators launch in parallel.
fn allocate_adb_port() -> Option<(u16, std::net::TcpListener)> {
    (5554..=5584u16)
        .step_by(2)
        .map(|console| console + 1)
        .find_map(|port| {
            std::net::TcpListener::bind(("127.0.0.1", port))
                .ok()
                .map(|listener| (port, listener))
        })
}

/// One `host:emulator:<adb_port>` notification to the host adb
/// server (smart-socket framed), which registers this boot as
/// `emulator-<console_port>` — the same handshake a real emulator
/// performs so Android Studio sees the device immediately.
fn notify_adb_server_emulator(adb_port: u16) -> bool {
    use std::io::{Read, Write};
    let mut stream = match std::net::TcpStream::connect(("127.0.0.1", adb_server_port())) {
        Ok(s) => s,
        Err(_) => return false,
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
    let payload = format!("host:emulator:{adb_port}");
    if stream
        .write_all(format!("{:04x}{payload}", payload.len()).as_bytes())
        .is_err()
    {
        return false;
    }
    let _ = stream.flush();
    // OKAY = registered. FAIL = rejected this time (typically the
    // server could not dial our adbd port yet), so the caller
    // retries. The server may also simply close without replying
    // ("we don't even need to send a reply"); a clean EOF right
    // after a successful write counts as delivered.
    let mut resp = [0u8; 4];
    match stream.read_exact(&mut resp) {
        Ok(()) => &resp == b"OKAY",
        Err(e) => e.kind() == std::io::ErrorKind::UnexpectedEof,
    }
}

/// Start this boot's ADB device server on a free emulator port and
/// keep notifying the host adb server for a while, so the device
/// appears in Android Studio even if the server (or Studio itself)
/// starts after the simulator. Set `NYAWIT_NO_ADB=1` to opt out.
/// Returns the bound ADB port.
fn start_adb_sidecar(
    instance_dir: std::path::PathBuf,
    framework_dex: std::path::PathBuf,
    device_name: String,
    api_level: u32,
    width: i32,
    height: i32,
) -> Option<u16> {
    if std::env::var_os("NYAWIT_NO_ADB").is_some() {
        return None;
    }
    let (port, listener) = allocate_adb_port()?;
    let config = adb::AdbConfig {
        bind: format!("127.0.0.1:{port}"),
        device_name,
        framework_dex,
        instance_dir,
        width,
        height,
        api_level,
    };
    std::thread::spawn(move || {
        if let Err(e) = adb::serve_with_listener(listener, config) {
            eprintln!("[adb] sidecar ended: {e}");
        }
    });
    std::thread::spawn(move || {
        // Wait until the sidecar listener actually accepts (a bare
        // connect+close probe; adbd just sees a connection that ends
        // before CNXN and moves on), so the first notification does
        // not race the bind.
        for _ in 0..50 {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        for attempt in 0..30 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(2_000));
            }
            if notify_adb_server_emulator(port) {
                eprintln!("[adb] registered emulator-{} with host adb server", port - 1);
                break;
            }
        }
    });
    Some(port)
}

/// Legacy spawn: a new window on a sibling `<parent>/sim-<pid>`
/// instance directory (used only when `--instance-dir` is explicit).
fn spawn_sim_with_instance_dir(base_dir: &std::path::Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let sibling = base_dir
        .parent()
        .unwrap_or(base_dir)
        .join(format!("sim-{}", std::process::id()));
    std::process::Command::new(exe)
        .args(["sim", "--instance-dir"])
        .arg(sibling)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn cmd_snapshot(args: &[String]) -> CmdResult<()> {
    let (instance_dir, rest) = parse_instance_flag(args);
    let instance = std::path::Path::new(&instance_dir);
    match rest.first().map(String::as_str) {
        Some("save") => {
            let name = rest.get(1).ok_or(MainError::Usage)?;
            let (path, files) = snapshot::save(instance, name).map_err(MainError::Failure)?;
            println!(
                "snapshot '{name}' saved ({files} files) at {}",
                path.display()
            );
        }
        Some("list") => {
            for name in snapshot::list(instance) {
                println!("{name}");
            }
        }
        Some("restore") => {
            let name = rest.get(1).ok_or(MainError::Usage)?;
            let files = snapshot::restore(instance, name).map_err(MainError::Failure)?;
            touch_reload_flag(&instance_dir)?;
            println!("snapshot '{name}' restored ({files} files)");
        }
        Some("delete") => {
            let name = rest.get(1).ok_or(MainError::Usage)?;
            snapshot::delete(instance, name).map_err(MainError::Failure)?;
            println!("snapshot '{name}' deleted");
        }
        _ => return Err(MainError::Usage),
    }
    Ok(())
}

fn parse_gpx_first_point(text: &str) -> Option<(f64, f64)> {
    let lat_pos = text.find("lat=\"")? + 5;
    let lat_end = lat_pos + text[lat_pos..].find('"')?;
    let lon_pos = text.find("lon=\"")? + 5;
    let lon_end = lon_pos + text[lon_pos..].find('"')?;
    let lat = text[lat_pos..lat_end].parse().ok()?;
    let lon = text[lon_pos..lon_end].parse().ok()?;
    Some((lat, lon))
}

#[cfg(test)]
mod chrome_shot {
    #[test]
    fn render_chrome_shot_when_requested() {
        let Ok(path) = std::env::var("NYAWIT_CHROME_SHOT") else {
            return;
        };
        let mut screen = gfx::Framebuffer::new_hidpi(412, 915, 2.0, 0xFF101828);
        let skin = gfx::skin::AndroidSkin::for_api(35);
        screen.fill_skin_wallpaper(true, &skin, 0);
        screen.draw_text("9:41", 24.0, 34.0, 15.0, 0xFFFFFFFF);
        let layout = super::compute_layout_fit(
            460,
            820,
            412,
            915,
            true,
            device::DevicePreset::by_name("Pixel 7"),
        );
        let mut out = None;
        super::compose_simulator_frame(
            &mut out,
            &screen,
            &layout,
            "Nyawit Phone",
            35,
            true,
            false,
            false,
            super::desktop::DesktopTheme::Dark,
            None,
            false,
            1.0,
            true,
        );
        let fb = out.expect("composed frame");
        std::fs::write(&path, fb.encode_png().expect("png")).expect("write shot");
    }
}

#[cfg(test)]
mod chrome_integration_tests {
    use super::*;

    #[test]
    fn layout_is_one_slim_chrome_layer() {
        let (win_w, win_h) = default_window_for_device(412, 915, 0.72, true);
        let layout = compute_layout_fit(
            win_w,
            win_h,
            412,
            915,
            true,
            device::DevicePreset::by_name("Pixel 7"),
        );
        // One 36px toolbar strip, slim proportional bezel (not the
        // old 16px pad plus inner ring), screen inside the bezel.
        assert_eq!(layout.chrome.toolbar.h, gfx::chrome::TOOLBAR_H);
        assert!(layout.chrome.bezel_thickness >= 6.0);
        assert!(layout.chrome.bezel_thickness <= 12.0);
        assert!(layout.chrome.screen.x > layout.chrome.bezel.x);
        assert!(layout.chrome.bezel.y >= gfx::chrome::TOOLBAR_H);
        // Exactly one host punch-hole on a portrait phone.
        assert!(layout.chrome.punch_hole.is_some());
        assert!(layout.host_draws_cutout());
    }

    #[test]
    fn bezel_off_and_tablet_have_no_host_camera() {
        let bare = compute_layout_fit(
            460,
            820,
            412,
            915,
            false,
            device::DevicePreset::by_name("Pixel 7"),
        );
        assert_eq!(bare.chrome.bezel_thickness, 0.0);
        assert!(!bare.host_draws_cutout(), "guest owns the cutout");

        let (win_w, win_h) = default_window_for_device(800, 1280, 0.52, true);
        let tablet = compute_layout_fit(
            win_w,
            win_h,
            800,
            1280,
            true,
            device::DevicePreset::by_name("Pixel Tablet"),
        );
        assert!(!tablet.host_draws_cutout(), "no tablet punch-hole");

        let landscape = compute_layout_fit(
            900,
            500,
            915,
            412,
            true,
            device::DevicePreset::by_name("Pixel 7"),
        );
        assert!(!landscape.host_draws_cutout());
    }

    #[test]
    fn toolbar_icon_buttons_hit_test() {
        let layout = compute_layout_fit(
            460,
            820,
            412,
            915,
            true,
            device::DevicePreset::by_name("Pixel 7"),
        );
        for action in gfx::chrome::ToolbarAction::ALL {
            let rect = layout.chrome.toolbar_button(action);
            assert_eq!(
                layout.chrome.toolbar_hit(rect.center_x(), rect.center_y()),
                Some(action)
            );
            assert!(rect.y + rect.h <= gfx::chrome::TOOLBAR_H);
        }
        // Title and Tools zones sit left of the icon cluster.
        let cluster_x = layout
            .chrome
            .toolbar_button(gfx::chrome::ToolbarAction::Home)
            .x;
        assert!(PICKER_ZONE_W + TOOLS_ZONE_W < cluster_x as f64);
    }

    #[test]
    fn guest_point_maps_and_clamps_live_drag() {
        let layout = compute_layout_fit(
            460,
            820,
            412,
            915,
            true,
            device::DevicePreset::by_name("Pixel 7"),
        );
        let screen = layout.chrome.screen;
        let (gx, gy) = guest_point(
            &layout,
            screen.center_x() as f64,
            screen.center_y() as f64,
            412,
            915,
        );
        assert!((gx - 206.0).abs() < 1.0 && (gy - 457.5).abs() < 1.0);
        // Dragging outside the screen clamps to the edge instead of
        // dropping the live stream.
        assert_eq!(guest_point(&layout, -100.0, -100.0, 412, 915), (0.0, 0.0));
        assert_eq!(
            guest_point(&layout, 10_000.0, 10_000.0, 412, 915),
            (412.0, 915.0)
        );
    }

    #[test]
    fn shell_gesture_zones_keep_their_gestures() {
        // Center of the screen: live stream to the app.
        assert!(!starts_shell_gesture(206.0, 457.0, 412.0, 915.0, false));
        // Edges, shade pull-down, bottom home, and Alt-pinch stay shell.
        assert!(starts_shell_gesture(10.0, 457.0, 412.0, 915.0, false));
        assert!(starts_shell_gesture(400.0, 457.0, 412.0, 915.0, false));
        assert!(starts_shell_gesture(206.0, 20.0, 412.0, 915.0, false));
        assert!(starts_shell_gesture(206.0, 900.0, 412.0, 915.0, false));
        assert!(starts_shell_gesture(206.0, 457.0, 412.0, 915.0, true));
    }

    #[test]
    fn compose_draws_toolbar_bezel_and_one_camera() {
        let mut screen = gfx::Framebuffer::new(412, 915, 0xFFEB_F1FF);
        let skin = gfx::skin::AndroidSkin::for_api(33);
        screen.fill_skin_wallpaper(false, &skin, 0);
        let layout = compute_layout_fit(
            460,
            820,
            412,
            915,
            true,
            device::DevicePreset::by_name("Pixel 7"),
        );
        let mut out = None;
        compose_simulator_frame(
            &mut out,
            &screen,
            &layout,
            "Pixel 7",
            33,
            true,
            false,
            false,
            desktop::DesktopTheme::Light,
            None,
            false,
            1.0,
            true,
        );
        let fb = out.expect("composed frame");
        let palette = gfx::chrome::ChromeTheme::Light.palette();
        // Toolbar strip from the light palette.
        assert_eq!(fb.get_pixel(2, 2), palette.toolbar);
        // The one host punch-hole lens over the guest screen.
        let (cx, cy, _r) = layout.chrome.punch_hole.expect("punch-hole");
        assert_eq!(fb.get_pixel(cx as i32, cy as i32), 0xFF16_202E);
        // Bezel ring is the dark hardware frame even in light theme.
        let bx = (layout.chrome.bezel.x + layout.chrome.bezel_thickness * 0.5) as i32;
        let by = layout.chrome.bezel.center_y() as i32;
        assert_eq!(fb.get_pixel(bx, by), palette.bezel);
        // Open picker panel is the solid light panel (readable rows).
        let mut out = None;
        compose_simulator_frame(
            &mut out,
            &screen,
            &layout,
            "Pixel 7",
            33,
            true,
            true,
            false,
            desktop::DesktopTheme::Light,
            None,
            false,
            1.0,
            true,
        );
        let fb = out.expect("composed frame with picker");
        assert_eq!(
            fb.get_pixel((PICKER_X + PICKER_W - 6.0) as i32, (PICKER_Y + 10.0) as i32),
            palette.panel
        );
    }

    #[test]
    fn device_presets_change_bezel_corner_and_camera() {
        let layout_for = |name: &str| {
            let preset = device::DevicePreset::by_name(name).expect("preset");
            let zoom = preset_zoom(preset);
            let (win_w, win_h) = default_window_for_device(preset.width, preset.height, zoom, true);
            compute_layout_fit(
                win_w,
                win_h,
                preset.width,
                preset.height,
                true,
                Some(preset),
            )
        };

        let compact = layout_for("Compact Phone");
        let pixel7 = layout_for("Pixel 7");
        let pixel9 = layout_for("Pixel 9 Pro");
        let tablet = layout_for("Pixel Tablet");

        // Each device keeps its own silhouette.
        assert!(compact.chrome.bezel_thickness > pixel7.chrome.bezel_thickness);
        assert!(pixel9.chrome.bezel_thickness < pixel7.chrome.bezel_thickness);
        assert!(pixel9.chrome.screen_radius > pixel7.chrome.screen_radius);
        assert!(compact.chrome.screen_radius < pixel7.chrome.screen_radius);

        // Camera placement follows the preset.
        let (compact_cx, _, _) = compact.chrome.punch_hole.expect("compact camera");
        assert!(compact_cx < compact.chrome.screen.center_x());
        assert!(compact.host_draws_cutout());
        let (pixel7_cx, _, _) = pixel7.chrome.punch_hole.expect("pixel 7 camera");
        assert!((pixel7_cx - pixel7.chrome.screen.center_x()).abs() < 0.01);
        assert_eq!(tablet.chrome.punch_hole, None);
        assert!(!tablet.host_draws_cutout());

        // Picker data is the device crate's preset list, with a
        // sensible zoom per device (tablet shrunk most).
        assert_eq!(DEVICE_PRESETS.len(), device::DEVICE_PRESETS.len());
        assert!(preset_zoom(&DEVICE_PRESETS[0]) > preset_zoom(&DEVICE_PRESETS[3]));
    }

    #[test]
    fn sdk_presets_cover_android_11_through_15() {
        assert_eq!(
            SDK_PRESETS,
            [
                (30, "Android 11"),
                (31, "Android 12"),
                (32, "Android 12L"),
                (33, "Android 13"),
                (34, "Android 14"),
                (35, "Android 15"),
            ]
        );
    }

    #[test]
    fn scaled_layout_shrinks_around_device_center() {
        let layout = compute_layout_fit(
            460,
            820,
            412,
            915,
            true,
            device::DevicePreset::by_name("Pixel 7"),
        );
        let scaled = scaled_chrome_layout(&layout.chrome, 0.9);
        assert!(scaled.screen.w < layout.chrome.screen.w);
        assert!((scaled.bezel.center_x() - layout.chrome.bezel.center_x()).abs() < 0.01);
        assert!((scaled.bezel.center_y() - layout.chrome.bezel.center_y()).abs() < 0.01);
        assert_eq!(scaled.toolbar, layout.chrome.toolbar);
        let same = scaled_chrome_layout(&layout.chrome, 1.0);
        assert_eq!(same, layout.chrome);
    }

    #[test]
    fn render_exact_sim_window_screenshot() {
        let mut session = engine::DeviceSession::new(
            None,
            Vec::new(),
            412,
            915,
            Vec::<u8>::new(),
        );
        session.set_device_info("Pixel 9 Pro", 33);
        session.set_render_scale(1.0);
        session.press_home();
        session.sensors.override_time = Some("21:44".to_string());
        session.sensors.weather_c = 28;
        session.sensors.gps_label = "Jakarta".to_string();
        session.sensors.reduce_motion = true;
        let (win_w, win_h) = exact_window_for_device(412, 915, true);
        let mut chrome = gfx::chrome::compute_sim_canvas_chrome(
            win_w as f32,
            win_h as f32,
            gfx::chrome::SIM_SIDEBAR_W,
            412.0,
            915.0,
            true,
        );
        if let Some(p) = device::DevicePreset::by_name("Pixel 9 Pro") {
            apply_device_preset(&mut chrome, p, 412);
        }
        let layout = SimulatorLayout {
            chrome,
            dev_w: 412,
            preset: device::DevicePreset::by_name("Pixel 9 Pro"),
        };
        session.set_host_draws_cutout(layout.host_draws_cutout());
        let screen_fb = session.draw_frame().expect("draw guest home");
        let mut out = None;
        let hits = compose_exact_sim_frame(
            &mut out,
            screen_fb,
            &layout,
            "Pixel 9 Pro",
            33,
            true,
            true,
            false,
            false,
            None,
            false,
            1.0,
            false,
        );
        assert_eq!(hits.dock_buttons.len(), 6);
        assert_eq!(hits.header_buttons.len(), 11);
        let png = out.expect("composed").encode_png().expect("png");
        let target = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/exact-sim-window.png");
        std::fs::write(&target, png).expect("write exact-sim-window.png");

        // Also render Simulator + right `Inspektor Developer` panel (matching uploaded Image 0).
        let insp_w = win_w + gfx::chrome::DEV_INSPECTOR_W as u32;
        let mut insp_fb = gfx::Framebuffer::new(insp_w, win_h, 0xFFFF_FFFF);
        let mut insp_chrome = gfx::chrome::compute_sim_canvas_chrome(
            win_w as f32,
            win_h as f32,
            gfx::chrome::SIM_SIDEBAR_W,
            412.0,
            915.0,
            true,
        );
        if let Some(p) = device::DevicePreset::by_name("Pixel 9 Pro") {
            apply_device_preset(&mut insp_chrome, p, 412);
        }
        let insp_lay = SimulatorLayout {
            chrome: insp_chrome,
            dev_w: 412,
            preset: device::DevicePreset::by_name("Pixel 9 Pro"),
        };
        let mut left_slot = None;
        compose_exact_sim_frame(
            &mut left_slot,
            screen_fb,
            &insp_lay,
            "Pixel 9 Pro",
            36,
            true,
            true,
            false,
            false,
            None,
            false,
            1.0,
            false,
        );
        if let Some(left) = left_slot {
            insp_fb.blit_rounded_scaled(&left, 0.0, 0.0, win_w as f32, win_h as f32, 0.0);
        }
        let logs = [
            gfx::chrome::InspectorLog { level: 'I', tag: "ActivityTaskManager", time: "21:44:02.118", message: "Displayed com.droidsim.app/.MainActivity: +142ms" },
            gfx::chrome::InspectorLog { level: 'D', tag: "SurfaceFlinger", time: "21:44:02.490", message: "Set active display mode: 120Hz (1280x2856)" },
            gfx::chrome::InspectorLog { level: 'W', tag: "Choreographer", time: "21:44:03.014", message: "Skipped 2 frames on cold shader compile" },
            gfx::chrome::InspectorLog { level: 'E', tag: "OkHttp", time: "21:44:04.882", message: "Timeout saat menghubungkan ke 10.0.2.2:8080" },
        ];
        gfx::chrome::draw_dev_inspector(
            &mut insp_fb,
            win_w as f32,
            win_h as f32,
            gfx::chrome::InspectorTab::Logcat,
            &logs,
            "Pixel 9 Pro",
            36,
            "1280×2856",
        );
        let target2 = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/exact-sim-inspector.png");
        std::fs::write(&target2, insp_fb.encode_png().expect("png")).expect("write inspector");

        // Also snapshot interactive `Kontrol` tab inside `Inspektor Developer`.
        let mut ctrl_fb = insp_fb.clone();
        gfx::chrome::draw_dev_inspector(
            &mut ctrl_fb,
            win_w as f32,
            win_h as f32,
            gfx::chrome::InspectorTab::Controls,
            &logs,
            "Pixel 9 Pro",
            36,
            "1280×2856",
        );
        let vals = gfx::chrome::InspectorControlValues {
            theme_label: "Gelap",
            battery_label: "84%",
            network_label: "Wi-Fi",
            gps_label: "Jakarta",
            anim_label: "1.0x",
            always_on_top: false,
            recording: false,
        };
        gfx::chrome::draw_inspector_controls_interactive(&mut ctrl_fb, win_w as f32, &vals);
        let target3 = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/exact-inspector-controls.png");
        std::fs::write(&target3, ctrl_fb.encode_png().expect("png")).expect("write controls");

        // Snapshot live guest screens wrapped inside `Pixel Fold 2 (Open)` and `Automotive 15"`
        // at their true native aspect ratios (zero stretching).
        for (fname, gw, gh, out_name) in [
            ("Pixel Fold 2 (Open)", 800u32, 829u32, "../../target/exact-live-fold-wrap.png"),
            ("Automotive 15\"", 800u32, 436u32, "../../target/exact-live-car-wrap.png"),
        ] {
            let mut s = engine::DeviceSession::new(None, Vec::new(), gw, gh, Vec::<u8>::new());
            s.set_device_info(fname, 36);
            s.set_render_scale(1.0);
            s.press_home();
            s.sensors.override_time = Some("21:44".to_string());
            s.sensors.weather_c = 28;
            s.sensors.gps_label = "Jakarta".to_string();
            s.sensors.reduce_motion = true;
            let gfb = s.draw_frame().expect("draw native guest");
            let mut wfb = None;
            compose_exact_sim_frame(
                &mut wfb,
                gfb,
                &layout,
                fname,
                36,
                true,
                true,
                false,
                false,
                None,
                false,
                1.0,
                false,
            );
            let out_p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(out_name);
            std::fs::write(&out_p, wfb.expect("wrap").encode_png().expect("png")).expect("write wrap");
        }
    }
}
