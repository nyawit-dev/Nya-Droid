//! Headless CI script runner (plan Fase 7): executes line-oriented commands
//! against a `DeviceSession` so CI pipelines can run boot/install/launch/tap/
//! screenshot/shutdown flows deterministically without a window.

use std::path::{Path, PathBuf};

use crate::{install_apk, list_installed_apps, DeviceSession, EngineError, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum ScriptCommand {
    Boot {
        width: Option<u32>,
        height: Option<u32>,
    },
    Install(PathBuf),
    Launch(String),
    Frame(usize),
    Tap(f32, f32),
    Home,
    Back,
    Recents,
    Screenshot(PathBuf),
    Shutdown,
}

#[derive(Debug, Clone)]
pub struct ScriptReport {
    pub executed_commands: usize,
    pub launched_activities: Vec<String>,
    pub screenshots: Vec<PathBuf>,
    pub recents: Vec<String>,
}

pub fn parse_script(text: &str) -> Result<Vec<ScriptCommand>> {
    let mut cmds = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let line_no = idx + 1;
        let cmd = match parts[0] {
            "boot" => {
                let width = parts
                    .get(1)
                    .map(|v| {
                        v.parse::<u32>()
                            .map_err(|_| EngineError::Message(format!("line {line_no}: bad width")))
                    })
                    .transpose()?;
                let height = parts
                    .get(2)
                    .map(|v| {
                        v.parse::<u32>().map_err(|_| {
                            EngineError::Message(format!("line {line_no}: bad height"))
                        })
                    })
                    .transpose()?;
                ScriptCommand::Boot { width, height }
            }
            "install" => {
                let path = parts
                    .get(1)
                    .ok_or_else(|| EngineError::Message(format!("line {line_no}: missing apk")))?;
                ScriptCommand::Install(PathBuf::from(path))
            }
            "launch" => {
                let target = parts.get(1).ok_or_else(|| {
                    EngineError::Message(format!("line {line_no}: missing launch target"))
                })?;
                ScriptCommand::Launch((*target).to_string())
            }
            "frame" => {
                let n = match parts.get(1) {
                    Some(v) => v
                        .parse::<usize>()
                        .map_err(|_| EngineError::Message(format!("line {line_no}: bad count")))?,
                    None => 1,
                };
                ScriptCommand::Frame(n.max(1))
            }
            "tap" => {
                if parts.len() < 3 {
                    return Err(EngineError::Message(format!(
                        "line {line_no}: tap expects <x> <y>"
                    )));
                }
                let x = parts[1]
                    .parse::<f32>()
                    .map_err(|_| EngineError::Message(format!("line {line_no}: bad x")))?;
                let y = parts[2]
                    .parse::<f32>()
                    .map_err(|_| EngineError::Message(format!("line {line_no}: bad y")))?;
                ScriptCommand::Tap(x, y)
            }
            "home" => ScriptCommand::Home,
            "back" => ScriptCommand::Back,
            "recents" => ScriptCommand::Recents,
            "screenshot" => {
                let path = parts.get(1).ok_or_else(|| {
                    EngineError::Message(format!("line {line_no}: missing screenshot path"))
                })?;
                ScriptCommand::Screenshot(PathBuf::from(path))
            }
            "shutdown" => ScriptCommand::Shutdown,
            other => {
                return Err(EngineError::Message(format!(
                    "line {line_no}: unknown script command '{other}'"
                )));
            }
        };
        cmds.push(cmd);
    }
    Ok(cmds)
}

fn ensure_session<'a>(
    sess: &'a mut Option<DeviceSession<Vec<u8>>>,
    fw_bytes: Option<&[u8]>,
    instance_dir: &Path,
    w: u32,
    h: u32,
) -> Result<&'a mut DeviceSession<Vec<u8>>> {
    if sess.is_none() {
        let fw = match fw_bytes {
            Some(bytes) => Some(dex::DexFile::parse(bytes)?),
            None => None,
        };
        let installed = list_installed_apps(instance_dir)?;
        *sess = Some(DeviceSession::new(fw, installed, w, h, Vec::<u8>::new()));
    }
    Ok(sess.as_mut().unwrap())
}

pub fn run_script(
    instance_dir: &Path,
    framework_dex: Option<&[u8]>,
    default_width: u32,
    default_height: u32,
    script: &[ScriptCommand],
) -> Result<ScriptReport> {
    let mut session: Option<DeviceSession<Vec<u8>>> = None;
    let mut launched_activities = Vec::new();
    let mut screenshots = Vec::new();
    let mut executed = 0usize;

    for cmd in script {
        executed += 1;
        match cmd {
            ScriptCommand::Boot { width, height } => {
                let w = width.unwrap_or(default_width);
                let h = height.unwrap_or(default_height);
                let s = ensure_session(&mut session, framework_dex, instance_dir, w, h)?;
                s.draw_frame()?;
            }
            ScriptCommand::Install(apk_path) => {
                let info = install_apk(instance_dir, apk_path)?;
                let bytes = std::fs::read(apk_path)?;
                let s = ensure_session(
                    &mut session,
                    framework_dex,
                    instance_dir,
                    default_width,
                    default_height,
                )?;
                s.add_installed(crate::InstalledApp {
                    info,
                    apk_bytes: bytes,
                });
            }
            ScriptCommand::Launch(target) => {
                let s = ensure_session(
                    &mut session,
                    framework_dex,
                    instance_dir,
                    default_width,
                    default_height,
                )?;
                let act = if Path::new(target).is_file() {
                    let bytes = std::fs::read(target)?;
                    s.launch_apk(bytes)?
                } else {
                    s.launch_package(target)?
                };
                launched_activities.push(act);
            }
            ScriptCommand::Frame(count) => {
                let s = ensure_session(
                    &mut session,
                    framework_dex,
                    instance_dir,
                    default_width,
                    default_height,
                )?;
                for _ in 0..*count {
                    s.draw_frame()?;
                }
            }
            ScriptCommand::Tap(x, y) => {
                let s = ensure_session(
                    &mut session,
                    framework_dex,
                    instance_dir,
                    default_width,
                    default_height,
                )?;
                s.tap(*x, *y)?;
            }
            ScriptCommand::Home => {
                let s = ensure_session(
                    &mut session,
                    framework_dex,
                    instance_dir,
                    default_width,
                    default_height,
                )?;
                s.press_home();
            }
            ScriptCommand::Back => {
                let s = ensure_session(
                    &mut session,
                    framework_dex,
                    instance_dir,
                    default_width,
                    default_height,
                )?;
                s.press_back()?;
            }
            ScriptCommand::Recents => {
                let s = ensure_session(
                    &mut session,
                    framework_dex,
                    instance_dir,
                    default_width,
                    default_height,
                )?;
                s.show_recents();
            }
            ScriptCommand::Screenshot(path) => {
                let s = ensure_session(
                    &mut session,
                    framework_dex,
                    instance_dir,
                    default_width,
                    default_height,
                )?;
                let png = s.screenshot_png()?;
                if let Some(parent) = path.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent)?;
                    }
                }
                std::fs::write(path, png)?;
                screenshots.push(path.clone());
            }
            ScriptCommand::Shutdown => {
                break;
            }
        }
    }

    let recents = session
        .as_ref()
        .map(|s| s.recents().to_vec())
        .unwrap_or_default();

    Ok(ScriptReport {
        executed_commands: executed,
        launched_activities,
        screenshots,
        recents,
    })
}
