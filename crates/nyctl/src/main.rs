//! `nyctl` â€” NyawitDroid CLI.
//!
//! Fase 0 surface: `run` a DEX file's `main` in our own interpreter and
//! `dump` a DEX file's structure. Later phases add `inspect` (APK),
//! `image`/`device`/`boot` (plan sections 2.3, 5).

use std::io::Write;
use std::process::ExitCode;

mod clipboard;
mod desktop;
mod drop_import;
mod snapshot;

const USAGE: &str = "\
nyctl - NyawitDroid Simulator CLI

Usage:
  nyctl                              open standalone NyawitDroid Simulator (no APK needed)
  nyctl sim [options]                alias for opening standalone simulator
  nyctl boot [file.apk]              boot standalone simulator or launch an APK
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
  nyctl new-window [--instance-dir <dir>]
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
    instance_dir: String,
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
        instance_dir: ".nyawit/instances/default".to_owned(),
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
            "--instance-dir" => out.instance_dir = take_value(&mut i)?,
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
    let mut instance_dir = std::path::Path::new(&opts.instance_dir).to_path_buf();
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
    session.set_webcam_enabled(true);
    session.set_render_scale(2.0);
    if let Some(apk_path) = &opts.apk {
        let apk_bytes = std::fs::read(apk_path)?;
        let activity = session.launch_apk(apk_bytes)?;
        println!("launched {activity}");
    }
    run_window(session, instance_dir, opts.use_gpu).map_err(MainError::Failure)
}

const TOOLBAR_H: u32 = 42;
const BEZEL_PAD: u32 = 16;
const BEZEL_OUTER_MARGIN: u32 = 14;

