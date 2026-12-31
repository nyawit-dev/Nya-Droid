pub mod protocol;

use engine::DeviceSession;
use protocol::{
    cmd_name, read_packet, write_packet, A_AUTH, A_CLSE, A_CNXN, A_OKAY, A_OPEN, A_WRTE, MAXDATA,
    VERSION,
};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

pub struct AdbConfig {
    pub bind: String,
    pub device_name: String,
    pub framework_dex: PathBuf,
    pub instance_dir: PathBuf,
    pub width: i32,
    pub height: i32,
    /// Android API level reported in the CNXN banner
    /// (`ro.build.version.sdk`), so host tools show the same
    /// Android version as the booted device definition.
    pub api_level: u32,
}

impl Default for AdbConfig {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:5555".into(),
            device_name: "NyawitDroid".into(),
            framework_dex: PathBuf::from("framework/framework.dex"),
            instance_dir: PathBuf::from(".nyawit/default"),
            width: 360,
            height: 720,
            api_level: 33,
        }
    }
}

struct Shared {
    session: Mutex<Option<DeviceSession<Vec<u8>>>>,
    logs: Mutex<Vec<String>>,
    config: AdbConfig,
    next_local_id: AtomicU32,
}

impl Shared {
    fn log(&self, msg: impl Into<String>) {
        let line = msg.into();
        eprintln!("[adb] {line}");
        let mut logs = self.logs.lock().unwrap();
        logs.push(line);
        if logs.len() > 2000 {
            let drain = logs.len() - 2000;
            logs.drain(0..drain);
        }
    }

    fn _take_logs(&self) -> String {
        let logs = self.logs.lock().unwrap();
        logs.join("\n")
    }

    fn drain_logs(&self) -> String {
        let mut logs = self.logs.lock().unwrap();
        let out = logs.join("\n");
        logs.clear();
        out
    }
}

#[derive(Clone)]
struct ConnWriter {
    stream: Rc<Mutex<TcpStream>>,
}

impl ConnWriter {
    fn send(&self, cmd: u32, arg0: u32, arg1: u32, payload: &[u8]) -> std::io::Result<()> {
        let mut s = self.stream.lock().unwrap();
        write_packet(&mut *s, cmd, arg0, arg1, payload)
    }
}

pub fn serve(config: AdbConfig) -> std::io::Result<()> {
    let listener = TcpListener::bind(&config.bind)?;
    serve_with_listener(listener, config)
}

/// Serve ADB over an already-bound `TcpListener` (eliminates TOCTOU port races
/// when spawning multiple simulator instances in parallel).
pub fn serve_with_listener(listener: TcpListener, config: AdbConfig) -> std::io::Result<()> {
    eprintln!("[adb] listening on {}", config.bind);
    let shared = Rc::new(Shared {
        session: Mutex::new(None),
        logs: Mutex::new(Vec::new()),
        next_local_id: AtomicU32::new(1),
        config,
    });

    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                let sh = shared.clone();
                if let Err(e) = handle_connection(stream, sh.clone()) {
                    sh.log(format!("connection ended: {e}"));
                }
            }
            Err(e) => {
                eprintln!("[adb] accept error: {e}");
            }
        }
    }
    Ok(())
}

/// Append one live command for the running GUI `DeviceSession` to pick up
/// immediately from `<instance_dir>/inbox/adb_commands.queue`.
fn queue_live_adb(shared: &Shared, line: &str) {
    use std::io::Write;
    let inbox = shared.config.instance_dir.join("inbox");
    if std::fs::create_dir_all(&inbox).is_ok() {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(inbox.join("adb_commands.queue"))
        {
            let _ = writeln!(f, "{line}");
        }
    }
}

fn queue_open_url(shared: &Shared, uri: &str) {
    use std::io::Write;
    let inbox = shared.config.instance_dir.join("inbox");
    if std::fs::create_dir_all(&inbox).is_ok() {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(inbox.join("openurl.queue"))
        {
            let _ = writeln!(f, "{uri}");
        }
    }
}

