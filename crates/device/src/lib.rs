//! Multi-instance device manager and hardware profiles (plan Fase 7, §2.2/§2.3).
//!
//! Each device instance lives in its own isolated directory:
//!   `<root>/<slug>/`
//!     `device.conf`     hardware definition (name, api_level, profile, width, height, dpi, ram_mb)
//!     `settings.conf`   runtime settings (engine-owned; absent until first save)
//!     `apps/`           installed APK files
//!     `data/`           per-device app data
//!     `screenshots/`    captured screenshots
//!
//! The hardware definition (`device.conf`) is deliberately separate
//! from runtime settings (`settings.conf`): definitions can be cloned
//! to boot another simulator in parallel, while each booted device
//! keeps its own settings, apps, and data.
//!
//! Uses a plain `key=value` format so the crate stays zero-dependency.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum DeviceError {
    Io(std::io::Error),
    NotFound(String),
    AlreadyExists(String),
    InvalidProfile(String),
    InvalidName(String),
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceError::Io(e) => write!(f, "I/O: {e}"),
            DeviceError::NotFound(n) => write!(f, "device not found: {n}"),
            DeviceError::AlreadyExists(n) => write!(f, "device already exists: {n}"),
            DeviceError::InvalidProfile(p) => {
                write!(f, "unknown profile '{p}' (expected phone|phablet|tablet)")
            }
            DeviceError::InvalidName(n) => write!(f, "invalid device name: '{n}'"),
        }
    }
}

impl std::error::Error for DeviceError {}

impl From<std::io::Error> for DeviceError {
    fn from(e: std::io::Error) -> Self {
        DeviceError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, DeviceError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceProfile {
    Phone,
    Phablet,
    Tablet,
}

impl DeviceProfile {
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "phone" => Ok(DeviceProfile::Phone),
            "phablet" => Ok(DeviceProfile::Phablet),
            "tablet" => Ok(DeviceProfile::Tablet),
            other => Err(DeviceError::InvalidProfile(other.to_string())),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            DeviceProfile::Phone => "phone",
            DeviceProfile::Phablet => "phablet",
            DeviceProfile::Tablet => "tablet",
        }
    }

    pub fn specs(self) -> (u32, u32, u32, u32) {
        // (width, height, dpi, ram_mb)
        match self {
            DeviceProfile::Phone => (360, 640, 320, 4096),
            DeviceProfile::Phablet => (412, 915, 420, 6144),
            DeviceProfile::Tablet => (800, 1280, 240, 8192),
        }
    }

    /// Physical chrome geometry for this profile, in logical pixels at
    /// the profile's native width. The presenter scales these with the
    /// on-screen size instead of using one flat bezel for every device.
    pub fn chrome_geometry(self) -> ChromeGeometry {
        match self {
            DeviceProfile::Phone => ChromeGeometry {
                bezel_thickness: 9.0,
                corner_radius: 20.0,
                punch_hole: Some(PunchHole {
                    center_y: 14.0,
                    radius: 4.5,
                }),
                home_columns: 4,
                status_bar_height: 28.0,
            },
            DeviceProfile::Phablet => ChromeGeometry {
                bezel_thickness: 10.0,
                corner_radius: 23.0,
                punch_hole: Some(PunchHole {
                    center_y: 14.0,
                    radius: 5.0,
                }),
                home_columns: 5,
                status_bar_height: 28.0,
            },
            // Tablets have no centered punch-hole camera; the bezel is
            // a little sturdier and the home grid wider.
            DeviceProfile::Tablet => ChromeGeometry {
                bezel_thickness: 12.0,
                corner_radius: 24.0,
                punch_hole: None,
                home_columns: 7,
                status_bar_height: 28.0,
            },
        }
    }
}

/// One front-camera cutout, centered horizontally on the screen.
/// Exactly one layer (host chrome or guest status bar) draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PunchHole {
    /// Distance from the screen's top edge to the lens center.
    pub center_y: f32,
    pub radius: f32,
}

/// Bezel / cutout / home-grid geometry for a device profile.
/// Values are logical pixels at native width; use
/// [`ChromeGeometry::scaled`] for a resized on-screen device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChromeGeometry {
    pub bezel_thickness: f32,
    pub corner_radius: f32,
    pub punch_hole: Option<PunchHole>,
    pub home_columns: u32,
    pub status_bar_height: f32,
}

