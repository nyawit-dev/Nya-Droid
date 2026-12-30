//! APK loader for NyawitDroid (Fase 1): opens an APK as a ZIP, verifies
//! its entries, parses the binary `AndroidManifest.xml` (AXML) and the
//! `resources.arsc` table, and produces a plain [`ApkInfo`] summary —
//! the data behind `nyctl inspect`. No Android tooling is invoked.

pub mod arsc;
pub mod axml;
mod reader;
mod string_pool;

use std::collections::BTreeMap;
use std::io::Cursor;

#[derive(Debug)]
pub enum ApkError {
    Zip(zip::result::ZipError),
    Io(std::io::Error),
    MissingManifest,
    Axml(axml::AxmlError),
    InvalidManifest(String),
}

impl std::fmt::Display for ApkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApkError::Zip(e) => write!(f, "ZIP: {e}"),
            ApkError::Io(e) => write!(f, "I/O: {e}"),
            ApkError::MissingManifest => write!(f, "APK has no AndroidManifest.xml entry"),
            ApkError::Axml(e) => write!(f, "{e}"),
            ApkError::InvalidManifest(w) => write!(f, "invalid AndroidManifest.xml: {w}"),
        }
    }
}
impl std::error::Error for ApkError {}
impl From<zip::result::ZipError> for ApkError {
    fn from(e: zip::result::ZipError) -> Self {
        ApkError::Zip(e)
    }
}
impl From<std::io::Error> for ApkError {
    fn from(e: std::io::Error) -> Self {
        ApkError::Io(e)
    }
}
impl From<axml::AxmlError> for ApkError {
    fn from(e: axml::AxmlError) -> Self {
        ApkError::Axml(e)
    }
}

type Result<T> = std::result::Result<T, ApkError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryInfo {
    pub name: String,
    pub size: u64,
    pub compressed_size: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureInfo {
    pub name: String,
    pub required: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityInfo {
    /// Fully-expanded class name (e.g. `com.example.MainActivity`).
    pub name: String,
    pub exported: Option<bool>,
    /// Label with `@string/...` references already resolved (best effort).
    pub label: Option<String>,
    pub launchable: bool,
    /// For activity-alias entries.
    pub target_activity: Option<String>,
}

/// Summary printed by `nyctl inspect`. Field set mirrors
/// `aapt dump badging` for the items in plan Fase 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApkInfo {
    pub package: String,
    pub version_code: Option<i64>,
    pub version_name: Option<String>,
    pub compile_sdk: Option<i32>,
    pub min_sdk: Option<i32>,
    pub target_sdk: Option<i32>,
    pub permissions: Vec<String>,
    pub features: Vec<FeatureInfo>,
    pub application_label: Option<String>,
    pub application_icon: Option<String>,
    pub launchable_activity: Option<String>,
    pub activities: Vec<ActivityInfo>,
    /// `classes.dex`, `classes2.dex`, ... entries, in file order.
    pub dex_files: Vec<String>,
    /// Distinct `lib/<abi>` entry prefixes, sorted.
    pub abis: Vec<String>,
    /// Full `lib/<abi>/<file>.so` paths, sorted.
    pub native_libraries: Vec<String>,
}

impl ApkInfo {
    pub fn format_inspect(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("package: name='{}'", self.package));
        if let Some(vc) = self.version_code {
            out.push_str(&format!(" versionCode='{vc}'"));
        }
        if let Some(vn) = &self.version_name {
            out.push_str(&format!(" versionName='{vn}'"));
        }
        if let Some(cs) = self.compile_sdk {
            out.push_str(&format!(" compileSdkVersion='{cs}'"));
        }
        out.push('\n');
        if let Some(min) = self.min_sdk {
            out.push_str(&format!("sdkVersion:'{min}'\n"));
        }
        if let Some(t) = self.target_sdk {
            out.push_str(&format!("targetSdkVersion:'{t}'\n"));
        }
        for perm in &self.permissions {
            out.push_str(&format!("uses-permission: name='{perm}'\n"));
        }
        for f in &self.features {
            out.push_str(&format!("uses-feature: name='{}'", f.name));
            if f.required == Some(false) {
                out.push_str(" required='false'");
            }
            out.push('\n');
        }
        if let Some(label) = &self.application_label {
            out.push_str(&format!("application-label:'{label}'\n"));
        }
        if let Some(icon) = &self.application_icon {
            out.push_str(&format!("application-icon:'{icon}'\n"));
        }
        if let Some(launch) = &self.launchable_activity {
            out.push_str(&format!("launchable-activity: name='{launch}'\n"));
        }
        out.push_str("activities:\n");
        for a in &self.activities {
            match a.exported {
                Some(true) => out.push_str(&format!("  {} exported=true", a.name)),
                Some(false) => out.push_str(&format!("  {} exported=false", a.name)),
                None => out.push_str(&format!("  {}", a.name)),
            }
            if let Some(label) = &a.label {
                out.push_str(&format!(" label='{label}'"));
            }
            if let Some(target) = &a.target_activity {
                out.push_str(&format!(" target='{target}'"));
            }
            out.push('\n');
        }
        for dex in &self.dex_files {
            out.push_str(&format!("dex: {dex}\n"));
        }
        if !self.abis.is_empty() {
            let quoted: Vec<String> = self.abis.iter().map(|a| format!("'{a}'")).collect();
            out.push_str(&format!("native-code: {}\n", quoted.join(" ")));
        }
        out
    }
}