fn handle_connection(mut stream: TcpStream, shared: Rc<Shared>) -> std::io::Result<()> {
    stream.set_nodelay(true).ok();
    let (hdr, payload) = read_packet(&mut stream)?;
    if hdr.cmd != A_CNXN {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("expected CNXN, got {}", cmd_name(hdr.cmd)),
        ));
    }
    let peer = String::from_utf8_lossy(&payload).into_owned();
    shared.log(format!("CNXN from host: {peer}"));

    let (product_code, _) = device_identity(&shared.config.device_name);
    let banner = format!(
        "device::ro.product.name={product_code};ro.product.model={};ro.product.device={product_code};ro.build.version.sdk={};features=cmd",
        shared.config.device_name, shared.config.api_level
    );
    let mut banner_bytes = banner.into_bytes();
    banner_bytes.push(0);
    write_packet(&mut stream, A_CNXN, VERSION, MAXDATA, &banner_bytes)?;

    let writer = ConnWriter {
        stream: Rc::new(Mutex::new(stream.try_clone()?)),
    };
    let mut read_stream = stream;

    loop {
        let (hdr, payload) = match read_packet(&mut read_stream) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        match hdr.cmd {
            A_OPEN => {
                let remote_id = hdr.arg0;
                let local_id = shared.next_local_id.fetch_add(1, Ordering::Relaxed);
                let name = String::from_utf8_lossy(&payload);
                let name = name.trim_end_matches('\0').to_string();
                shared.log(format!(
                    "OPEN local={local_id} remote={remote_id} service={name}"
                ));
                writer.send(A_OKAY, local_id, remote_id, &[])?;
                if name == "sync:" {
                    if let Err(e) =
                        handle_sync_inline(local_id, remote_id, &mut read_stream, &writer, &shared)
                    {
                        shared.log(format!("sync error: {e}"));
                        let _ = writer.send(A_CLSE, local_id, remote_id, &[]);
                    }
                } else if is_streaming_install(&name) {
                    if let Err(e) = handle_streaming_install(
                        &name,
                        local_id,
                        remote_id,
                        &mut read_stream,
                        &writer,
                        &shared,
                    ) {
                        shared.log(format!("install error: {e}"));
                        let _ = writer.send(
                            A_WRTE,
                            local_id,
                            remote_id,
                            format!("Failure [{e}]\n").as_bytes(),
                        );
                        let _ = writer.send(A_CLSE, local_id, remote_id, &[]);
                    } else {
                        let _ = writer.send(A_CLSE, local_id, remote_id, &[]);
                    }
                } else {
                    let w = writer.clone();
                    let sh = shared.clone();
                    if let Err(e) =
                        handle_service(&name, local_id, remote_id, w.clone(), sh.clone())
                    {
                        sh.log(format!("service {name} error: {e}"));
                    }
                    let _ = w.send(A_CLSE, local_id, remote_id, &[]);
                }
            }
            A_OKAY | A_WRTE | A_CLSE | A_AUTH => {
                // WRTE/CLSE for inline-handled streams would be consumed inside handler;
                // anything reaching here is ignored (MVP).
            }
            other => {
                shared.log(format!("unknown packet {}", cmd_name(other)));
            }
        }
    }
}

fn handle_service(
    name: &str,
    local_id: u32,
    remote_id: u32,
    w: ConnWriter,
    shared: Rc<Shared>,
) -> std::io::Result<()> {
    if let Some(cmd) = name.strip_prefix("shell:") {
        let out = run_shell_command(cmd, &shared);
        send_wrte_chunks(&w, local_id, remote_id, &out)?;
        return Ok(());
    }
    if let Some(cmd) = name.strip_prefix("exec:") {
        let out = run_shell_command(cmd, &shared);
        send_wrte_chunks(&w, local_id, remote_id, &out)?;
        return Ok(());
    }
    // sync is handled inline in the connection loop
    let msg = format!("Unknown service: {name}\n");
    send_wrte_chunks(&w, local_id, remote_id, msg.as_bytes())?;
    Ok(())
}

fn send_wrte_chunks(
    w: &ConnWriter,
    local_id: u32,
    remote_id: u32,
    data: &[u8],
) -> std::io::Result<()> {
    if data.is_empty() {
        return Ok(());
    }
    for chunk in data.chunks(MAXDATA as usize) {
        w.send(A_WRTE, local_id, remote_id, chunk)?;
        // small pacing not needed; client sends OKAY but we don't read per-stream here
    }
    Ok(())
}

fn run_shell_command(cmd: &str, shared: &Rc<Shared>) -> Vec<u8> {
    let cmd = cmd
        .trim_matches(|c| c == '\0' || c == '\r' || c == '\n')
        .trim();
    let normalized: String = cmd.chars().filter(|c| *c != '\'' && *c != '"').collect();
    shared.log(format!("shell: {cmd}"));
    if cmd.is_empty() {
        return b"NyawitDroid shell\r\n".to_vec();
    }
    if normalized.starts_with("screencap") && normalized.contains("-p") {
        return cmd_screencap(shared);
    }
    let out = match_shell(&normalized, shared);
    out.into_bytes()
}

