//! NyawitDroid SDK image subsystem (plan Fase 8, ADR-3).
//!
//! Provides:
//! - `.ndimg` binary package format (magic header, API level, release label,
//!   capabilities list, `framework.dex` payload, FNV-1a 64-bit integrity check).
//! - `@api(N)` superset filter for building per-level image manifests.
//! - Per-API behavioral deltas (e.g. API 33 `POST_NOTIFICATIONS` vs API 34
//!   `READ_MEDIA_VISUAL_USER_SELECTED` & foreground-service enforcement).
//! - `ImageManager` for side-by-side local installation (`api33.ndimg`, `api34.ndimg`).
//! - Crash-report formatter/writer and per-OS sandbox policy descriptors.
//!
//! Zero external dependencies; clean-room format.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const NDIMG_MAGIC: &[u8; 8] = b"NDIMG\x01\x00\x00";

#[derive(Debug)]
pub enum ImageError {
    Io(std::io::Error),
    BadMagic,
    Truncated,
    ChecksumMismatch { expected: u64, actual: u64 },
    NotFound(String),
    InvalidApi(String),
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageError::Io(e) => write!(f, "I/O: {e}"),
            ImageError::BadMagic => write!(f, "invalid .ndimg magic header"),
            ImageError::Truncated => write!(f, "truncated .ndimg payload"),
            ImageError::ChecksumMismatch { expected, actual } => write!(
                f,
                ".ndimg checksum mismatch (expected 0x{expected:016x}, got 0x{actual:016x})"
            ),
            ImageError::NotFound(s) => write!(f, "SDK image not found: {s}"),
            ImageError::InvalidApi(s) => write!(f, "invalid API level: {s}"),
        }
    }
}

impl std::error::Error for ImageError {}

impl From<std::io::Error> for ImageError {
    fn from(e: std::io::Error) -> Self {
        ImageError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, ImageError>;

/// Parse an API level from `"33"`, `"api33"`, or `"API-34"`.
pub fn parse_api_level(s: &str) -> Result<u32> {
    let trimmed = s.trim().to_ascii_lowercase();
    let digits = trimmed
        .strip_prefix("api-")
        .or_else(|| trimmed.strip_prefix("api"))
        .unwrap_or(&trimmed);
    digits
        .parse::<u32>()
        .ok()
        .filter(|&v| v > 0)
        .ok_or_else(|| ImageError::InvalidApi(s.to_string()))
}

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Behavioral deltas between Android API levels (only those touched by the ladder).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiBehavior {
    pub sdk_int: u32,
    pub release: &'static str,
    pub notification_channels_required: bool,
    pub runtime_notification_permission: bool,
    pub partial_media_permission: bool,
    pub foreground_service_types_enforced: bool,
}

impl ApiBehavior {
    pub fn for_level(api: u32) -> Self {
        let release = match api {
            29 => "10",
            30 => "11",
            31 => "12",
            32 => "12L",
            33 => "13",
            34 => "14",
            35 => "15",
            36 => "16",
            _ => "unknown",
        };
        Self {
            sdk_int: api,
            release,
            notification_channels_required: api >= 26,
            runtime_notification_permission: api >= 33,
            partial_media_permission: api >= 34,
            foreground_service_types_enforced: api >= 34,
        }
    }

    pub fn capabilities(&self) -> Vec<String> {
        let mut caps = Vec::new();
        if self.notification_channels_required {
            caps.push("notification_channels".into());
        }
        if self.runtime_notification_permission {
            caps.push("post_notifications_runtime".into());
        }
        if self.partial_media_permission {
            caps.push("media_visual_user_selected".into());
        }
        if self.foreground_service_types_enforced {
            caps.push("fgs_types_enforced".into());
        }
        caps
    }
}

/// An entry in the superset framework API annotated with `@api(min_api)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiEntry {
    pub symbol: String,
    pub min_api: u32,
}

/// Filter superset framework entries for a target SDK image level.
pub fn filter_api_entries(entries: &[ApiEntry], target_api: u32) -> Vec<String> {
    entries
        .iter()
        .filter(|e| e.min_api <= target_api)
        .map(|e| e.symbol.clone())
        .collect()
}

/// Packed SDK image (`api33.ndimg`, `api34.ndimg`, ...).
///
/// Binary layout (little-endian):
///   [0..8]   magic `"NDIMG\x01\x00\x00"`
///   [8..12]  api_level (u32)
///   [12..20] body_checksum (u64, FNV-1a over bytes [20..])
///   [20..]   release_len(u16) + release + caps_count(u16) + caps + dex_len(u32) + framework_dex
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdkImage {
    pub api_level: u32,
    pub release: String,
    pub capabilities: Vec<String>,
    pub framework_dex: Vec<u8>,
    pub checksum: u64,
}

impl SdkImage {
    pub fn new(api_level: u32, framework_dex: Vec<u8>) -> Self {
        let behavior = ApiBehavior::for_level(api_level);
        let mut img = Self {
            api_level,
            release: behavior.release.to_string(),
            capabilities: behavior.capabilities(),
            framework_dex,
            checksum: 0,
        };
        let packed = img.pack();
        img.checksum = u64::from_le_bytes(packed[12..20].try_into().unwrap());
        img
    }