impl ChromeGeometry {
    /// Scale the geometry by `factor` (on-screen width / native width),
    /// keeping the bezel slim and the cutout visible at small sizes.
    pub fn scaled(self, factor: f32) -> Self {
        let f = factor.clamp(0.25, 3.0);
        Self {
            bezel_thickness: (self.bezel_thickness * f).clamp(5.0, 14.0),
            corner_radius: (self.corner_radius * f).clamp(10.0, 36.0),
            punch_hole: self.punch_hole.map(|hole| PunchHole {
                center_y: (hole.center_y * f).clamp(9.0, 20.0),
                radius: (hole.radius * f).clamp(3.0, 7.0),
            }),
            home_columns: self.home_columns,
            status_bar_height: self.status_bar_height,
        }
    }
}

/// Where the front camera sits on a preset device. Generic geometry
/// only — no vendor artwork; the presenter draws a plain lens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraCutout {
    /// Punch-hole centered in the status bar.
    Center,
    /// Punch-hole offset toward the left edge.
    Left,
    /// No punch-hole (e.g. tablets with a bezel camera).
    None,
}

/// A named hardware preset the presenter can switch to. Geometry is
/// in logical pixels; `bezel_scale` / `corner_scale` multiply the
/// presenter's baseline chrome so each device keeps its own
/// silhouette (thick small bezel, slim large-radius flagship, ...).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DevicePreset {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub ram_mb: u32,
    pub bezel_scale: f32,
    pub corner_scale: f32,
    pub camera: CameraCutout,
}

impl DevicePreset {
    /// Look a preset up by display name (trimmed, case-insensitive).
    pub fn by_name(name: &str) -> Option<&'static DevicePreset> {
        let wanted = name.trim();
        DEVICE_PRESETS
            .iter()
            .find(|preset| preset.name.eq_ignore_ascii_case(wanted))
    }

    /// Display density bucket relative to mdpi (160 dpi = 1.0).
    pub fn density(&self) -> f32 {
        self.dpi as f32 / 160.0
    }

    pub fn is_tablet(&self) -> bool {
        self.width >= 600
    }
}