fn match_shell(cmd: &str, shared: &Rc<Shared>) -> String {
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    if parts.is_empty() {
        return String::new();
    }
    // handle compound shell like: export ANDROID_LOG_TAGS=""; exec logcat -d
    if cmd.contains("logcat") {
        let wants_clear = cmd.contains(" -c") || cmd.contains(" -c\n");
        let logs = if wants_clear {
            shared.drain_logs();
            String::new()
        } else {
            shared.drain_logs()
        };
        return if logs.is_empty() {
            String::new()
        } else {
            format!("{logs}\n")
        };
    }
    match parts[0] {
        "echo" => {
            let rest = cmd.strip_prefix("echo").unwrap_or("").trim();
            format!("{rest}\n")
        }
        "getprop" => cmd_getprop(&parts, shared),
        "pm" => cmd_pm(&parts, cmd, shared),
        "cmd" => {
            // cmd package ... / cmd activity ...
            if parts.len() >= 2 && parts[1] == "package" {
                return cmd_pm(&parts[1..], cmd, shared);
            }
            if parts.len() >= 2 && parts[1] == "activity" {
                return cmd_am(&parts[1..], cmd, shared);
            }
            format!("cmd: unsupported: {cmd}\n")
        }
        "am" => cmd_am(&parts, cmd, shared),
        "wm" => cmd_wm(&parts, shared),
        "dumpsys" => cmd_dumpsys(&parts, shared),
        "input" => cmd_input(&parts, cmd, shared),
        "settings" => cmd_settings(&parts, shared),
        "logcat" => cmd_logcat(shared),
        "ls" => {
            let path = parts.get(1).copied().unwrap_or("/");
            format!("ls: {path}: (virtual)\n")
        }
        "id" | "whoami" => "uid=2000(shell) gid=2000(shell)\n".to_string(),
        _ => format!("/system/bin/sh: {cmd}: not found\n"),
    }
}

fn device_identity(device_name: &str) -> (&'static str, &'static str) {
    let lower = device_name.to_ascii_lowercase();
    if lower.contains("galaxy s24") {
        ("e1q", "samsung")
    } else if lower.contains("pixel 9 pro") {
        ("caiman", "Google")
    } else if lower.contains("pixel 9") {
        ("tokay", "Google")
    } else if lower.contains("pixel tablet") {
        ("tangorpro", "Google")
    } else if lower.contains("pixel 7") {
        ("panther", "Google")
    } else if lower.contains("galaxy") {
        ("samsung_emu", "samsung")
    } else {
        ("nyawit", "Google")
    }
}

fn cmd_logcat(shared: &Rc<Shared>) -> String {
    let cfg = &shared.config;
    format!(
        "--------- beginning of main\n\
         12-31 12:00:00.100 I/ActivityTaskManager(  100): Device ready: {} (API {}, {}x{})\n\
         12-31 12:00:00.142 D/SurfaceFlinger(  100): Active mode {}x{} @ 60Hz\n\
         12-31 12:00:00.200 I/NyawitADB(  100): Connected via virtual ADB bridge\n",
        cfg.device_name, cfg.api_level, cfg.width, cfg.height, cfg.width, cfg.height
    )
}

fn cmd_wm(parts: &[&str], shared: &Rc<Shared>) -> String {
    let cfg = &shared.config;
    match parts.get(1).copied().unwrap_or("") {
        "size" => format!("Physical size: {}x{}\n", cfg.width, cfg.height),
        "density" => {
            let dpi = if cfg.width >= 600 { 240 } else { 420 };
            format!("Physical density: {dpi}\n")
        }
        _ => "wm: expected 'size' or 'density'\n".to_string(),
    }
}