struct SimulatorLayout {
    win_w: u32,
    win_h: u32,
    screen_x: u32,
    screen_y: u32,
    screen_w: u32,
    screen_h: u32,
    toolbar_btns: [(&'static str, f32, f32); 6],
}

#[allow(dead_code)]
fn compute_layout(screen_w: u32, screen_h: u32, show_bezel: bool) -> SimulatorLayout {
    let pad = if show_bezel {
        BEZEL_PAD + BEZEL_OUTER_MARGIN
    } else {
        0
    };
    let win_w = screen_w + pad * 2;
    let win_h = TOOLBAR_H + screen_h + pad * 2;
    let labels = ["Home", "Rot", "Zoom", "Theme", "Bezel", "Shot"];
    let btn_w = 46.0f32;
    let gap = 5.0f32;
    let total = labels.len() as f32 * btn_w + (labels.len() as f32 - 1.0) * gap;
    let mut x = (win_w as f32 - total - 10.0).max(120.0);
    let mut toolbar_btns = [("Home", 0.0, 0.0); 6];
    for (i, label) in labels.iter().enumerate() {
        toolbar_btns[i] = (*label, x, x + btn_w);
        x += btn_w + gap;
    }
    SimulatorLayout {
        win_w,
        win_h,
        screen_x: pad,
        screen_y: TOOLBAR_H + pad,
        screen_w,
        screen_h,
        toolbar_btns,
    }
}

const DEVICE_PRESETS: [(&str, u32, u32, f32); 3] = [
    ("Pixel 7", 412, 915, 0.72),
    ("Pixel 9 Pro", 428, 952, 0.70),
    ("Pixel Tablet", 800, 1280, 0.52),
];
const SDK_PRESETS: [(u32, &str); 3] = [(33, "Android 13"), (34, "Android 14"), (35, "Android 15")];
const PICKER_X: f32 = 10.0;
const PICKER_Y: f32 = 44.0;
const PICKER_W: f32 = 224.0;
const PICKER_ROW_H: f32 = 28.0;
const TOOLS_X: f32 = 176.0;
const TOOLS_W: f32 = 216.0;
const TOOLS_ROW_H: f32 = 26.0;
const TOOLS_ITEMS: [&str; 15] = [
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
];

fn compute_layout_fit(
    win_w: u32,
    win_h: u32,
    dev_w: u32,
    dev_h: u32,
    show_bezel: bool,
) -> SimulatorLayout {
    let pad = if show_bezel {
        BEZEL_PAD + BEZEL_OUTER_MARGIN
    } else {
        0
    };
    let avail_w = (win_w as f32 - pad as f32 * 2.0).max(120.0);
    let avail_h = (win_h as f32 - TOOLBAR_H as f32 - pad as f32 * 2.0).max(160.0);
    let aspect = dev_w as f32 / dev_h.max(1) as f32;
    let (screen_w, screen_h) = if avail_w / avail_h > aspect {
        let sh = avail_h;
        (sh * aspect, sh)
    } else {
        let sw = avail_w;
        (sw, sw / aspect)
    };
    let screen_x = (win_w as f32 - screen_w) * 0.5;
    let screen_y = TOOLBAR_H as f32 + (win_h as f32 - TOOLBAR_H as f32 - screen_h) * 0.5;

    let labels = ["Home", "Rot", "Zoom", "Theme", "Bezel", "Shot"];
    let btn_w = 38.0f32;
    let gap = 3.0f32;
    let total = labels.len() as f32 * btn_w + (labels.len() as f32 - 1.0) * gap;
    let mut x = (win_w as f32 - total - 8.0).max(165.0);
    let mut toolbar_btns = [("Home", 0.0, 0.0); 6];
    for (i, label) in labels.iter().enumerate() {
        toolbar_btns[i] = (*label, x, x + btn_w);
        x += btn_w + gap;
    }
    SimulatorLayout {
        win_w,
        win_h,
        screen_x: screen_x.round() as u32,
        screen_y: screen_y.round() as u32,
        screen_w: screen_w.round().max(1.0) as u32,
        screen_h: screen_h.round().max(1.0) as u32,
        toolbar_btns,
    }
}

fn default_window_for_device(dev_w: u32, dev_h: u32, zoom: f32, show_bezel: bool) -> (u32, u32) {
    let pad = if show_bezel {
        BEZEL_PAD + BEZEL_OUTER_MARGIN
    } else {
        0
    };
    let sw = ((dev_w as f32) * zoom).round().max(200.0) as u32;
    let sh = ((dev_h as f32) * zoom).round().max(240.0) as u32;
    ((sw + pad * 2).max(400), TOOLBAR_H + sh + pad * 2)
}

#[allow(clippy::too_many_arguments)]
fn compose_simulator_frame(
    out_slot: &mut Option<gfx::Framebuffer>,
    screen: &gfx::Framebuffer,
    layout: &SimulatorLayout,
    device_name: &str,
    api_level: u32,
    show_bezel: bool,
    dark_mode: bool,
    picker_open: bool,
    tools_open: bool,
    desktop_theme: desktop::DesktopTheme,
    drop_active: bool,
    anim_scale: f32,
) {
    let colors = desktop_theme.colors();
    let scale = screen.scale;
    let pw = ((layout.win_w as f32) * scale).round().max(1.0) as u32;
    let ph = ((layout.win_h as f32) * scale).round().max(1.0) as u32;
    let out = match out_slot {
        Some(fb) if fb.width == pw && fb.height == ph && (fb.scale - scale).abs() < 0.001 => fb,
        slot => slot.insert(gfx::Framebuffer::new_hidpi(
            layout.win_w,
            layout.win_h,
            scale,
            colors.desk,
        )),
    };

    desktop::paint_desktop(out, desktop_theme);
    desktop::draw_toolbar_background(out, desktop_theme, layout.win_w as f32, TOOLBAR_H as f32);

    // Clickable Device & SDK picker pill (Xcode Simulator style)
    let title = format!("{device_name} · API {api_level} v");
    let pill_w = (out.measure_text(&title, 10.5) + 22.0).min(162.0);
    let pill_bg = if picker_open {
        colors.accent
    } else {
        colors.button
    };
    out.fill_round_rect(8.0, 8.0, pill_w, 26.0, 13.0, pill_bg);
    out.stroke_round_rect(
        8.0,
        8.0,
        pill_w,
        26.0,
        13.0,
        0.8,
        if picker_open { 0x66FFFFFF } else { 0x26FFFFFF },
    );
    out.draw_text(
        &title,
        18.0,
        25.0,
        10.5,
        if picker_open {
            colors.accent_text
        } else {
            colors.text_primary
        },
    );

    // Compact Xcode-style Tools / Features dropdown pill
    let tx = (8.0 + pill_w + 6.0)
        .min(layout.win_w as f32 - 290.0)
        .max(118.0);
    if tx + 52.0 < layout.toolbar_btns[0].1 {
        let tbg = if tools_open {
            0xFF0D9488
        } else {
            colors.button
        };
        out.fill_round_rect(tx, 9.0, 50.0, 24.0, 12.0, tbg);
        out.stroke_round_rect(tx, 9.0, 50.0, 24.0, 12.0, 0.8, 0x26FFFFFF);
        out.draw_text(
            "Tools",
            tx + 10.0,
            24.5,
            10.0,
            if tools_open {
                0xFFFFFFFF
            } else {
                colors.text_primary
            },
        );
    }

    for (label, x0, x1) in layout.toolbar_btns {
        let active = (label == "Bezel" && show_bezel) || (label == "Theme" && !dark_mode);
        let bg = if active {
            colors.button_active
        } else {
            colors.button
        };
        out.fill_round_rect(x0, 9.0, x1 - x0, 24.0, 12.0, bg);
        out.stroke_round_rect(
            x0,
            9.0,
            x1 - x0,
            24.0,
            12.0,
            0.8,
            if active { 0x66FFFFFF } else { 0x22FFFFFF },
        );
        let tw = out.measure_text(label, 10.0);
        out.draw_text(
            label,
            x0 + (x1 - x0 - tw) * 0.5,
            24.5,
            10.0,
            if active {
                colors.accent_text
            } else {
                colors.text_primary
            },
        );
    }

    // Rotation animation shrinks the whole device around its center.
    let anim = anim_scale.clamp(0.85, 1.0);
    let dev_cx = layout.screen_x as f32 + layout.screen_w as f32 * 0.5;
    let dev_cy = layout.screen_y as f32 + layout.screen_h as f32 * 0.5;
    let scr_w = layout.screen_w as f32 * anim;
    let scr_h = layout.screen_h as f32 * anim;
    let scr_x = dev_cx - scr_w * 0.5;
    let scr_y = dev_cy - scr_h * 0.5;
    if show_bezel {
        let bx = scr_x - BEZEL_PAD as f32 * anim;
        let by = scr_y - BEZEL_PAD as f32 * anim;
        let bw = scr_w + BEZEL_PAD as f32 * 2.0 * anim;
        let bh = scr_h + BEZEL_PAD as f32 * 2.0 * anim;
        desktop::draw_soft_shadow(
            out,
            desktop::DesktopRect {
                x: bx,
                y: by + 6.0,
                w: bw,
                h: bh,
            },
            34.0,
            0.55,
        );
        out.fill_round_rect(bx - 3.5, by + bh * 0.16, 4.5, 32.0, 2.0, 0xFF525B6B);
        out.fill_round_rect(bx - 3.5, by + bh * 0.24, 4.5, 52.0, 2.0, 0xFF525B6B);
        out.fill_round_rect(bx + bw - 1.0, by + bh * 0.22, 4.5, 58.0, 2.0, 0xFF525B6B);
        out.fill_round_rect(bx, by, bw, bh, 32.0, colors.bezel_outer);
        out.stroke_round_rect(bx, by, bw, bh, 32.0, 1.0, 0x44FFFFFF);
        out.fill_round_rect(
            bx + 3.0,
            by + 3.0,
            bw - 6.0,
            bh - 6.0,
            29.0,
            colors.bezel_inner,
        );
        out.stroke_round_rect(
            bx + 3.0,
            by + 3.0,
            bw - 6.0,
            bh - 6.0,
            29.0,
            0.8,
            0x1FFFFFFF,
        );
        out.blit_rounded_scaled(screen, scr_x, scr_y, scr_w, scr_h, 22.0);
        out.stroke_round_rect(scr_x, scr_y, scr_w, scr_h, 22.0, 0.8, 0x26FFFFFF);
        // Generic punch-hole front camera, centered near the top edge.
        if scr_w < scr_h {
            desktop::draw_punch_hole_camera(out, dev_cx, scr_y + 14.0 * anim, 5.0 * anim);
        }
    } else {
        out.blit_rounded_scaled(screen, scr_x, scr_y, scr_w, scr_h, 0.0);
    }

    if picker_open {
        let total_h = 26.0
            + DEVICE_PRESETS.len() as f32 * PICKER_ROW_H
            + 26.0
            + SDK_PRESETS.len() as f32 * PICKER_ROW_H
            + 12.0;
        out.fill_round_rect_alpha(
            PICKER_X + 2.0,
            PICKER_Y + 4.0,
            PICKER_W,
            total_h,
            14.0,
            0x77000000,
        );
        out.fill_round_rect_alpha(PICKER_X, PICKER_Y, PICKER_W, total_h, 14.0, colors.panel);
        out.stroke_round_rect(PICKER_X, PICKER_Y, PICKER_W, total_h, 14.0, 1.0, 0x33FFFFFF);

        let mut y = PICKER_Y + 6.0;
        out.draw_text("DEVICE", PICKER_X + 12.0, y + 14.0, 9.5, 0xFF94A3B8);
        y += 20.0;
        for (name, w, h, _zoom) in DEVICE_PRESETS {
            let selected = name == device_name;
            if selected {
                out.fill_round_rect(
                    PICKER_X + 6.0,
                    y,
                    PICKER_W - 12.0,
                    PICKER_ROW_H - 2.0,
                    8.0,
                    0xFF6366F1,
                );
            }
            out.draw_text(
                name,
                PICKER_X + 14.0,
                y + 17.0,
                11.5,
                if selected { 0xFFFFFFFF } else { 0xFFE2E8F0 },
            );
            let dim = format!("{w}×{h}");
            let dw = out.measure_text(&dim, 10.0);
            out.draw_text(
                &dim,
                PICKER_X + PICKER_W - 14.0 - dw,
                y + 17.0,
                10.0,
                if selected { 0xCCFFFFFF } else { 0xFF64748B },
            );
            y += PICKER_ROW_H;
        }
        y += 6.0;
        out.draw_text("ANDROID SDK", PICKER_X + 12.0, y + 14.0, 9.5, 0xFF94A3B8);
        y += 20.0;
        for (api, rel) in SDK_PRESETS {
            let selected = api == api_level;
            if selected {
                out.fill_round_rect(
                    PICKER_X + 6.0,
                    y,
                    PICKER_W - 12.0,
                    PICKER_ROW_H - 2.0,
                    8.0,
                    0xFF0D9488,
                );
            }
            let lbl = format!("API {api} · {rel}");
            out.draw_text(
                &lbl,
                PICKER_X + 14.0,
                y + 17.0,
                11.5,
                if selected { 0xFFFFFFFF } else { 0xFFE2E8F0 },
            );
            y += PICKER_ROW_H;
        }
    }

    if tools_open {
        let total_h = 26.0 + TOOLS_ITEMS.len() as f32 * TOOLS_ROW_H + 8.0;
        let tx = TOOLS_X.min(layout.win_w as f32 - TOOLS_W - 8.0).max(8.0);
        out.fill_round_rect_alpha(tx + 2.0, PICKER_Y + 4.0, TOOLS_W, total_h, 14.0, 0x77000000);
        out.fill_round_rect_alpha(tx, PICKER_Y, TOOLS_W, total_h, 14.0, colors.panel);
        out.stroke_round_rect(tx, PICKER_Y, TOOLS_W, total_h, 14.0, 1.0, 0x33FFFFFF);
        out.draw_text(
            "FEATURES / I/O / DEBUG",
            tx + 12.0,
            PICKER_Y + 18.0,
            9.2,
            0xFF94A3B8,
        );
        let mut y = PICKER_Y + 26.0;
        for lbl in TOOLS_ITEMS {
            out.draw_text(lbl, tx + 12.0, y + 16.0, 11.0, 0xFFE2E8F0);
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

enum ActivePresenter {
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
    presenter: Option<ActivePresenter>,
    use_gpu: bool,
    window: Option<std::sync::Arc<winit::window::Window>>,
    composed_buf: Option<gfx::Framebuffer>,
    cursor: Option<(f64, f64)>,
    drag_start: Option<(f32, f32)>,
    press_at: Option<std::time::Instant>,
    modifiers: winit::keyboard::ModifiersState,
    show_bezel: bool,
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
}

impl BootWindowApp {
    fn layout(&self) -> SimulatorLayout {
        compute_layout_fit(
            self.win_logical_w,
            self.win_logical_h,
            self.session.width(),
            self.session.height(),
            self.show_bezel,
        )
    }

    fn sync_window_size(&mut self) {
        let (nw, nh) = default_window_for_device(
            self.session.width(),
            self.session.height(),
            self.zoom,
            self.show_bezel,
        );
        self.win_logical_w = nw;
        self.win_logical_h = nh;
        if let Some(win) = &self.window {
            let _ = win.request_inner_size(winit::dpi::LogicalSize::new(nw, nh));
            let dpr = win.scale_factor() as f32;
            self.session.set_render_scale(dpr.max(2.0));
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

    fn toggle_theme(&mut self) {
        self.session.toggle_dark_mode();
        self.desktop_theme.toggle();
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
    use_gpu: bool,
) -> Result<(), String> {
    use winit::event::{ElementState, Event, MouseButton, WindowEvent};
    use winit::event_loop::{ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};

    let init_zoom = if session.width() >= 600 { 0.52 } else { 0.72 };
    let (init_w, init_h) =
        default_window_for_device(session.width(), session.height(), init_zoom, true);
    let mut state = BootWindowApp {
        session,
        instance_dir,
        presenter: None,
        use_gpu,
        window: None,
        composed_buf: None,
        cursor: None,
        drag_start: None,
        press_at: None,
        modifiers: winit::keyboard::ModifiersState::empty(),
        show_bezel: true,
        picker_open: false,
        tools_open: false,
        dirty: true,
        zoom: init_zoom,
        win_logical_w: init_w,
        win_logical_h: init_h,
        shot_counter: 0,
        last_inbox_poll: std::time::Instant::now(),
        desktop_theme: desktop::DesktopTheme::Dark,
        zoom_preset: desktop::ZoomPreset::Fit,
        drop_overlay: desktop::DropOverlay::new(),
        reduce_motion: std::env::var_os("NYAWIT_REDUCE_MOTION").is_some(),
        rotation_anim: None,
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
                    .with_inner_size(winit::dpi::LogicalSize::new(lay.win_w, lay.win_h));
                match attrs.build(elwt) {
                    Ok(window) => {
                        let window = std::sync::Arc::new(window);
                        let dpr = window.scale_factor() as f32;
                        state.session.set_render_scale(dpr.max(2.0));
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
                                .set_render_scale((scale_factor as f32).max(2.0));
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
                            if let (Some((x0, _y0)), Some(win)) =
                                (state.drag_start, state.window.as_ref())
                            {
                                let lay = state.layout();
                                let inner = win.inner_size();
                                let wx = position.x * lay.win_w as f64 / inner.width.max(1) as f64;
                                let x1 = ((wx - lay.screen_x as f64) * state.session.width() as f64
                                    / lay.screen_w.max(1) as f64)
                                    as f32;
                                let w = state.session.width() as f32;
                                if x0 < 28.0 && x1 - x0 > 10.0 {
                                    state.session.set_back_peek((x1 - x0) / 90.0, true);
                                    state.dirty = true;
                                } else if x0 > w - 28.0 && x0 - x1 > 10.0 {
                                    state.session.set_back_peek((x0 - x1) / 90.0, false);
                                    state.dirty = true;
                                }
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
                                let wx = cx * lay.win_w as f64 / inner.width.max(1) as f64;
                                let wy = cy * lay.win_h as f64 / inner.height.max(1) as f64;

                                if state.tools_open {
                                    let tx = TOOLS_X.min(lay.win_w as f32 - TOOLS_W - 8.0).max(8.0);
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
                                                "Hello from Tools panel!",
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
                                                let _ = spawn_new_simulator(&state.instance_dir);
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
                                            if let Some(&(name, dw, dh, dz)) =
                                                DEVICE_PRESETS.get(idx)
                                            {
                                                let api = state.session.api_level();
                                                state.session.set_device_info(name, api);
                                                state.session.set_size(dw, dh);
                                                state.zoom = dz;
                                                state.sync_window_size();
                                                state
                                                    .session
                                                    .show_toast(format!("{name} ({dw}×{dh})"));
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
                                } else if wy < TOOLBAR_H as f64 {
                                    let pill_w = 162.0f64;
                                    let tx = (8.0 + pill_w + 6.0)
                                        .min(lay.win_w as f64 - 290.0)
                                        .max(118.0);
                                    if (8.0..=168.0).contains(&wx) {
                                        state.picker_open = true;
                                        state.tools_open = false;
                                    } else if wx >= tx && wx <= tx + 52.0 {
                                        state.tools_open = !state.tools_open;
                                        state.picker_open = false;
                                    } else {
                                        for (label, x0, x1) in lay.toolbar_btns {
                                            if wx >= x0 as f64 && wx <= x1 as f64 {
                                                match label {
                                                    "Home" => state.session.press_home(),
                                                    "Rot" => state.rotate(),
                                                    "Zoom" => state.cycle_zoom_preset(),
                                                    "Theme" => state.toggle_theme(),
                                                    "Bezel" => {
                                                        state.show_bezel = !state.show_bezel;
                                                        state.sync_window_size();
                                                    }
                                                    "Shot" => state.take_screenshot(),
                                                    _ => {}
                                                }
                                                break;
                                            }
                                        }
                                    }
                                    state.dirty = true;
                                } else {
                                    // Check clickable hardware bezel buttons (Volume Up/Down left, Power right)
                                    let bx = lay.screen_x as f64 - BEZEL_PAD as f64;
                                    let by = lay.screen_y as f64 - BEZEL_PAD as f64;
                                    let bw = (lay.screen_w + BEZEL_PAD * 2) as f64;
                                    let bh = (lay.screen_h + BEZEL_PAD * 2) as f64;
                                    if state.show_bezel && wx >= bx - 10.0 && wx <= bx + 4.0 {
                                        if wy >= by + bh * 0.14 && wy <= by + bh * 0.22 {
                                            state.session.volume_up();
                                            state.dirty = true;
                                            return;
                                        }
                                        if wy >= by + bh * 0.23 && wy <= by + bh * 0.34 {
                                            state.session.volume_down();
                                            state.dirty = true;
                                            return;
                                        }
                                    }
                                    if state.show_bezel
                                        && wx >= bx + bw - 4.0
                                        && wx <= bx + bw + 10.0
                                        && wy >= by + bh * 0.20
                                        && wy <= by + bh * 0.33
                                    {
                                        state.session.toggle_power_lock();
                                        state.dirty = true;
                                        return;
                                    }

                                    // Start tracking press inside device screen (tap vs drag/swipe gesture)
                                    let sx = (wx - lay.screen_x as f64)
                                        * state.session.width() as f64
                                        / lay.screen_w.max(1) as f64;
                                    let sy = (wy - lay.screen_y as f64)
                                        * state.session.height() as f64
                                        / lay.screen_h.max(1) as f64;
                                    if sx >= 0.0
                                        && sy >= 0.0
                                        && sx <= state.session.width() as f64
                                        && sy <= state.session.height() as f64
                                    {
                                        state.drag_start = Some((sx as f32, sy as f32));
                                        state.press_at = Some(std::time::Instant::now());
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
                                let wx = cx * lay.win_w as f64 / inner.width.max(1) as f64;
                                let wy = cy * lay.win_h as f64 / inner.height.max(1) as f64;
                                let x1 = ((wx - lay.screen_x as f64) * state.session.width() as f64
                                    / lay.screen_w.max(1) as f64)
                                    as f32;
                                let y1 = ((wy - lay.screen_y as f64)
                                    * state.session.height() as f64
                                    / lay.screen_h.max(1) as f64)
                                    as f32;
                                let dist = (x1 - x0).hypot(y1 - y0);
                                let held_ms =
                                    state.press_at.take().map_or(0, |t| t.elapsed().as_millis());
                                let prev_w = state.session.width();
                                let prev_h = state.session.height();
                                if state.modifiers.alt_key() && dist >= 10.0 {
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
                                        state.toggle_theme()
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
                            let dark_mode = state.session.is_dark_mode();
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
                            let max_dim = lay.win_w.max(lay.win_h).max(1) as f32;
                            let desired_scale = state
                                .window
                                .as_ref()
                                .map(|w| (w.scale_factor() as f32).max(2.0))
                                .unwrap_or(2.0);
                            let safe_scale = desired_scale.min(2048.0 / max_dim).max(1.0);
                            state.session.set_render_scale(safe_scale);
                            match state.session.draw_frame() {
                                Ok(screen_fb) => {
                                    compose_simulator_frame(
                                        &mut state.composed_buf,
                                        screen_fb,
                                        &lay,
                                        &dev_name,
                                        api_level,
                                        show_bezel,
                                        dark_mode,
                                        picker_open,
                                        tools_open,
                                        desktop_theme,
                                        drop_active,
                                        anim_scale,
                                    );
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
                    if state.last_inbox_poll.elapsed().as_millis() >= 1000 {
                        state.last_inbox_poll = std::time::Instant::now();
                        if state.session.poll_inbox() || state.session.minute_changed() {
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
                            std::time::Instant::now() + std::time::Duration::from_millis(1500),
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
    let state_path = std::path::Path::new(&instance_dir).join("state.conf");
    let mut sensors = engine::sensors::SensorState::default();
    let (dark, vol) = sensors.load_from(&state_path);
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
    let state_path = std::path::Path::new(&instance_dir).join("state.conf");
    let mut sensors = engine::sensors::SensorState::default();
    let (dark, vol) = sensors.load_from(&state_path);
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
    let state_path = std::path::Path::new(&instance_dir).join("state.conf");
    let mut sensors = engine::sensors::SensorState::default();
    let (dark, vol) = sensors.load_from(&state_path);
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
    let (instance_dir, _) = parse_instance_flag(args);
    spawn_new_simulator(std::path::Path::new(&instance_dir)).map_err(MainError::Failure)
}

fn spawn_new_simulator(base_dir: &std::path::Path) -> Result<(), String> {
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
        screen.fill_aurora_wallpaper(true);
        screen.draw_text("9:41", 24.0, 34.0, 15.0, 0xFFFFFFFF);
        let layout = super::compute_layout_fit(460, 820, 412, 915, true);
        let mut out = None;
        super::compose_simulator_frame(
            &mut out,
            &screen,
            &layout,
            "Nyawit Phone",
            35,
            true,
            true,
            false,
            false,
            super::desktop::DesktopTheme::Dark,
            false,
            1.0,
        );
        let fb = out.expect("composed frame");
        std::fs::write(&path, fb.encode_png().expect("png")).expect("write shot");
    }
}