/// A parsed APK: raw bytes are retained so entries (dex, .so, ...)
/// can be read later by the VM/engine phases without re-opening.
pub struct ApkArchive {
    data: Vec<u8>,
    pub entries: Vec<EntryInfo>,
    pub manifest: axml::Element,
    pub resources: Option<arsc::Resources>,
    /// Why resources were unavailable, if the file was present but
    /// unparsable by the Fase 1 minimal parser (inspect still succeeds).
    pub resources_error: Option<String>,
    pub info: ApkInfo,
}

impl ApkArchive {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
        let mut entries = Vec::with_capacity(zip.len());
        for i in 0..zip.len() {
            let f = zip.by_index(i)?;
            entries.push(EntryInfo {
                name: f.name().to_owned(),
                size: f.size(),
                compressed_size: f.compressed_size(),
                is_dir: f.is_dir(),
            });
        }
        let has_entry = |name: &str| entries.iter().any(|e| e.name == name);

        if !has_entry("AndroidManifest.xml") {
            return Err(ApkError::MissingManifest);
        }
        use std::io::Read as _;
        let manifest_bytes = {
            let mut f = zip.by_name("AndroidManifest.xml")?;
            let mut buf = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut buf)?;
            buf
        };
        let manifest = axml::parse(&manifest_bytes)?;

        let (resources, resources_error) = if has_entry("resources.arsc") {
            let mut f = zip.by_name("resources.arsc")?;
            let mut buf = Vec::with_capacity(f.size() as usize);
            match f.read_to_end(&mut buf) {
                Ok(_) => match arsc::parse(&buf) {
                    Ok(res) => (Some(res), None),
                    Err(e) => (None, Some(e)),
                },
                Err(e) => (None, Some(format!("resources.arsc unreadable: {e}"))),
            }
        } else {
            (None, None)
        };

        let info = build_info(&manifest, resources.as_ref(), &entries)?;
        Ok(ApkArchive {
            data: data.to_vec(),
            entries,
            manifest,
            resources,
            resources_error,
            info,
        })
    }

    /// Read any entry by exact name (e.g. `classes.dex`, `lib/arm64-v8a/libx.so`).
    pub fn read_entry(&self, name: &str) -> Result<Option<Vec<u8>>> {
        use std::io::Read as _;
        let mut zip = zip::ZipArchive::new(Cursor::new(self.data.as_slice()))?;
        let result = match zip.by_name(name) {
            Ok(mut f) => {
                let mut buf = Vec::with_capacity(f.size() as usize);
                f.read_to_end(&mut buf)?;
                Ok(Some(buf))
            }
            Err(zip::result::ZipError::FileNotFound) => Ok(None),
            Err(e) => Err(e.into()),
        };
        result
    }

    pub fn entry_names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }
}