fn cmd_getprop(parts: &[&str], shared: &Rc<Shared>) -> String {
    let cfg = &shared.config;
    // Identity derived from the booted device definition, matching real
    // codenames & manufacturers so Android Studio reports clean device info
    // and split-APK ABI checks pass.
    let (codename, manufacturer) = device_identity(&cfg.device_name);
    let release = match cfg.api_level {
        30 => "11",
        31 => "12",
        32 => "12L",
        34 => "14",
        35 => "15",
        _ => "13",
    };
    let build_id = match cfg.api_level {
        30 => "RQ3A.210905.001",
        31 => "SP1A.210812.016",
        32 => "SP2A.220405.004",
        34 => "UP1A.231005.007",
        35 => "AP4A.241005.013",
        _ => "TP1A.220624.014",
    };
    let abi = match std::env::consts::ARCH {
        "aarch64" => "arm64-v8a",
        "x86" => "x86",
        "arm" => "armeabi-v7a",
        _ => "x86_64",
    };
    let (abi64, abi32) = match abi {
        "x86_64" | "arm64-v8a" => (abi, ""),
        other => ("", other),
    };
    let fingerprint = format!(
        "{}/{codename}/{codename}:{release}/{build_id}/eng.nyawit:userdebug/release-keys",
        manufacturer.to_lowercase()
    );
    let lcd_density = if cfg.width >= 600 { "240" } else { "420" };
    let get = |k: &str| -> String {
        match k {
            "ro.product.name" => codename.to_string(),
            "ro.product.model" => cfg.device_name.clone(),
            "ro.product.device" => codename.to_string(),
            "ro.product.board" => codename.to_string(),
            "ro.product.brand" => manufacturer.to_string(),
            "ro.product.manufacturer" => manufacturer.to_string(),
            "ro.product.locale" => "en-US".to_string(),
            "persist.sys.timezone" => "UTC".to_string(),
            "ro.sf.lcd_density" => lcd_density.to_string(),
            "ro.build.version.security_patch" => "2024-10-05".to_string(),
            "ro.adb.secure" => "0".to_string(),
            "ro.build.version.sdk" | "ro.build.version.sdk_full" => cfg.api_level.to_string(),
            "ro.build.version.release" => release.to_string(),
            "ro.build.version.codename" => "REL".to_string(),
            "ro.build.version.incremental" => "eng.nyawit".to_string(),
            "ro.build.id" => build_id.to_string(),
            "ro.build.display.id" => build_id.to_string(),
            "ro.build.fingerprint" => fingerprint.clone(),
            "ro.build.type" => "userdebug".to_string(),
            "ro.build.tags" => "release-keys".to_string(),
            "ro.build.host" => "nyawit".to_string(),
            "ro.build.characteristics" => "emulator".to_string(),
            "ro.kernel.qemu" => "1".to_string(),
            "ro.hardware" => "nyawit".to_string(),
            "ro.board.platform" => "nyawit".to_string(),
            "ro.soc.manufacturer" => "Nyawit".to_string(),
            "ro.soc.model" => "Nyawit Virtual Device".to_string(),
            "ro.product.cpu.abi" => abi.to_string(),
            "ro.product.cpu.abilist" => abi.to_string(),
            "ro.product.cpu.abilist64" => abi64.to_string(),
            "ro.product.cpu.abilist32" => abi32.to_string(),
            "sys.boot_completed" => "1".to_string(),
            "dev.bootcomplete" => "1".to_string(),
            "ro.debuggable" => "1".to_string(),
            "ro.serialno" | "ro.boot.serialno" => "nyawit-1".to_string(),
            _ => String::new(),
        }
    };
    if parts.len() == 1 {
        // Full dump: host tools (Android Studio) also read the ABI
        // and identity props from this form.
        let keys = [
            "ro.product.name",
            "ro.product.model",
            "ro.product.device",
            "ro.product.board",
            "ro.product.brand",
            "ro.product.manufacturer",
            "ro.product.cpu.abi",
            "ro.product.cpu.abilist",
            "ro.product.cpu.abilist64",
            "ro.product.cpu.abilist32",
            "ro.build.version.sdk",
            "ro.build.version.sdk_full",
            "ro.build.version.release",
            "ro.build.version.codename",
            "ro.build.version.incremental",
            "ro.build.id",
            "ro.build.display.id",
            "ro.build.fingerprint",
            "ro.build.type",
            "ro.build.tags",
            "ro.build.host",
            "ro.build.characteristics",
            "ro.kernel.qemu",
            "ro.hardware",
            "ro.board.platform",
            "ro.soc.manufacturer",
            "ro.soc.model",
            "sys.boot_completed",
            "dev.bootcomplete",
            "ro.debuggable",
            "ro.serialno",
            "ro.boot.serialno",
            "ro.sf.lcd_density",
            "ro.build.version.security_patch",
            "ro.product.locale",
            "ro.adb.secure",
        ];
        let mut out = String::new();
        for k in keys {
            out.push_str(&format!("[{k}]: [{}]\n", get(k)));
        }
        return out;
    }
    format!("{}\n", get(parts[1]))
}

fn ensure_session(shared: &Rc<Shared>) -> Result<(), String> {
    let mut guard = shared.session.lock().unwrap();
    if guard.is_some() {
        return Ok(());
    }
    let fw_bytes = std::fs::read(&shared.config.framework_dex).map_err(|e| e.to_string())?;
    let fw = dex::DexFile::parse(&fw_bytes).map_err(|e| e.to_string())?;
    let installed =
        engine::list_installed_apps(&shared.config.instance_dir).map_err(|e| e.to_string())?;
    let mut session = DeviceSession::new(
        Some(fw),
        installed,
        shared.config.width as u32,
        shared.config.height as u32,
        Vec::<u8>::new(),
    );
    let _ = session.draw_frame();
    *guard = Some(session);
    Ok(())
}