    pub fn pack(&self) -> Vec<u8> {
        let mut body = Vec::new();
        let rel = self.release.as_bytes();
        body.extend_from_slice(&(rel.len() as u16).to_le_bytes());
        body.extend_from_slice(rel);
        body.extend_from_slice(&(self.capabilities.len() as u16).to_le_bytes());
        for c in &self.capabilities {
            let cb = c.as_bytes();
            body.extend_from_slice(&(cb.len() as u16).to_le_bytes());
            body.extend_from_slice(cb);
        }
        body.extend_from_slice(&(self.framework_dex.len() as u32).to_le_bytes());
        body.extend_from_slice(&self.framework_dex);

        let checksum = fnv1a64(&body);
        let mut out = Vec::with_capacity(20 + body.len());
        out.extend_from_slice(NDIMG_MAGIC);
        out.extend_from_slice(&self.api_level.to_le_bytes());
        out.extend_from_slice(&checksum.to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    pub fn unpack(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 20 {
            return Err(ImageError::Truncated);
        }
        if &bytes[0..8] != NDIMG_MAGIC {
            return Err(ImageError::BadMagic);
        }
        let api_level = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let expected = u64::from_le_bytes(bytes[12..20].try_into().unwrap());
        let body = &bytes[20..];
        let actual = fnv1a64(body);
        if expected != actual {
            return Err(ImageError::ChecksumMismatch { expected, actual });
        }

        let mut off = 0usize;
        let read_u16 = |o: &mut usize| -> Result<u16> {
            let end = o.checked_add(2).ok_or(ImageError::Truncated)?;
            let slice = body.get(*o..end).ok_or(ImageError::Truncated)?;
            *o = end;
            Ok(u16::from_le_bytes(slice.try_into().unwrap()))
        };
        let read_u32 = |o: &mut usize| -> Result<u32> {
            let end = o.checked_add(4).ok_or(ImageError::Truncated)?;
            let slice = body.get(*o..end).ok_or(ImageError::Truncated)?;
            *o = end;
            Ok(u32::from_le_bytes(slice.try_into().unwrap()))
        };
        let read_str = |o: &mut usize| -> Result<String> {
            let len = read_u16(o)? as usize;
            let end = o.checked_add(len).ok_or(ImageError::Truncated)?;
            let slice = body.get(*o..end).ok_or(ImageError::Truncated)?;
            *o = end;
            Ok(String::from_utf8_lossy(slice).into_owned())
        };

        let release = read_str(&mut off)?;
        let cap_count = read_u16(&mut off)? as usize;
        let mut capabilities = Vec::with_capacity(cap_count);
        for _ in 0..cap_count {
            capabilities.push(read_str(&mut off)?);
        }
        let dex_len = read_u32(&mut off)? as usize;
        let dex_end = off.checked_add(dex_len).ok_or(ImageError::Truncated)?;
        let framework_dex = body
            .get(off..dex_end)
            .ok_or(ImageError::Truncated)?
            .to_vec();

        Ok(Self {
            api_level,
            release,
            capabilities,
            framework_dex,
            checksum: expected,
        })
    }
}

#[derive(Debug, Clone)]
pub struct InstalledImageInfo {
    pub api_level: u32,
    pub release: String,
    pub checksum: u64,
    pub size_bytes: u64,
    pub path: PathBuf,
    pub capabilities: Vec<String>,
}

pub struct ImageManager {
    root: PathBuf,
}

impl ImageManager {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn image_path(&self, api_level: u32) -> PathBuf {
        self.root.join(format!("api{api_level}.ndimg"))
    }

    pub fn install_bytes(&self, bytes: &[u8]) -> Result<InstalledImageInfo> {
        let img = SdkImage::unpack(bytes)?;
        fs::create_dir_all(&self.root)?;
        let path = self.image_path(img.api_level);
        fs::write(&path, bytes)?;
        fs::write(
            self.root.join(format!("api{}.sha64", img.api_level)),
            format!("{:016x}\n", img.checksum),
        )?;
        Ok(InstalledImageInfo {
            api_level: img.api_level,
            release: img.release,
            checksum: img.checksum,
            size_bytes: bytes.len() as u64,
            path,
            capabilities: img.capabilities,
        })
    }

    pub fn install_from_file(&self, path: &Path) -> Result<InstalledImageInfo> {
        let bytes = fs::read(path)?;
        self.install_bytes(&bytes)
    }

    pub fn install_generated(
        &self,
        api_level: u32,
        framework_dex: Vec<u8>,
    ) -> Result<InstalledImageInfo> {
        let img = SdkImage::new(api_level, framework_dex);
        self.install_bytes(&img.pack())
    }

    pub fn load(&self, api_level: u32) -> Result<SdkImage> {
        let path = self.image_path(api_level);
        if !path.is_file() {
            return Err(ImageError::NotFound(format!("api{api_level}")));
        }
        let bytes = fs::read(&path)?;
        SdkImage::unpack(&bytes)
    }

    pub fn list(&self) -> Result<Vec<InstalledImageInfo>> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "ndimg") {
                let bytes = fs::read(&path)?;
                if let Ok(img) = SdkImage::unpack(&bytes) {
                    out.push(InstalledImageInfo {
                        api_level: img.api_level,
                        release: img.release,
                        checksum: img.checksum,
                        size_bytes: bytes.len() as u64,
                        path,
                        capabilities: img.capabilities,
                    });
                }
            }
        }
        out.sort_by_key(|i| i.api_level);
        Ok(out)
    }

