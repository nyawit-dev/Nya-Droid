//! Real Android Runtime backend (AVD / WHPX headless QEMU bridge).
//!
//! Discovers the local Android SDK (`ANDROID_SDK_ROOT` / `ANDROID_HOME` /
//! `%LOCALAPPDATA%\Android\Sdk`), installed AOSP / Google Play system images,
//! and existing AVDs (`emulator -list-avds`). Can spawn an AVD headlessly,
//! stream its screen into a [`gfx::Framebuffer`], forward touch/key/text/APK
//! installs through `adb`, and stream live `adb logcat -v time` lines into
//! NyawitDroid's `Inspektor Developer` panel.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct SdkImageInfo {
    pub api_dir: String,
    pub tag: String,
    pub abi: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct AvdInfo {
    pub name: String,
    pub api_level: u32,
    pub width: u32,
    pub height: u32,
    pub ram_mb: u32,
    pub abi: String,
    pub has_play_store: bool,
}

#[derive(Debug, Clone)]
pub struct LiveLog {
    pub level: char,
    pub tag: String,
    pub time: String,
    pub message: String,
}

/// Locate the local Android SDK directory if installed.
pub fn find_android_sdk() -> Option<PathBuf> {
    for key in ["ANDROID_SDK_ROOT", "ANDROID_HOME"] {
        if let Ok(val) = std::env::var(key) {
            let p = PathBuf::from(val);
            if p.join("platform-tools").exists() {
                return Some(p);
            }
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("Android").join("Sdk");
        if p.join("platform-tools").exists() {
            return Some(p);
        }
    }
    #[cfg(not(target_os = "windows"))]
    if let Ok(home) = std::env::var("HOME") {
        for rel in ["Android/Sdk", "Library/Android/sdk"] {
            let p = PathBuf::from(&home).join(rel);
            if p.join("platform-tools").exists() {
                return Some(p);
            }
        }
    }
    None
}

pub fn emulator_exe(sdk: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let latest = sdk.join("emulators").join("latest").join("emulator.exe");
        if latest.exists() {
            return latest;
        }
        sdk.join("emulator").join("emulator.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let latest = sdk.join("emulators").join("latest").join("emulator");
        if latest.exists() {
            return latest;
        }
        sdk.join("emulator").join("emulator")
    }
}

pub fn adb_exe(sdk: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        sdk.join("platform-tools").join("adb.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        sdk.join("platform-tools").join("adb")
    }
}

/// Scan `<sdk>/system-images/<api>/<tag>/<abi>` for installed AOSP images.
pub fn list_system_images(sdk: &Path) -> Vec<SdkImageInfo> {
    let root = sdk.join("system-images");
    let mut out = Vec::new();
    let Ok(apis) = std::fs::read_dir(&root) else {
        return out;
    };
    for api_ent in apis.flatten() {
        let api_dir = api_ent.file_name().to_string_lossy().into_owned();
        let Ok(tags) = std::fs::read_dir(api_ent.path()) else {
            continue;
        };
        for tag_ent in tags.flatten() {
            let tag = tag_ent.file_name().to_string_lossy().into_owned();
            let Ok(abis) = std::fs::read_dir(tag_ent.path()) else {
                continue;
            };
            for abi_ent in abis.flatten() {
                let p = abi_ent.path();
                if p.is_dir() {
                    out.push(SdkImageInfo {
                        api_dir: api_dir.clone(),
                        tag: tag.clone(),
                        abi: abi_ent.file_name().to_string_lossy().into_owned(),
                        path: p,
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.api_dir.cmp(&b.api_dir).then(a.tag.cmp(&b.tag)));
    out
}

/// Query `emulator -accel-check` to detect WHPX / KVM / HVF availability.
pub fn accel_status(sdk: &Path) -> String {
    let exe = emulator_exe(sdk);
    if !exe.exists() {
        return "Emulator tidak ditemukan".to_string();
    }
    match Command::new(exe).arg("-accel-check").output() {
        Ok(o) => {
            let txt = String::from_utf8_lossy(&o.stdout);
            for line in txt.lines() {
                let l = line.trim();
                if l.contains("WHPX") || l.contains("KVM") || l.contains("HVF") || l.contains("AEHD") {
                    return l.to_string();
                }
            }
            if o.status.success() {
                "Hardware Acceleration Aktif".to_string()
            } else {
                "Acceleration tidak tersedia".to_string()
            }
        }
        Err(_) => "Gagal cek akselerasi".to_string(),
    }
}

fn avd_home() -> Option<PathBuf> {
    if let Ok(v) = std::env::var("ANDROID_AVD_HOME") {
        return Some(PathBuf::from(v));
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()?;
    Some(PathBuf::from(home).join(".android").join("avd"))
}

fn parse_avd_config(name: &str) -> AvdInfo {
    let mut info = AvdInfo {
        name: name.to_string(),
        api_level: 35,
        width: 1080,
        height: 2400,
        ram_mb: 4096,
        abi: "x86_64".to_string(),
        has_play_store: false,
    };
    let Some(dir) = avd_home() else {
        return info;
    };
    let cfg = dir.join(format!("{name}.avd")).join("config.ini");
    let Ok(text) = std::fs::read_to_string(cfg) else {
        return info;
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "hw.lcd.width" => info.width = v.parse().unwrap_or(info.width),
            "hw.lcd.height" => info.height = v.parse().unwrap_or(info.height),
            "hw.ramSize" => info.ram_mb = v.parse().unwrap_or(info.ram_mb),
            "abi.type" => info.abi = v.to_string(),
            "PlayStore.enabled" => info.has_play_store = v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"),
            "image.sysdir.1" => {
                if v.contains("playstore") {
                    info.has_play_store = true;
                }
                if let Some(part) = v.split(['/', '\\']).find(|s| s.starts_with("android-")) {
                    let num = part.trim_start_matches("android-").split('.').next().unwrap_or("35");
                    if let Ok(api) = num.parse::<u32>() {
                        info.api_level = api;
                    }
                }
            }
            _ => {}
        }
    }
    info
}

/// List AVDs installed via Android Studio / `avdmanager`.
pub fn list_avds(sdk: &Path) -> Vec<AvdInfo> {
    let exe = emulator_exe(sdk);
    if !exe.exists() {
        return Vec::new();
    }
    let Ok(out) = Command::new(exe).arg("-list-avds").output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("INFO"))
        .map(parse_avd_config)
        .collect()
}

/// Parse one `adb logcat -v time` line into a color-coded [`LiveLog`].
pub fn parse_logcat_line(line: &str) -> Option<LiveLog> {
    // Format: "12-31 12:40:02.118 I/ActivityTaskManager( 1234): Displayed ..."
    let line = line.trim();
    if line.is_empty() || line.starts_with("---------") {
        return None;
    }
    let mut parts = line.splitn(4, char::is_whitespace);
    let _date = parts.next()?;
    let time = parts.next()?.to_string();
    let rest = parts.next().unwrap_or("");
    let tail = parts.next().unwrap_or("").trim();
    let full = format!("{rest} {tail}").trim().to_string();
    let (lvl_tag, msg) = full.split_once(':')?;
    let mut lt = lvl_tag.trim().splitn(2, '/');
    let lvl = lt.next()?.chars().next().unwrap_or('I');
    let tag = lt.next().unwrap_or("System").split('(').next().unwrap_or("System").trim().to_string();
    Some(LiveLog {
        level: match lvl {
            'E' | 'F' => 'E',
            'W' => 'W',
            'D' | 'V' => 'D',
            _ => 'I',
        },
        tag,
        time,
        message: msg.trim().to_string(),
    })
}

/// Decode raw `adb exec-out screencap` output (12-byte LE header: w, h, fmt=1 RGBA8888)
/// directly into an `ARGB` `Framebuffer`, avoiding slow PNG compress/decompress overhead.
pub fn decode_raw_screencap(bytes: &[u8]) -> Option<gfx::Framebuffer> {
    if bytes.len() < 12 {
        return None;
    }
    let w = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
    let h = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let fmt = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    if w == 0 || h == 0 || w > 4096 || h > 4096 || fmt != 1 {
        return None;
    }
    let expected = 12usize.checked_add((w as usize).checked_mul(h as usize)?.checked_mul(4)?)?;
    let payload = if bytes.len() >= 16 && bytes.len() == expected + 4 {
        &bytes[16..] // Android 13+ adds 4-byte colorspace header
    } else if bytes.len() >= expected {
        &bytes[12..expected]
    } else {
        return None;
    };
    let mut pixels = Vec::with_capacity((w * h) as usize);
    for chunk in payload.chunks_exact(4) {
        let (r, g, b, a) = (chunk[0] as u32, chunk[1] as u32, chunk[2] as u32, chunk[3] as u32);
        pixels.push((a << 24) | (r << 16) | (g << 8) | b);
    }
    Some(gfx::Framebuffer {
        width: w,
        height: h,
        scale: 1.0,
        pixels,
    })
}

/// Running headless AVD session streamed into NyawitDroid via `adb`.
#[allow(dead_code)]
pub struct AvdSession {
    pub avd_name: String,
    pub serial: String,
    pub width: u32,
    pub height: u32,
    adb: PathBuf,
    child: Child,
    stop: Arc<AtomicBool>,
    pub frame: Arc<Mutex<Option<gfx::Framebuffer>>>,
    pub logs: Arc<Mutex<VecDeque<LiveLog>>>,
    pub status: Arc<Mutex<String>>,
}

#[allow(dead_code)]
impl AvdSession {
    pub fn start(sdk: &Path, avd: &AvdInfo, port: u16) -> Result<Self, String> {
        let emu = emulator_exe(sdk);
        let adb = adb_exe(sdk);
        if !emu.exists() || !adb.exists() {
            return Err("Android SDK emulator/adb tidak ditemukan".to_string());
        }
        let serial = format!("emulator-{port}");
        let mut child = Command::new(&emu)
            .args([
                "-avd",
                &avd.name,
                "-port",
                &port.to_string(),
                "-no-window",
                "-no-boot-anim",
                "-no-snapshot-save",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Gagal jalankan AVD: {e}"))?;

        let stop = Arc::new(AtomicBool::new(false));
        let frame = Arc::new(Mutex::new(None));
        let logs = Arc::new(Mutex::new(VecDeque::with_capacity(200)));
        let status = Arc::new(Mutex::new("Memboot Android AVD...".to_string()));

        // Thread 0: surface emulator stdout/stderr (especially ERROR lines) straight to UI.
        if let Some(stdout) = child.stdout.take() {
            let logs_c = logs.clone();
            let status_c = status.clone();
            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    let l = line.trim();
                    if l.is_empty() {
                        continue;
                    }
                    let is_err = l.starts_with("ERROR") || l.contains("FATAL");
                    if is_err {
                        if let Ok(mut st) = status_c.lock() {
                            *st = l.to_string();
                        }
                    }
                    if let Ok(mut buf) = logs_c.lock() {
                        if buf.len() >= 180 {
                            buf.pop_front();
                        }
                        buf.push_back(LiveLog {
                            level: if is_err { 'E' } else { 'I' },
                            tag: "Emulator".to_string(),
                            time: "boot".to_string(),
                            message: l.to_string(),
                        });
                    }
                }
            });
        }

        // Thread 1: wait for boot + stream screencap PNG frames.
        {
            let adb_c = adb.clone();
            let serial_c = serial.clone();
            let stop_c = stop.clone();
            let frame_c = frame.clone();
            let status_c = status.clone();
            thread::spawn(move || {
                let _ = Command::new(&adb_c)
                    .args(["-s", &serial_c, "wait-for-device"])
                    .output();
                if let Ok(mut st) = status_c.lock() {
                    *st = format!("{serial_c} terhubung, menunggu boot...");
                }
                while !stop_c.load(Ordering::Relaxed) {
                    // Fast path: raw RGBA8888 screencap (no PNG encode/decode overhead).
                    let raw = Command::new(&adb_c)
                        .args(["-s", &serial_c, "exec-out", "screencap"])
                        .output();
                    let decoded = raw
                        .ok()
                        .filter(|o| o.status.success())
                        .and_then(|o| decode_raw_screencap(&o.stdout))
                        .or_else(|| {
                            Command::new(&adb_c)
                                .args(["-s", &serial_c, "exec-out", "screencap", "-p"])
                                .output()
                                .ok()
                                .filter(|o| o.status.success() && o.stdout.len() > 100)
                                .and_then(|o| {
                                    gfx::decode_png(&o.stdout).map(|(fw, fh, pixels)| {
                                        gfx::Framebuffer { width: fw, height: fh, scale: 1.0, pixels }
                                    })
                                })
                        });
                    if let Some(fb) = decoded {
                        if let Ok(mut slot) = frame_c.lock() {
                            *slot = Some(fb);
                        }
                        if let Ok(mut st) = status_c.lock() {
                            *st = format!("{serial_c} · Aktif");
                        }
                    }
                    thread::sleep(Duration::from_millis(24));
                }
            });
        }

        // Thread 2: live `adb logcat -v time` stream.
        {
            let adb_c = adb.clone();
            let serial_c = serial.clone();
            let stop_c = stop.clone();
            let logs_c = logs.clone();
            thread::spawn(move || {
                let _ = Command::new(&adb_c)
                    .args(["-s", &serial_c, "wait-for-device"])
                    .output();
                let Ok(mut proc) = Command::new(&adb_c)
                    .args(["-s", &serial_c, "logcat", "-v", "time", "-T", "40"])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                else {
                    return;
                };
                if let Some(stdout) = proc.stdout.take() {
                    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                        if stop_c.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Some(entry) = parse_logcat_line(&line) {
                            if let Ok(mut buf) = logs_c.lock() {
                                if buf.len() >= 180 {
                                    buf.pop_front();
                                }
                                buf.push_back(entry);
                            }
                        }
                    }
                }
                let _ = proc.kill();
            });
        }

        Ok(Self {
            avd_name: avd.name.clone(),
            serial,
            width: avd.width,
            height: avd.height,
            adb,
            child,
            stop,
            frame,
            logs,
            status,
        })
    }

    pub fn tap(&self, x: i32, y: i32) {
        let adb = self.adb.clone();
        let serial = self.serial.clone();
        thread::spawn(move || {
            let _ = Command::new(adb)
                .args(["-s", &serial, "shell", "input", "tap", &x.to_string(), &y.to_string()])
                .output();
        });
    }

    pub fn swipe(&self, x1: i32, y1: i32, x2: i32, y2: i32) {
        let adb = self.adb.clone();
        let serial = self.serial.clone();
        thread::spawn(move || {
            let _ = Command::new(adb)
                .args([
                    "-s", &serial, "shell", "input", "swipe",
                    &x1.to_string(), &y1.to_string(), &x2.to_string(), &y2.to_string(), "240",
                ])
                .output();
        });
    }

    pub fn keyevent(&self, code: i32) {
        let adb = self.adb.clone();
        let serial = self.serial.clone();
        thread::spawn(move || {
            let _ = Command::new(adb)
                .args(["-s", &serial, "shell", "input", "keyevent", &code.to_string()])
                .output();
        });
    }

    pub fn send_text(&self, text: &str) {
        let adb = self.adb.clone();
        let serial = self.serial.clone();
        let escaped = text.replace(' ', "%s");
        thread::spawn(move || {
            let _ = Command::new(adb)
                .args(["-s", &serial, "shell", "input", "text", &escaped])
                .output();
        });
    }

    pub fn install_apk(&self, path: PathBuf) {
        let adb = self.adb.clone();
        let serial = self.serial.clone();
        let logs = self.logs.clone();
        thread::spawn(move || {
            let out = Command::new(adb)
                .args(["-s", &serial, "install", "-r", &path.to_string_lossy()])
                .output();
            let msg = match out {
                Ok(o) if o.status.success() => format!("Installed {}", path.file_name().unwrap_or_default().to_string_lossy()),
                Ok(o) => format!("Install failed: {}", String::from_utf8_lossy(&o.stderr).trim()),
                Err(e) => format!("Install error: {e}"),
            };
            if let Ok(mut buf) = logs.lock() {
                buf.push_back(LiveLog {
                    level: if msg.starts_with("Installed") { 'I' } else { 'E' },
                    tag: "NyawitAVD".to_string(),
                    time: "now".to_string(),
                    message: msg,
                });
            }
        });
    }
}

impl Drop for AvdSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = Command::new(&self.adb)
            .args(["-s", &self.serial, "emu", "kill"])
            .output();
        let _ = self.child.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_logcat_lines() {
        let entry = parse_logcat_line("12-31 12:40:02.118 I/ActivityTaskManager( 1234): Displayed com.app/.Main +142ms")
            .expect("parsed");
        assert_eq!(entry.level, 'I');
        assert_eq!(entry.tag, "ActivityTaskManager");
        assert_eq!(entry.time, "12:40:02.118");
        assert!(entry.message.contains("Displayed com.app/.Main"));

        let err = parse_logcat_line("12-31 12:40:04.882 E/OkHttp( 552): Timeout 10.0.2.2:8080")
            .expect("err");
        assert_eq!(err.level, 'E');
        assert_eq!(err.tag, "OkHttp");
    }

    #[test]
    fn decodes_raw_rgba_screencap() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&2u32.to_le_bytes()); // w
        buf.extend_from_slice(&1u32.to_le_bytes()); // h
        buf.extend_from_slice(&1u32.to_le_bytes()); // RGBA_8888
        buf.extend_from_slice(&[0x11, 0x22, 0x33, 0xFF, 0xAA, 0xBB, 0xCC, 0xFF]);
        let fb = decode_raw_screencap(&buf).expect("decoded");
        assert_eq!((fb.width, fb.height), (2, 1));
        assert_eq!(fb.pixels[0], 0xFF11_2233);
        assert_eq!(fb.pixels[1], 0xFFAA_BBCC);
    }

    #[test]
    fn detects_local_sdk_and_avds_without_panic() {
        if let Some(sdk) = find_android_sdk() {
            let imgs = list_system_images(&sdk);
            let avds = list_avds(&sdk);
            let accel = accel_status(&sdk);
            println!("SDK={} images={} avds={} accel={accel}", sdk.display(), imgs.len(), avds.len());
            assert!(adb_exe(&sdk).exists());
        }
    }
}