fn cmd_pm(parts: &[&str], full: &str, shared: &Rc<Shared>) -> String {
    // parts[0] may be "pm" or "package"
    let sub = parts.get(1).copied().unwrap_or("");
    match sub {
        "list" => {
            if parts.get(2).copied() == Some("packages") {
                if let Err(e) = ensure_session(shared) {
                    return format!("Error: {e}\n");
                }
                let guard = shared.session.lock().unwrap();
                let sess = guard.as_ref().unwrap();
                let mut out = String::new();
                for pkg in sess.installed_packages() {
                    out.push_str(&format!("package:{pkg}\n"));
                }
                return out;
            }
            String::new()
        }
        "install" | "install-create" | "install-write" | "install-commit" => {
            // find a path argument (ends with .apk or starts with /)
            let path = parts.iter().rev().find(|p| {
                p.ends_with(".apk") || p.starts_with("/data") || p.starts_with("/storage")
            });
            if sub != "install" {
                if sub == "install-create" {
                    return "Success: created install session [1]\n".into();
                }
                if sub == "install-write" {
                    return "Success: streamed 0 bytes\n".into();
                }
                if sub == "install-commit" {
                    return "Success\n".into();
                }
            }
            let Some(path) = path else {
                return format!("Failure [INSTALL_FAILED_INVALID_URI: no apk path in: {full}]\n");
            };
            match install_from_path(shared, path) {
                Ok(_pkg) => "Success\n".to_string(),
                Err(e) => format!("Failure [INSTALL_FAILED_INVALID_APK: {e}]\n"),
            }
        }
        "path" => {
            let pkg = parts.get(2).copied().unwrap_or("");
            format!("package:/data/app/{pkg}/base.apk\n")
        }
        _ => format!("pm: unknown: {full}\n"),
    }
}

fn install_from_path(shared: &Rc<Shared>, path: &str) -> Result<String, String> {
    let p = resolve_adb_path(shared, path);
    let info = engine::install_apk(&shared.config.instance_dir, &p).map_err(|e| e.to_string())?;
    ensure_session(shared)?;
    let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
    let app = engine::InstalledApp {
        info: info.clone(),
        apk_bytes: bytes,
    };
    let mut guard = shared.session.lock().unwrap();
    if let Some(sess) = guard.as_mut() {
        sess.add_installed(app);
    }
    queue_live_adb(shared, "reload_apps");
    shared.log(format!("installed package {}", info.package));
    Ok(info.package)
}

fn resolve_adb_path(shared: &Rc<Shared>, path: &str) -> PathBuf {
    if let Some(name) = path.strip_prefix("/data/local/tmp/") {
        return shared.config.instance_dir.join("tmp").join(name);
    }
    let p = PathBuf::from(path);
    if p.exists() {
        return p;
    }
    let sep = std::path::MAIN_SEPARATOR.to_string();
    shared
        .config
        .instance_dir
        .join("tmp")
        .join(path.trim_start_matches('/').replace('/', &sep))
}

fn cmd_am(parts: &[&str], full: &str, shared: &Rc<Shared>) -> String {
    // parts[0] is "am" or "activity"
    let sub = parts.get(1).copied().unwrap_or("");
    match sub {
        "start" | "start-activity" => {
            // Support VIEW intents with -d <uri> directly into the live browser.
            let mut component: Option<String> = None;
            let mut data_uri: Option<String> = None;
            let mut i = 2;
            while i < parts.len() {
                if parts[i] == "-n" && i + 1 < parts.len() {
                    component = Some(parts[i + 1].to_string());
                    i += 2;
                    continue;
                }
                if parts[i] == "-d" && i + 1 < parts.len() {
                    data_uri = Some(parts[i + 1].to_string());
                    i += 2;
                    continue;
                }
                if parts[i].contains('/') && !parts[i].starts_with('-') {
                    component = Some(parts[i].to_string());
                }
                i += 1;
            }
            if component.is_none() {
                if let Some(uri) = data_uri {
                    queue_open_url(shared, &uri);
                    return format!("Starting: Intent {{ act=VIEW dat={uri} }}\n");
                }
            }
            let Some(comp) = component else {
                return format!("Error: no component in: {full}\n");
            };
            let pkg = comp.split('/').next().unwrap_or(&comp).to_string();
            queue_live_adb(shared, &format!("launch {pkg}"));
            if let Err(e) = ensure_session(shared) {
                return format!("Error: {e}\n");
            }
            let mut guard = shared.session.lock().unwrap();
            let sess = guard.as_mut().unwrap();
            match sess.launch_package(&pkg) {
                Ok(act) => format!("Starting: Intent {{ cmp={comp} }}\nLaunched {act}\n"),
                Err(e) => format!("Error: {e}\n"),
            }
        }
        "force-stop" => "OK\n".to_string(),
        _ => format!("am: unsupported: {full}\n"),
    }
}