    pub fn uninstall(&self, api_level: u32) -> Result<()> {
        let path = self.image_path(api_level);
        if !path.is_file() {
            return Err(ImageError::NotFound(format!("api{api_level}")));
        }
        fs::remove_file(&path)?;
        let _ = fs::remove_file(self.root.join(format!("api{api_level}.sha64")));
        Ok(())
    }
}

/// Per-OS app sandbox descriptor (plan §3.5 / §9.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxPolicy {
    pub os: &'static str,
    pub mechanism: &'static str,
    /// `true` once OS sandbox isolation is actively enforced at runtime.
    pub enforced: bool,
}

impl SandboxPolicy {
    pub fn for_host() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self {
                os: "macos",
                mechanism: "Seatbelt (sandbox_init)",
                enforced: false,
            }
        }
        #[cfg(target_os = "windows")]
        {
            Self {
                os: "windows",
                mechanism: "Job Object + AppContainer",
                enforced: false,
            }
        }
        #[cfg(target_os = "linux")]
        {
            Self {
                os: "linux",
                mechanism: "namespaces + seccomp-bpf",
                enforced: false,
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            Self {
                os: std::env::consts::OS,
                mechanism: "none",
                enforced: false,
            }
        }
    }
}

/// Structured crash report for diagnostics pipeline (plan Fase 8).
#[derive(Debug, Clone)]
pub struct CrashReport {
    pub timestamp_secs: u64,
    pub api_level: u32,
    pub package: String,
    pub host_os: &'static str,
    pub host_arch: &'static str,
    pub message: String,
}