// Well-known android.R.attr ids (resource-map fallback identification;
// verified against `aapt dump xmltree` on the sample — see PROVENANCE).
const ATTR_NAME: &[u32] = &[0x0101_0003];
const ATTR_LABEL: &[u32] = &[0x0101_0001];
const ATTR_ICON: &[u32] = &[0x0101_0002];
const ATTR_EXPORTED: &[u32] = &[0x0101_0010];
const ATTR_VERSION_CODE: &[u32] = &[0x0101_021b];
const ATTR_VERSION_NAME: &[u32] = &[0x0101_021c];
const ATTR_COMPILE_SDK: &[u32] = &[0x0101_0572];
const ATTR_MIN_SDK: &[u32] = &[0x0101_020c];
const ATTR_TARGET_SDK: &[u32] = &[0x0101_0270];
const ATTR_REQUIRED: &[u32] = &[0x0101_028e];
const ATTR_TARGET_ACTIVITY: &[u32] = &[]; // matched by android:name/local name

fn expand_class_name(package: &str, name: &str) -> String {
    if let Some(rest) = name.strip_prefix('.') {
        format!("{package}.{rest}")
    } else if name.contains('.') {
        name.to_owned()
    } else {
        format!("{package}.{name}")
    }
}

fn resolve_value(v: &axml::TypedValue, resources: Option<&arsc::Resources>) -> Option<String> {
    match v {
        axml::TypedValue::Str(s) => Some(s.clone()),
        axml::TypedValue::Reference(id) => resources
            .and_then(|r| r.lookup_string(*id))
            .or_else(|| Some(format!("@0x{id:08x}"))),
        axml::TypedValue::Int(i) => Some(i.to_string()),
        axml::TypedValue::Bool(b) => Some(b.to_string()),
        other => Some(other.describe()),
    }
}