fn cmd_input(parts: &[&str], full: &str, shared: &Rc<Shared>) -> String {
    let sub = parts.get(1).copied().unwrap_or("");
    match sub {
        "tap" if parts.len() >= 4 => {
            queue_live_adb(shared, &format!("tap {} {}", parts[2], parts[3]));
            "OK\n".to_string()
        }
        "swipe" if parts.len() >= 6 => {
            queue_live_adb(
                shared,
                &format!("swipe {} {} {} {}", parts[2], parts[3], parts[4], parts[5]),
            );
            "OK\n".to_string()
        }
        "keyevent" if parts.len() >= 3 => {
            queue_live_adb(shared, &format!("key {}", parts[2]));
            "OK\n".to_string()
        }
        "text" => {
            let txt = full
                .split_once("text")
                .map(|(_, r)| r.trim_start())
                .unwrap_or("");
            if !txt.is_empty() {
                queue_live_adb(shared, &format!("text {txt}"));
            }
            "OK\n".to_string()
        }
        _ => format!("input: unsupported: {full}\n"),
    }
}

fn cmd_settings(parts: &[&str], shared: &Rc<Shared>) -> String {
    // Minimal support for `settings put secure ui_night_mode <1|2>`
    if parts.len() >= 5 && parts[1] == "put" && parts[3] == "ui_night_mode" {
        match parts[4] {
            "2" | "yes" | "true" => queue_live_adb(shared, "dark true"),
            "1" | "no" | "false" => queue_live_adb(shared, "dark false"),
            _ => {}
        }
    }
    "OK\n".to_string()
}

fn cmd_dumpsys(parts: &[&str], shared: &Rc<Shared>) -> String {
    let svc = parts.get(1).copied().unwrap_or("");
    match svc {
        "window" | "activity" | "activities" => {
            if let Err(e) = ensure_session(shared) {
                return format!("Error: {e}\n");
            }
            let guard = shared.session.lock().unwrap();
            let sess = guard.as_ref().unwrap();
            let act = sess.current_activity().unwrap_or("(launcher)");
            format!("mCurrentFocus=Window{{{act}}}\nmResumedActivity={act}\n")
        }
        "package" => {
            if let Err(e) = ensure_session(shared) {
                return format!("Error: {e}\n");
            }
            let guard = shared.session.lock().unwrap();
            let sess = guard.as_ref().unwrap();
            let mut out = String::new();
            for p in sess.installed_packages() {
                out.push_str(&format!("Package [{p}]\n"));
            }
            out
        }
        _ => format!("No service: {svc}\n"),
    }
}

fn cmd_screencap(shared: &Rc<Shared>) -> Vec<u8> {
    if let Err(e) = ensure_session(shared) {
        return format!("Error: {e}\n").into_bytes();
    }
    let mut guard = shared.session.lock().unwrap();
    let sess = guard.as_mut().unwrap();
    match sess.screenshot_png() {
        Ok(png) => png,
        Err(e) => format!("Error: {e}\n").into_bytes(),
    }
}