/// Built-in device presets, smallest first. Each entry has its own
/// resolution, density, bezel/corner proportions, and camera spot so
/// switching devices visibly changes the presented hardware.
pub const DEVICE_PRESETS: &[DevicePreset] = &[
    DevicePreset {
        name: "Compact Phone",
        width: 360,
        height: 800,
        dpi: 320,
        ram_mb: 4096,
        // Small budget phone: noticeably thicker bezel, squarer
        // corners, camera pushed to the left.
        bezel_scale: 1.35,
        corner_scale: 0.75,
        camera: CameraCutout::Left,
    },
    DevicePreset {
        name: "Pixel 7",
        width: 412,
        height: 915,
        dpi: 420,
        ram_mb: 8192,
        bezel_scale: 1.0,
        corner_scale: 1.0,
        camera: CameraCutout::Center,
    },
    DevicePreset {
        name: "Galaxy S24",
        width: 360,
        height: 780,
        dpi: 440,
        ram_mb: 8192,
        bezel_scale: 0.9,
        corner_scale: 1.1,
        camera: CameraCutout::Center,
    },
    DevicePreset {
        name: "Pixel 9",
        width: 411,
        height: 892,
        dpi: 460,
        ram_mb: 12288,
        bezel_scale: 0.85,
        corner_scale: 1.2,
        camera: CameraCutout::Center,
    },
    DevicePreset {
        name: "Pixel 9 Pro",
        width: 428,
        height: 952,
        dpi: 480,
        ram_mb: 16384,
        // Flagship: slim bezel, large corner radius.
        bezel_scale: 0.8,
        corner_scale: 1.25,
        camera: CameraCutout::Center,
    },
    DevicePreset {
        name: "Pixel Tablet",
        width: 800,
        height: 1280,
        dpi: 240,
        ram_mb: 8192,
        bezel_scale: 1.15,
        corner_scale: 0.9,
        camera: CameraCutout::None,
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInstance {
    pub name: String,
    pub slug: String,
    pub api_level: u32,
    pub profile: DeviceProfile,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub ram_mb: u32,
    pub dir: PathBuf,
}

impl DeviceInstance {
    pub fn apps_dir(&self) -> PathBuf {
        self.dir.join("apps")
    }

    pub fn data_dir(&self) -> PathBuf {
        self.dir.join("data")
    }

    pub fn screenshots_dir(&self) -> PathBuf {
        self.dir.join("screenshots")
    }

    /// Load the device definition stored in `dir/device.conf`.
    pub fn load_from_dir(dir: &Path) -> Result<Self> {
        let text = fs::read_to_string(dir.join("device.conf"))?;
        Self::parse_conf(dir, &text)
    }

    /// Persist this hardware definition to `dir/device.conf`,
    /// creating the directory when needed. Runtime settings are not
    /// part of the definition and are never written here.
    pub fn save(&self) -> Result<()> {
        fs::create_dir_all(&self.dir)?;
        fs::write(self.dir.join("device.conf"), self.format_conf())?;
        Ok(())
    }

    fn format_conf(&self) -> String {
        format!(
            "name={}\napi_level={}\nprofile={}\nwidth={}\nheight={}\ndpi={}\nram_mb={}\n",
            self.name,
            self.api_level,
            self.profile.as_str(),
            self.width,
            self.height,
            self.dpi,
            self.ram_mb
        )
    }

    fn parse_conf(dir: &Path, text: &str) -> Result<Self> {
        let mut name = None;
        let mut api_level = 33u32;
        let mut profile = DeviceProfile::Phone;
        let mut width = None;
        let mut height = None;
        let mut dpi = None;
        let mut ram_mb = None;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k.trim() {
                "name" => name = Some(v.trim().to_string()),
                "api_level" => api_level = v.trim().parse().unwrap_or(33),
                "profile" => profile = DeviceProfile::parse(v.trim())?,
                "width" => width = v.trim().parse().ok(),
                "height" => height = v.trim().parse().ok(),
                "dpi" => dpi = v.trim().parse().ok(),
                "ram_mb" => ram_mb = v.trim().parse().ok(),
                _ => {}
            }
        }
        let name = name.ok_or_else(|| DeviceError::InvalidName(dir.display().to_string()))?;
        let (pw, ph, pdpi, pram) = profile.specs();
        let slug = dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| slugify(&name));
        Ok(Self {
            name,
            slug,
            api_level,
            profile,
            width: width.unwrap_or(pw),
            height: height.unwrap_or(ph),
            dpi: dpi.unwrap_or(pdpi),
            ram_mb: ram_mb.unwrap_or(pram),
            dir: dir.to_path_buf(),
        })
    }
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

pub struct DeviceManager {
    root: PathBuf,
}

impl DeviceManager {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn device_dir(&self, name: &str) -> Result<(String, PathBuf)> {
        let slug = slugify(name);
        if slug.is_empty() {
            return Err(DeviceError::InvalidName(name.to_string()));
        }
        Ok((slug.clone(), self.root.join(slug)))
    }

    fn ensure_subdirs(dir: &Path) -> Result<()> {
        fs::create_dir_all(dir.join("apps"))?;
        fs::create_dir_all(dir.join("data"))?;
        fs::create_dir_all(dir.join("screenshots"))?;
        Ok(())
    }

    pub fn create(
        &self,
        name: &str,
        api_level: u32,
        profile: DeviceProfile,
    ) -> Result<DeviceInstance> {
        let (width, height, dpi, ram_mb) = profile.specs();
        self.create_with_specs(name, api_level, profile, width, height, dpi, ram_mb)
    }

    /// Create a device with explicit hardware specs (used to clone a
    /// running simulator's current device definition into a new
    /// instance with fresh settings, for parallel boots).
    pub fn create_with_specs(
        &self,
        name: &str,
        api_level: u32,
        profile: DeviceProfile,
        width: u32,
        height: u32,
        dpi: u32,
        ram_mb: u32,
    ) -> Result<DeviceInstance> {
        let (slug, dir) = self.device_dir(name)?;
        if dir.exists() {
            return Err(DeviceError::AlreadyExists(name.to_string()));
        }
        Self::ensure_subdirs(&dir)?;
        let inst = DeviceInstance {
            name: name.trim().to_string(),
            slug,
            api_level,
            profile,
            width,
            height,
            dpi,
            ram_mb,
            dir: dir.clone(),
        };
        fs::write(dir.join("device.conf"), inst.format_conf())?;
        Ok(inst)
    }

    pub fn get(&self, name: &str) -> Result<DeviceInstance> {
        let (_, dir) = self.device_dir(name)?;
        let conf_path = dir.join("device.conf");
        if !conf_path.is_file() {
            return Err(DeviceError::NotFound(name.to_string()));
        }
        let text = fs::read_to_string(&conf_path)?;
        DeviceInstance::parse_conf(&dir, &text)
    }

    pub fn list(&self) -> Result<Vec<DeviceInstance>> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let path = entry.path();
            let conf = path.join("device.conf");
            if path.is_dir() && conf.is_file() {
                let text = fs::read_to_string(&conf)?;
                if let Ok(inst) = DeviceInstance::parse_conf(&path, &text) {
                    out.push(inst);
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    pub fn clone_device(&self, src_name: &str, dst_name: &str) -> Result<DeviceInstance> {
        let src = self.get(src_name)?;
        let (dst_slug, dst_dir) = self.device_dir(dst_name)?;
        if dst_dir.exists() {
            return Err(DeviceError::AlreadyExists(dst_name.to_string()));
        }
        copy_dir_recursive(&src.dir, &dst_dir)?;
        let mut cloned = src;
        cloned.name = dst_name.trim().to_string();
        cloned.slug = dst_slug;
        cloned.dir = dst_dir.clone();
        fs::write(dst_dir.join("device.conf"), cloned.format_conf())?;
        Ok(cloned)
    }

    pub fn rename(&self, old_name: &str, new_name: &str) -> Result<DeviceInstance> {
        let mut inst = self.get(old_name)?;
        let (new_slug, new_dir) = self.device_dir(new_name)?;
        if new_dir != inst.dir && new_dir.exists() {
            return Err(DeviceError::AlreadyExists(new_name.to_string()));
        }
        if new_dir != inst.dir {
            fs::rename(&inst.dir, &new_dir)?;
        }
        inst.name = new_name.trim().to_string();
        inst.slug = new_slug;
        inst.dir = new_dir.clone();
        fs::write(new_dir.join("device.conf"), inst.format_conf())?;
        Ok(inst)
    }

    pub fn erase(&self, name: &str) -> Result<()> {
        let inst = self.get(name)?;
        for sub in [inst.apps_dir(), inst.data_dir(), inst.screenshots_dir()] {
            if sub.exists() {
                fs::remove_dir_all(&sub)?;
            }
            fs::create_dir_all(&sub)?;
        }
        Ok(())
    }

    pub fn delete(&self, name: &str) -> Result<()> {
        let inst = self.get(name)?;
        fs::remove_dir_all(&inst.dir)?;
        Ok(())
    }
}

/// Recursively copy a directory tree (used for device clones and
/// per-run instance snapshots).
pub fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("nyawit-device-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn create_clone_rename_erase_delete_isolated() {
        let root = temp_root("lifecycle");
        let mgr = DeviceManager::new(&root);

        let d1 = mgr.create("Pixel 7", 33, DeviceProfile::Phone).unwrap();
        assert_eq!((d1.width, d1.height, d1.api_level), (360, 640, 33));
        fs::write(d1.data_dir().join("state.txt"), b"pixel-data").unwrap();

        let d2 = mgr.clone_device("Pixel 7", "Tablet Copy").unwrap();
        assert_eq!(
            fs::read_to_string(d2.data_dir().join("state.txt")).unwrap(),
            "pixel-data"
        );
        // Mutating d2 must not affect d1.
        fs::write(d2.data_dir().join("state.txt"), b"tablet-data").unwrap();
        assert_eq!(
            fs::read_to_string(d1.data_dir().join("state.txt")).unwrap(),
            "pixel-data"
        );

        let renamed = mgr.rename("Tablet Copy", "Pixel Tab").unwrap();
        assert_eq!(renamed.name, "Pixel Tab");
        assert_eq!(mgr.list().unwrap().len(), 2);

        mgr.erase("Pixel Tab").unwrap();
        assert!(!renamed.data_dir().join("state.txt").exists());
        assert!(d1.data_dir().join("state.txt").exists());

        mgr.delete("Pixel Tab").unwrap();
        assert_eq!(mgr.list().unwrap().len(), 1);

        let tab = mgr.create("Pad 33", 33, DeviceProfile::Tablet).unwrap();
        assert_eq!((tab.width, tab.height, tab.dpi), (800, 1280, 240));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn create_with_specs_and_load_from_dir_roundtrip() {
        let root = temp_root("specs");
        let mgr = DeviceManager::new(&root);
        // Cloning a running device's hardware definition keeps its
        // exact specs but starts with no settings file of its own.
        let inst = mgr
            .create_with_specs("Pixel 7 2", 34, DeviceProfile::Phablet, 412, 915, 420, 8192)
            .unwrap();
        assert_eq!(
            (inst.width, inst.height, inst.dpi, inst.ram_mb, inst.api_level),
            (412, 915, 420, 8192, 34)
        );
        assert!(inst.dir.join("device.conf").is_file());
        assert!(!inst.dir.join("settings.conf").exists());

        let loaded = DeviceInstance::load_from_dir(&inst.dir).unwrap();
        assert_eq!(loaded.name, "Pixel 7 2");
        assert_eq!((loaded.width, loaded.height), (412, 915));

        // load_from_dir on a bare instance dir (standalone boot) has
        // no definition yet; save() materializes one without
        // touching any settings file.
        let bare = root.join("bare");
        assert!(DeviceInstance::load_from_dir(&bare).is_err());
        let record = DeviceInstance {
            name: "Pixel 7".to_string(),
            slug: "pixel-7".to_string(),
            api_level: 33,
            profile: DeviceProfile::Phablet,
            width: 412,
            height: 915,
            dpi: 420,
            ram_mb: 8192,
            dir: bare.clone(),
        };
        record.save().unwrap();
        assert_eq!(
            DeviceInstance::load_from_dir(&bare).unwrap().name,
            "Pixel 7"
        );
        assert!(!bare.join("settings.conf").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn chrome_geometry_is_proportional_per_profile() {
        let phone = DeviceProfile::Phone.chrome_geometry();
        let phablet = DeviceProfile::Phablet.chrome_geometry();
        let tablet = DeviceProfile::Tablet.chrome_geometry();

        // Dense home grids, never the old sparse 3 columns.
        assert_eq!(phone.home_columns, 4);
        assert_eq!(phablet.home_columns, 5);
        assert_eq!(tablet.home_columns, 7);

        // Slim bezels that grow with the device, not one flat slab.
        assert!(phone.bezel_thickness < phablet.bezel_thickness);
        assert!(phablet.bezel_thickness < tablet.bezel_thickness);
        assert!(tablet.bezel_thickness <= 12.0);

        // Phones have exactly one centered punch-hole; tablets none.
        assert!(phone.punch_hole.is_some());
        assert!(phablet.punch_hole.is_some());
        assert_eq!(tablet.punch_hole, None);

        // Scaling keeps the bezel/cutout in a sane range at any zoom.
        let small = phablet.scaled(0.5);
        assert!(small.bezel_thickness >= 5.0 && small.bezel_thickness < phablet.bezel_thickness);
        assert!(small.punch_hole.unwrap().radius >= 3.0);
        let huge = phablet.scaled(10.0);
        assert!(huge.bezel_thickness <= 14.0);
        assert!(huge.punch_hole.unwrap().radius <= 7.0);
        assert_eq!(huge.home_columns, phablet.home_columns);
    }

    #[test]
    fn device_presets_have_distinct_geometry_and_density() {
        assert!(DEVICE_PRESETS.len() >= 4);

        // Every preset is its own resolution and density bucket.
        for (i, a) in DEVICE_PRESETS.iter().enumerate() {
            assert!(a.width > 0 && a.height > a.width, "{}", a.name);
            assert!(a.dpi > 0 && a.ram_mb > 0, "{}", a.name);
            assert!(a.bezel_scale > 0.0 && a.corner_scale > 0.0, "{}", a.name);
            for b in &DEVICE_PRESETS[i + 1..] {
                assert_ne!((a.width, a.height), (b.width, b.height));
                assert_ne!(a.dpi, b.dpi, "{} vs {}", a.name, b.name);
                assert_ne!(a.name, b.name);
            }
        }

        let compact = DevicePreset::by_name("Compact Phone").expect("compact preset");
        assert_eq!(
            (compact.width, compact.height, compact.dpi),
            (360, 800, 320)
        );
        assert_eq!(compact.camera, CameraCutout::Left);
        assert!(compact.bezel_scale > 1.0, "compact bezel is thicker");

        let pixel7 = DevicePreset::by_name("pixel 7").expect("case-insensitive lookup");
        assert_eq!((pixel7.width, pixel7.height, pixel7.dpi), (412, 915, 420));
        assert_eq!(pixel7.camera, CameraCutout::Center);
        assert!((pixel7.density() - 2.625).abs() < f32::EPSILON);

        let pixel9 = DevicePreset::by_name(" Pixel 9 Pro ").expect("trimmed lookup");
        assert_eq!((pixel9.width, pixel9.height, pixel9.dpi), (428, 952, 480));
        assert_eq!(pixel9.camera, CameraCutout::Center);
        // Slimmer bezel and rounder corners than the Pixel 7.
        assert!(pixel9.bezel_scale < pixel7.bezel_scale);
        assert!(pixel9.corner_scale > pixel7.corner_scale);
        assert!(pixel9.density() > pixel7.density());

        let tablet = DevicePreset::by_name("Pixel Tablet").expect("tablet preset");
        assert_eq!((tablet.width, tablet.height, tablet.dpi), (800, 1280, 240));
        assert_eq!(tablet.camera, CameraCutout::None);
        assert!(tablet.is_tablet());
        assert!(!compact.is_tablet());

        assert!(DevicePreset::by_name("No Such Device").is_none());
    }
}