fn build_info(
    manifest: &axml::Element,
    resources: Option<&arsc::Resources>,
    entries: &[EntryInfo],
) -> Result<ApkInfo> {
    if manifest.name != "manifest" {
        return Err(ApkError::InvalidManifest(format!(
            "root element is <{}>, expected <manifest>",
            manifest.name
        )));
    }
    let package = manifest
        .plain_attr("package")
        .and_then(|a| {
            a.value
                .as_str()
                .map(str::to_owned)
                .or_else(|| a.raw_value.clone())
        })
        .ok_or_else(|| ApkError::InvalidManifest("missing package attribute".to_owned()))?;

    let version_code = manifest
        .android_attr("versionCode", ATTR_VERSION_CODE)
        .and_then(|a| a.value.as_int())
        .map(i64::from);
    let version_name = manifest.attr_str("versionName", ATTR_VERSION_NAME);
    let compile_sdk = manifest.attr_int("compileSdkVersion", ATTR_COMPILE_SDK);

    let (min_sdk, target_sdk) = match manifest.child("uses-sdk") {
        Some(u) => (
            u.attr_int("minSdkVersion", ATTR_MIN_SDK),
            u.attr_int("targetSdkVersion", ATTR_TARGET_SDK),
        ),
        None => (None, None),
    };

    let mut permissions = Vec::new();
    let mut features = Vec::new();
    for child in &manifest.children {
        if child.name.starts_with("uses-permission") {
            if let Some(name) = child.attr_str("name", ATTR_NAME) {
                permissions.push(name);
            }
        } else if child.name == "uses-feature" {
            if let Some(name) = child.attr_str("name", ATTR_NAME) {
                features.push(FeatureInfo {
                    name,
                    required: child.attr_bool("required", ATTR_REQUIRED),
                });
            }
        }
    }

    let mut application_label = None;
    let mut application_icon = None;
    let mut activities: Vec<ActivityInfo> = Vec::new();
    if let Some(app) = manifest.child("application") {
        if let Some(v) = app.attr_value("label", ATTR_LABEL) {
            application_label = resolve_value(&v, resources);
        }
        if let Some(v) = app.attr_value("icon", ATTR_ICON) {
            application_icon = resolve_value(&v, resources);
        }
        for act in app
            .children
            .iter()
            .filter(|c| c.name == "activity" || c.name == "activity-alias")
        {
            let Some(raw_name) = act.attr_str("name", ATTR_NAME) else {
                continue;
            };
            let name = expand_class_name(&package, &raw_name);
            let exported = act.attr_bool("exported", ATTR_EXPORTED);
            let label = act
                .attr_value("label", ATTR_LABEL)
                .and_then(|v| resolve_value(&v, resources));
            let target_activity = if act.name == "activity-alias" {
                act.attr_str("targetActivity", ATTR_TARGET_ACTIVITY)
                    .map(|t| expand_class_name(&package, &t))
            } else {
                None
            };
            let mut launchable = false;
            for filter in act.children_named("intent-filter") {
                let actions: Vec<String> = filter
                    .children_named("action")
                    .filter_map(|a| a.attr_str("name", ATTR_NAME))
                    .collect();
                let cats: Vec<String> = filter
                    .children_named("category")
                    .filter_map(|c| c.attr_str("name", ATTR_NAME))
                    .collect();
                if actions.iter().any(|a| a == "android.intent.action.MAIN")
                    && cats.iter().any(|c| c == "android.intent.category.LAUNCHER")
                {
                    launchable = true;
                }
            }
            activities.push(ActivityInfo {
                name,
                exported,
                label,
                launchable,
                target_activity,
            });
        }
    }
    let launchable_activity = activities
        .iter()
        .find(|a| a.launchable)
        .map(|a| a.name.clone());

    let mut dex_files: Vec<String> = Vec::new();
    let mut libs_by_abi: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in entries {
        let n = &e.name;
        if is_dex_entry(n) {
            dex_files.push(n.clone());
        }
        if let Some(rest) = n.strip_prefix("lib/") {
            if let Some((abi, file)) = rest.split_once('/') {
                if !file.is_empty() && !file.ends_with('/') {
                    libs_by_abi
                        .entry(abi.to_owned())
                        .or_default()
                        .push(n.clone());
                }
            }
        }
    }
    dex_files.sort_by_key(|n| dex_sort_key(n));
    let abis: Vec<String> = libs_by_abi.keys().cloned().collect();
    let native_libraries: Vec<String> = libs_by_abi.values().flatten().cloned().collect();

    Ok(ApkInfo {
        package,
        version_code,
        version_name,
        compile_sdk,
        min_sdk,
        target_sdk,
        permissions,
        features,
        application_label,
        application_icon,
        launchable_activity,
        activities,
        dex_files,
        abis,
        native_libraries,
    })
}

fn is_dex_entry(name: &str) -> bool {
    if name == "classes.dex" {
        return true;
    }
    if let Some(mid) = name
        .strip_prefix("classes")
        .and_then(|s| s.strip_suffix(".dex"))
    {
        return !mid.is_empty() && mid.bytes().all(|b| b.is_ascii_digit());
    }
    false
}

fn dex_sort_key(name: &str) -> (usize, String) {
    if name == "classes.dex" {
        (0, String::new())
    } else {
        let num: usize = name
            .trim_start_matches("classes")
            .trim_end_matches(".dex")
            .parse()
            .unwrap_or(usize::MAX);
        (num, name.to_owned())
    }
}