fn handle_sync_inline(
    local_id: u32,
    remote_id: u32,
    read_stream: &mut TcpStream,
    writer: &ConnWriter,
    shared: &Rc<Shared>,
) -> std::io::Result<()> {
    // Buffer for incoming sync data from WRTE packets
    let mut buf: Vec<u8> = Vec::new();
    let mut pos: usize = 0;

    let mut recv_path: Option<String> = None;
    let mut recv_file: Option<std::fs::File> = None;

    loop {
        // fill buffer if needed
        while buf.len() - pos < 8 {
            let (hdr, payload) = read_packet(read_stream)?;
            match hdr.cmd {
                A_WRTE => {
                    // acknowledge
                    writer.send(A_OKAY, local_id, remote_id, &[])?;
                    if hdr.arg0 == remote_id || hdr.arg1 == local_id {
                        buf.extend_from_slice(&payload);
                    } else {
                        // not for us, ignore
                        buf.extend_from_slice(&payload);
                    }
                }
                A_OKAY => { /* flow control */ }
                A_CLSE => {
                    // peer closed
                    if let Some(mut f) = recv_file.take() {
                        let _ = std::io::Write::flush(&mut f);
                    }
                    return Ok(());
                }
                _ => { /* ignore */ }
            }
        }

        let id = &buf[pos..pos + 4];
        let id4: [u8; 4] = id.try_into().unwrap();
        let arg = u32::from_le_bytes(buf[pos + 4..pos + 8].try_into().unwrap());
        pos += 8;
        // compact
        if pos > 65536 {
            buf.drain(0..pos);
            pos = 0;
        }

        match &id4 {
            b"SEND" => {
                // arg = length of path,mode string
                let name = read_exact_from_packets(
                    read_stream,
                    writer,
                    local_id,
                    remote_id,
                    &mut buf,
                    &mut pos,
                    arg as usize,
                )?;
                let name = String::from_utf8_lossy(&name).into_owned();
                // name is "path,mode"
                let path = name.split(',').next().unwrap_or(&name).to_string();
                shared.log(format!("sync SEND {path}"));
                let dest = resolve_adb_path(shared, &path);
                if let Some(parent) = dest.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let file = std::fs::File::create(&dest)?;
                recv_path = Some(path);
                recv_file = Some(file);
            }
            b"DATA" => {
                let data = read_exact_from_packets(
                    read_stream,
                    writer,
                    local_id,
                    remote_id,
                    &mut buf,
                    &mut pos,
                    arg as usize,
                )?;
                if let Some(f) = recv_file.as_mut() {
                    use std::io::Write as _;
                    f.write_all(&data)?;
                }
            }
            b"DONE" => {
                if let Some(mut f) = recv_file.take() {
                    use std::io::Write as _;
                    f.flush()?;
                }
                shared.log(format!("sync DONE {}", recv_path.as_deref().unwrap_or("?")));
                // respond OKAY
                let mut resp = Vec::new();
                resp.extend_from_slice(b"OKAY");
                resp.extend_from_slice(&0u32.to_le_bytes());
                send_sync_wrte(writer, local_id, remote_id, &resp)?;
                recv_path = None;
            }
            b"STAT" => {
                let path_bytes = read_exact_from_packets(
                    read_stream,
                    writer,
                    local_id,
                    remote_id,
                    &mut buf,
                    &mut pos,
                    arg as usize,
                )?;
                let path = String::from_utf8_lossy(&path_bytes).into_owned();
                let dest = resolve_adb_path(shared, &path);
                let (mode, size, mtime) = if let Ok(meta) = std::fs::metadata(&dest) {
                    (0o100644u32, meta.len() as u32, 0u32)
                } else {
                    (0u32, 0u32, 0u32)
                };
                let mut resp = Vec::new();
                resp.extend_from_slice(b"STAT");
                resp.extend_from_slice(&mode.to_le_bytes());
                resp.extend_from_slice(&size.to_le_bytes());
                resp.extend_from_slice(&mtime.to_le_bytes());
                // STAT response: "STAT" + mode + size + mtime (16 bytes)
                writer.send(A_WRTE, local_id, remote_id, &resp)?;
            }
            b"QUIT" => {
                shared.log("sync QUIT".to_string());
                writer.send(A_CLSE, local_id, remote_id, &[])?;
                return Ok(());
            }
            b"RECV" => {
                let _path_bytes = read_exact_from_packets(
                    read_stream,
                    writer,
                    local_id,
                    remote_id,
                    &mut buf,
                    &mut pos,
                    arg as usize,
                )?;
                // Not supported; send FAIL
                let msg = b"not supported";
                let mut resp = Vec::new();
                resp.extend_from_slice(b"FAIL");
                resp.extend_from_slice(&(msg.len() as u32).to_le_bytes());
                resp.extend_from_slice(msg);
                send_sync_wrte(writer, local_id, remote_id, &resp)?;
            }
            b"LIST" => {
                let _ = read_exact_from_packets(
                    read_stream,
                    writer,
                    local_id,
                    remote_id,
                    &mut buf,
                    &mut pos,
                    arg as usize,
                )?;
                let mut resp = Vec::new();
                resp.extend_from_slice(b"DONE");
                resp.extend_from_slice(&0u32.to_le_bytes());
                send_sync_wrte(writer, local_id, remote_id, &resp)?;
            }
            other => {
                let id_str = String::from_utf8_lossy(other).into_owned();
                shared.log(format!("sync unknown id {id_str} arg={arg}"));
                // try to skip arg bytes if it looks like a length
                if arg > 0 && arg < 1024 * 1024 {
                    let _ = read_exact_from_packets(
                        read_stream,
                        writer,
                        local_id,
                        remote_id,
                        &mut buf,
                        &mut pos,
                        arg as usize,
                    );
                }
            }
        }
    }
}

fn read_exact_from_packets(
    read_stream: &mut TcpStream,
    writer: &ConnWriter,
    local_id: u32,
    remote_id: u32,
    buf: &mut Vec<u8>,
    pos: &mut usize,
    n: usize,
) -> std::io::Result<Vec<u8>> {
    while buf.len() - *pos < n {
        let (hdr, payload) = read_packet(read_stream)?;
        match hdr.cmd {
            A_WRTE => {
                writer.send(A_OKAY, local_id, remote_id, &[])?;
                buf.extend_from_slice(&payload);
            }
            A_OKAY => {}
            A_CLSE => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "CLSE during sync read",
                ));
            }
            _ => {}
        }
    }
    let out = buf[*pos..*pos + n].to_vec();
    *pos += n;
    if *pos > 65536 {
        buf.drain(0..*pos);
        *pos = 0;
    }
    Ok(out)
}