impl CrashReport {
    pub fn new(api_level: u32, package: impl Into<String>, message: impl Into<String>) -> Self {
        let timestamp_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            timestamp_secs,
            api_level,
            package: package.into(),
            host_os: std::env::consts::OS,
            host_arch: std::env::consts::ARCH,
            message: message.into(),
        }
    }

    pub fn format_text(&self) -> String {
        format!(
            "NyawitDroid Crash Report\ntimestamp={}\napi={}\npackage={}\nhost={}/{}\nerror={}\n",
            self.timestamp_secs,
            self.api_level,
            self.package,
            self.host_os,
            self.host_arch,
            self.message
        )
    }

    pub fn write_to_dir(&self, dir: &Path) -> Result<PathBuf> {
        fs::create_dir_all(dir)?;
        let path = dir.join(format!(
            "crash-{}-{}.log",
            self.timestamp_secs, self.api_level
        ));
        fs::write(&path, self.format_text())?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_label_covers_api_29_through_36() {
        let expected = [
            (29, "10"),
            (30, "11"),
            (31, "12"),
            (32, "12L"),
            (33, "13"),
            (34, "14"),
            (35, "15"),
            (36, "16"),
        ];
        for (api, release) in expected {
            let behavior = ApiBehavior::for_level(api);
            assert_eq!(behavior.sdk_int, api);
            assert_eq!(behavior.release, release, "API {api}");
        }
        assert_eq!(ApiBehavior::for_level(28).release, "unknown");
        assert_eq!(ApiBehavior::for_level(37).release, "unknown");
    }

    #[test]
    fn pack_unpack_and_corrupt_detection() {
        let img = SdkImage::new(34, b"dex\n035\0fake-fw".to_vec());
        let bytes = img.pack();
        let back = SdkImage::unpack(&bytes).unwrap();
        assert_eq!(back.api_level, 34);
        assert_eq!(back.release, "14");
        assert!(back
            .capabilities
            .contains(&"media_visual_user_selected".to_string()));
        assert_eq!(back.framework_dex, b"dex\n035\0fake-fw");

        let mut corrupt = bytes.clone();
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0x55;
        assert!(matches!(
            SdkImage::unpack(&corrupt),
            Err(ImageError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn api_filter_and_side_by_side_install() {
        let entries = vec![
            ApiEntry {
                symbol: "android.app.Activity".into(),
                min_api: 1,
            },
            ApiEntry {
                symbol: "android.Manifest.permission.POST_NOTIFICATIONS".into(),
                min_api: 33,
            },
            ApiEntry {
                symbol: "android.Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED".into(),
                min_api: 34,
            },
        ];
        assert_eq!(filter_api_entries(&entries, 33).len(), 2);
        assert_eq!(filter_api_entries(&entries, 34).len(), 3);

        let root = std::env::temp_dir().join(format!("nyawit-images-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mgr = ImageManager::new(&root);
        mgr.install_generated(33, b"fw33".to_vec()).unwrap();
        mgr.install_generated(34, b"fw34".to_vec()).unwrap();
        let list = mgr.list().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].api_level, 33);
        assert_eq!(list[1].api_level, 34);
        assert_eq!(mgr.load(33).unwrap().framework_dex, b"fw33");
        assert_eq!(mgr.load(34).unwrap().framework_dex, b"fw34");
        mgr.uninstall(34).unwrap();
        assert_eq!(mgr.list().unwrap().len(), 1);
        let _ = fs::remove_dir_all(&root);

        let rep = CrashReport::new(33, "com.example.app", "boom");
        assert!(rep.format_text().contains("package=com.example.app"));
        assert!(!SandboxPolicy::for_host().mechanism.is_empty());
    }
}
