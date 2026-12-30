//! `nyctl` â€” NyawitDroid CLI.
//!
//! Fase 0 surface: `run` a DEX file's `main` in our own interpreter and
//! `dump` a DEX file's structure. Later phases add `inspect` (APK),
//! `image`/`device`/`boot` (plan sections 2.3, 5).

use std::io::Write;
use std::process::ExitCode;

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
  nyctl run <file.dex> [ClassName]   run <class>.main(String[]) in the NyawitDroid VM
                                     --framework <framework.dex> load framework DEX first
  nyctl dump <file.dex>              print DEX structure (strings/types/methods/code)
  nyctl inspect <file.apk>           print APK manifest/resource summary
  nyctl device list|create|clone|rename|erase|delete [--devices-dir <dir>]
  nyctl image list|install|uninstall [--images-dir <dir>] [--framework <framework.dex>]
  nyctl adb [--bind 127.0.0.1:5555] [--framework <framework.dex>] [--instance-dir <dir>]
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
        script: None,
        screenshot: None,
        width: 360,
        height: 640,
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
    session.set_render_scale(2.0);
    if let Some(apk_path) = &opts.apk {
        let apk_bytes = std::fs::read(apk_path)?;
        let activity = session.launch_apk(apk_bytes)?;
        println!("launched {activity}");
    }
    run_window(session, instance_dir).map_err(MainError::Failure)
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
    toolbar_btns: [(&'static str, f32, f32); 5],
}

fn compute_layout(screen_w: u32, screen_h: u32, show_bezel: bool) -> SimulatorLayout {
    let pad = if show_bezel {
        BEZEL_PAD + BEZEL_OUTER_MARGIN
    } else {
        0
    };
    let win_w = screen_w + pad * 2;
    let win_h = TOOLBAR_H + screen_h + pad * 2;
    let labels = ["Home", "Rot", "Theme", "Bezel", "Shot"];
    let btn_w = 46.0f32;
    let gap = 5.0f32;
    let total = labels.len() as f32 * btn_w + (labels.len() as f32 - 1.0) * gap;
    let mut x = (win_w as f32 - total - 10.0).max(120.0);
    let mut toolbar_btns = [("Home", 0.0, 0.0); 5];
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

fn compose_simulator_frame(
    screen: &gfx::Framebuffer,
    layout: &SimulatorLayout,
    device_name: &str,
    api_level: u32,
    show_bezel: bool,
    dark_mode: bool,
) -> gfx::Framebuffer {
    let scale = screen.scale;
    let mut out = gfx::Framebuffer::new_hidpi(layout.win_w, layout.win_h, scale, 0xFF13151B);
    // Crisp top Simulator Toolbar (Material 3 / Xcode Simulator hybrid).
    out.fill_rect(0.0, 0.0, layout.win_w as f32, TOOLBAR_H as f32, 0xFF1C1F27);
    out.fill_rect(
        0.0,
        TOOLBAR_H as f32 - 1.0,
        layout.win_w as f32,
        TOOLBAR_H as f32,
        0xFF2E3443,
    );
    let title = format!("{device_name} · API {api_level}");
    out.draw_text(&title, 12.0, 26.0, 12.0, 0xFFF1F5F9);
    for (label, x0, x1) in layout.toolbar_btns {
        let active = (label == "Bezel" && show_bezel) || (label == "Theme" && !dark_mode);
        let bg = if active { 0xFF6366F1 } else { 0xFF2B313F };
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
        out.draw_text(label, x0 + (x1 - x0 - tw) * 0.5, 24.5, 10.0, 0xFFFFFFFF);
    }

    if show_bezel {
        let bx = BEZEL_OUTER_MARGIN as f32;
        let by = (TOOLBAR_H + BEZEL_OUTER_MARGIN) as f32;
        let bw = (layout.screen_w + BEZEL_PAD * 2) as f32;
        let bh = (layout.screen_h + BEZEL_PAD * 2) as f32;
        // Soft chassis drop shadow
        out.fill_round_rect_alpha(bx + 2.0, by + 6.0, bw, bh, 38.0, 0x55000000);
        // Side hardware buttons (volume rocker left, power button right).
        out.fill_round_rect(bx - 3.5, by + 90.0, 4.5, 34.0, 2.0, 0xFF525B6B);
        out.fill_round_rect(bx - 3.5, by + 134.0, 4.5, 56.0, 2.0, 0xFF525B6B);
        out.fill_round_rect(bx + bw - 1.0, by + 124.0, 4.5, 62.0, 2.0, 0xFF525B6B);
        // Multi-ring anodized titanium chassis + inner dark glass bezel + specular rim.
        out.fill_round_rect(bx, by, bw, bh, 36.0, 0xFF3E4554);
        out.stroke_round_rect(bx, by, bw, bh, 36.0, 1.0, 0x44FFFFFF);
        out.fill_round_rect(bx + 3.0, by + 3.0, bw - 6.0, bh - 6.0, 33.0, 0xFF0A0C10);
        out.stroke_round_rect(
            bx + 3.0,
            by + 3.0,
            bw - 6.0,
            bh - 6.0,
            33.0,
            0.8,
            0x1FFFFFFF,
        );
        out.blit_rounded(screen, layout.screen_x as f32, layout.screen_y as f32, 24.0);
        out.stroke_round_rect(
            layout.screen_x as f32,
            layout.screen_y as f32,
            layout.screen_w as f32,
            layout.screen_h as f32,
            24.0,
            0.8,
            0x26FFFFFF,
        );
    } else {
        out.blit_rounded(screen, layout.screen_x as f32, layout.screen_y as f32, 0.0);
    }
    out
}

struct BootWindowApp {
    session: engine::DeviceSession<std::io::Stdout>,
    instance_dir: std::path::PathBuf,
    presenter: Option<gfx::GpuPresenter>,
    window: Option<std::sync::Arc<winit::window::Window>>,
    cursor: Option<(f64, f64)>,
    show_bezel: bool,
    shot_counter: u32,
    fps_started: std::time::Instant,
    fps_frames: u32,
}

impl BootWindowApp {
    fn layout(&self) -> SimulatorLayout {
        compute_layout(self.session.width(), self.session.height(), self.show_bezel)
    }

    fn sync_window_size(&mut self) {
        let lay = self.layout();
        if let Some(win) = &self.window {
            let _ = win.request_inner_size(winit::dpi::LogicalSize::new(lay.win_w, lay.win_h));
            let dpr = win.scale_factor() as f32;
            self.session.set_render_scale(dpr.max(2.0));
            let phys = win.inner_size();
            if let Some(p) = &mut self.presenter {
                p.resize(phys.width, phys.height);
            }
        }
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
    }
}

fn run_window(
    session: engine::DeviceSession<std::io::Stdout>,
    instance_dir: std::path::PathBuf,
) -> Result<(), String> {
    use winit::event::{ElementState, Event, MouseButton, WindowEvent};
    use winit::event_loop::{ControlFlow, EventLoop};
    use winit::keyboard::{KeyCode, PhysicalKey};

    let mut state = BootWindowApp {
        session,
        instance_dir,
        presenter: None,
        window: None,
        cursor: None,
        show_bezel: true,
        shot_counter: 0,
        fps_started: std::time::Instant::now(),
        fps_frames: 0,
    };

    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Poll);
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
                        state.presenter =
                            match gfx::GpuPresenter::new(window.clone(), phys.width, phys.height)
                            {
                                Ok(p) => Some(p),
                                Err(e) => {
                                    eprintln!("GPU presenter unavailable: {e}");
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
                            if let Some(p) = &mut state.presenter {
                                p.resize(size.width, size.height);
                            }
                        }
                        WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                            state
                                .session
                                .set_render_scale((scale_factor as f32).max(2.0));
                        }
                        WindowEvent::DroppedFile(path) => {
                            if path
                                .extension()
                                .is_some_and(|e| e.eq_ignore_ascii_case("apk"))
                            {
                                match engine::install_apk(&state.instance_dir, &path) {
                                    Ok(info) => {
                                        if let Ok(bytes) = std::fs::read(&path) {
                                            let pkg = info.package.clone();
                                            state.session.add_installed(engine::InstalledApp {
                                                info,
                                                apk_bytes: bytes.clone(),
                                            });
                                            let _ = state.session.launch_apk(bytes);
                                            state.session.show_toast(format!("Installed {pkg}"));
                                            println!("installed via drop: {pkg}");
                                        }
                                    }
                                    Err(e) => {
                                        eprintln!("drop install failed: {e}");
                                        state.session.show_toast("Invalid APK");
                                    }
                                }
                            } else {
                                state.session.show_toast("Drop an .apk file");
                            }
                        }
                        WindowEvent::CursorMoved { position, .. } => {
                            state.cursor = Some((position.x, position.y));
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

                                // Top simulator toolbar clicks
                                if wy < TOOLBAR_H as f64 {
                                    for (label, x0, x1) in lay.toolbar_btns {
                                        if wx >= x0 as f64 && wx <= x1 as f64 {
                                            match label {
                                                "Home" => state.session.press_home(),
                                                "Rot" => {
                                                    state.session.toggle_orientation();
                                                    state.sync_window_size();
                                                }
                                                "Theme" => state.session.toggle_dark_mode(),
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
                                } else {
                                    // Map into device screen coordinates
                                    let sx = wx - lay.screen_x as f64;
                                    let sy = wy - lay.screen_y as f64;
                                    if sx >= 0.0
                                        && sy >= 0.0
                                        && sx <= lay.screen_w as f64
                                        && sy <= lay.screen_h as f64
                                    {
                                        if let Err(e) = state.session.tap(sx as f32, sy as f32) {
                                            eprintln!("tap failed: {e}");
                                        }
                                    }
                                }
                            }
                        }
                        WindowEvent::KeyboardInput { event, .. }
                            if event.state == ElementState::Pressed =>
                        {
                            if let PhysicalKey::Code(code) = event.physical_key {
                                match code {
                                    KeyCode::Escape => {
                                        if let Err(e) = state.session.press_back() {
                                            eprintln!("back failed: {e}");
                                        }
                                    }
                                    KeyCode::KeyH | KeyCode::Home => state.session.press_home(),
                                    KeyCode::KeyR => {
                                        state.session.toggle_orientation();
                                        state.sync_window_size();
                                    }
                                    KeyCode::KeyD => state.session.toggle_dark_mode(),
                                    KeyCode::KeyB => {
                                        state.show_bezel = !state.show_bezel;
                                        state.sync_window_size();
                                    }
                                    KeyCode::KeyS => state.take_screenshot(),
                                    _ => {}
                                }
                            }
                        }
                        WindowEvent::RedrawRequested => {
                            let frame_start = std::time::Instant::now();
                            let lay = state.layout();
                            let dev_name = state.session.device_name().to_owned();
                            let api_level = state.session.api_level();
                            let show_bezel = state.show_bezel;
                            let dark_mode = state.session.is_dark_mode();
                            match state.session.draw_frame() {
                                Ok(screen_fb) => {
                                    let composed = compose_simulator_frame(
                                        screen_fb, &lay, &dev_name, api_level, show_bezel,
                                        dark_mode,
                                    );
                                    state.fps_frames += 1;
                                    if state.fps_frames >= 60 {
                                        let elapsed = state.fps_started.elapsed().as_secs_f64();
                                        println!(
                                            "fps: {:.1} (last frame {:.2} ms)",
                                            state.fps_frames as f64 / elapsed.max(0.001),
                                            frame_start.elapsed().as_secs_f64() * 1000.0
                                        );
                                        state.fps_started = std::time::Instant::now();
                                        state.fps_frames = 0;
                                    }
                                    if let Some(p) = &mut state.presenter {
                                        if let Err(e) = p.present(&composed) {
                                            eprintln!("present failed: {e}");
                                        }
                                    }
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
                    if let Some(win) = &state.window {
                        win.request_redraw();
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