fn send_sync_wrte(
    writer: &ConnWriter,
    local_id: u32,
    remote_id: u32,
    data: &[u8],
) -> std::io::Result<()> {
    writer.send(A_WRTE, local_id, remote_id, data)
}

fn is_streaming_install(name: &str) -> bool {
    let cmd = name
        .strip_prefix("exec:")
        .or_else(|| name.strip_prefix("shell:"))
        .unwrap_or("");
    cmd.contains("package") && cmd.contains("install") && cmd.contains("-S")
}

fn handle_streaming_install(
    name: &str,
    local_id: u32,
    remote_id: u32,
    read_stream: &mut TcpStream,
    writer: &ConnWriter,
    shared: &Rc<Shared>,
) -> std::io::Result<()> {
    let cmd = name
        .strip_prefix("exec:")
        .or_else(|| name.strip_prefix("shell:"))
        .unwrap_or("");
    shared.log(format!("streaming install: {cmd}"));
    // parse -S <size>
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    let mut size: usize = 0;
    let mut i = 0;
    while i < parts.len() {
        if parts[i] == "-S" && i + 1 < parts.len() {
            size = parts[i + 1].parse().unwrap_or(0);
            i += 2;
            continue;
        }
        i += 1;
    }
    if size == 0 {
        // no size; maybe session-based install, just respond success
        send_wrte_chunks(writer, local_id, remote_id, b"Success\n")?;
        return Ok(());
    }

    // read size bytes from WRTE packets
    let mut data: Vec<u8> = Vec::with_capacity(size);
    while data.len() < size {
        let (hdr, payload) = read_packet(read_stream)?;
        match hdr.cmd {
            A_WRTE => {
                writer.send(A_OKAY, local_id, remote_id, &[])?;
                data.extend_from_slice(&payload);
            }
            A_OKAY => {}
            A_CLSE => break,
            _ => {}
        }
    }
    data.truncate(size);
    shared.log(format!("streaming install received {} bytes", data.len()));

    let tmp_dir = shared.config.instance_dir.join("tmp");
    std::fs::create_dir_all(&tmp_dir)?;
    let tmp_path = tmp_dir.join("streamed-install.apk");
    std::fs::write(&tmp_path, &data)?;

    match install_from_path(shared, tmp_path.to_string_lossy().as_ref()) {
        Ok(pkg) => {
            shared.log(format!("streaming install ok: {pkg}"));
            send_wrte_chunks(writer, local_id, remote_id, b"Success\n")?;
        }
        Err(e) => {
            send_wrte_chunks(
                writer,
                local_id,
                remote_id,
                format!("Failure [{e}]\n").as_bytes(),
            )?;
        }
    }
    // drain any trailing CLSE/WRTE
    // (caller will send CLSE; client may also send CLSE)
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{
        read_packet, write_packet, A_CLSE, A_CNXN, A_OKAY, A_OPEN, A_WRTE, MAXDATA, VERSION,
    };
    use std::net::TcpStream;

    #[test]
    fn cnxn_and_shell_getprop() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let config = AdbConfig {
            bind: addr.to_string(),
            device_name: "NyawitDroid".into(),
            framework_dex: PathBuf::from("framework/framework.dex"),
            instance_dir: PathBuf::from(".tmp-fase4/test-instance"),
            width: 360,
            height: 720,
            api_level: 33,
        };
        let shared = Rc::new(Shared {
            session: Mutex::new(None),
            logs: Mutex::new(Vec::new()),
            next_local_id: AtomicU32::new(1),
            config,
        });

        let client = std::thread::spawn(move || {
            let mut s = TcpStream::connect(addr).unwrap();
            let banner = b"host::features=test\0";
            write_packet(&mut s, A_CNXN, VERSION, MAXDATA, banner).unwrap();
            let (hdr, payload) = read_packet(&mut s).unwrap();
            assert_eq!(hdr.cmd, A_CNXN);
            let text = String::from_utf8_lossy(&payload);
            assert!(text.contains("NyawitDroid"), "banner: {text}");

            write_packet(&mut s, A_OPEN, 1, 0, b"shell:getprop ro.product.model\0").unwrap();
            let (okay, _) = read_packet(&mut s).unwrap();
            assert_eq!(okay.cmd, A_OKAY);
            let mut out = Vec::new();
            loop {
                let (h, p) = read_packet(&mut s).unwrap();
                if h.cmd == A_WRTE {
                    out.extend_from_slice(&p);
                    let _ = write_packet(&mut s, A_OKAY, 1, h.arg0, &[]);
                }
                if h.cmd == A_CLSE {
                    break;
                }
            }
            String::from_utf8_lossy(&out).into_owned()
        });

        let (stream, _) = listener.accept().unwrap();
        let _ = handle_connection(stream, shared);
        let out = client.join().unwrap();
        assert!(out.contains("NyawitDroid"), "out={out}");
    }
}
