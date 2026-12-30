//! Drag-and-drop file import for the simulator window.
//!
//! Classifies a dropped path by extension and imports the kinds that are
//! plain file copies: images land in `<instance_dir>/screenshots/` (the
//! folder the gallery reads) and everything else in
//! `<instance_dir>/Downloads/`. Link files (`.url` / `.webloc`) are parsed
//! into the URL they point at. APK, text, and GPX handling stays with the
//! caller; this module only tells it which kind was dropped.

use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

/// What a dropped file should be treated as, based on its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropKind {
    /// `.apk` — install and launch.
    Apk,
    /// `.png` / `.jpg` / `.jpeg` / `.webp` / `.gif` — import to the gallery.
    Image,
    /// `.txt` / `.md` — import as a note.
    Text,
    /// `.gpx` — apply the first track point as the GPS location.
    Gpx,
    /// `.url` / `.webloc` — open the URL stored inside.
    Link,
    /// Anything else — copy into Downloads.
    GenericFile,
}

/// Classify `path` by its extension (case-insensitive). Paths without an
/// extension, or with a non-UTF-8 extension, are [`DropKind::GenericFile`].
pub fn classify(path: &Path) -> DropKind {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return DropKind::GenericFile;
    };
    match ext.to_ascii_lowercase().as_str() {
        "apk" => DropKind::Apk,
        "png" | "jpg" | "jpeg" | "webp" | "gif" => DropKind::Image,
        "txt" | "md" => DropKind::Text,
        "gpx" => DropKind::Gpx,
        "url" | "webloc" => DropKind::Link,
        _ => DropKind::GenericFile,
    }
}

/// Copy `path` into `<instance_dir>/Downloads/`, creating the folder if
/// needed. On a name collision the copy is renamed `name (1).ext`,
/// `name (2).ext`, and so on; existing files are never overwritten.
/// Returns the destination path.
pub fn import_generic(instance_dir: &Path, path: &Path) -> Result<PathBuf, String> {
    copy_unique(&instance_dir.join("Downloads"), path)
}

/// Copy `path` into `<instance_dir>/screenshots/`, the folder the gallery
/// reads, creating it if needed. Collision renaming matches
/// [`import_generic`]. Returns the destination path.
pub fn import_image(instance_dir: &Path, path: &Path) -> Result<PathBuf, String> {
    copy_unique(&instance_dir.join("screenshots"), path)
}

/// Read the `http://` or `https://` URL stored in a `.url` (Windows
/// Internet Shortcut) or `.webloc` (macOS plist, XML or binary) file.
/// Any other scheme is rejected.
pub fn parse_link_file(path: &Path) -> Result<String, String> {
    const MAX_LINK_BYTES: u64 = 1024 * 1024;
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("cannot read link file {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("link path is not a file: {}", path.display()));
    }
    if meta.len() > MAX_LINK_BYTES {
        return Err(format!("link file is too large: {}", path.display()));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| format!("cannot read link file {}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let candidate = shortcut_url(&text)
        .or_else(|| plist_string_url(&text))
        .or_else(|| scan_url(&text))
        .ok_or_else(|| format!("no URL found in link file {}", path.display()))?;
    validate_http_url(&candidate).ok_or_else(|| {
        format!(
            "link file {} does not contain an http(s) URL",
            path.display()
        )
    })
}

fn copy_unique(dir: &Path, src: &Path) -> Result<PathBuf, String> {
    let meta =
        std::fs::metadata(src).map_err(|e| format!("cannot import {}: {e}", src.display()))?;
    if !meta.is_file() {
        return Err(format!("dropped path is not a file: {}", src.display()));
    }
    let file_name = src
        .file_name()
        .ok_or_else(|| format!("dropped path has no file name: {}", src.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;

    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name.to_string_lossy().into_owned());
    let ext = src
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    for attempt in 0..10_000u32 {
        let name = if attempt == 0 {
            file_name.to_os_string()
        } else {
            std::ffi::OsString::from(format!("{stem} ({attempt}){ext}"))
        };
        let dest = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&dest) {
            Ok(mut out) => {
                let copied =
                    std::fs::File::open(src).and_then(|mut input| io::copy(&mut input, &mut out));
                return match copied {
                    Ok(_) => Ok(dest),
                    Err(e) => {
                        drop(out);
                        let _ = std::fs::remove_file(&dest);
                        Err(format!(
                            "cannot copy {} to {}: {e}",
                            src.display(),
                            dest.display()
                        ))
                    }
                };
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!("cannot create {}: {e}", dest.display()));
            }
        }
    }
    Err(format!(
        "too many files named like {} in {}",
        file_name.to_string_lossy(),
        dir.display()
    ))
}

fn shortcut_url(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("url") {
            let value = value.trim().trim_matches(|c| c == '"' || c == '\'');
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
    }
    None
}

fn plist_string_url(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(start) = rest.find("<string>") {
        rest = &rest[start + "<string>".len()..];
        let Some(end) = rest.find("</string>") else {
            return None;
        };
        let value = decode_xml_entities(rest[..end].trim());
        if value.contains("://") {
            return Some(value);
        }
        rest = &rest[end + "</string>".len()..];
    }
    None
}

fn scan_url(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let start = [lower.find("http://"), lower.find("https://")]
        .into_iter()
        .flatten()
        .min()?;
    let tail = &text[start..];
    let end = tail
        .find(|c: char| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | '}')
        })
        .unwrap_or(tail.len());
    Some(decode_xml_entities(&tail[..end]))
}

fn decode_xml_entities(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn validate_http_url(candidate: &str) -> Option<String> {
    let url = candidate.trim();
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .or_else(|| {
            let lower = url.to_ascii_lowercase();
            if lower.starts_with("http://") {
                Some(&url["http://".len()..])
            } else if lower.starts_with("https://") {
                Some(&url["https://".len()..])
            } else {
                None
            }
        })?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some(url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "nyctl-drop-import-test-{}-{tag}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn write(&self, name: &str, contents: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, contents).expect("write fixture");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn classify_by_extension_case_insensitive() {
        let cases = [
            ("app.apk", DropKind::Apk),
            ("APP.APK", DropKind::Apk),
            ("photo.png", DropKind::Image),
            ("photo.JPG", DropKind::Image),
            ("photo.jpeg", DropKind::Image),
            ("photo.WebP", DropKind::Image),
            ("anim.gif", DropKind::Image),
            ("note.txt", DropKind::Text),
            ("readme.MD", DropKind::Text),
            ("track.gpx", DropKind::Gpx),
            ("site.url", DropKind::Link),
            ("site.webloc", DropKind::Link),
            ("archive.zip", DropKind::GenericFile),
            ("archive.tar.gz", DropKind::GenericFile),
            ("photo.png.txt", DropKind::Text),
            ("no-extension", DropKind::GenericFile),
            (".hidden", DropKind::GenericFile),
        ];
        for (name, expected) in cases {
            assert_eq!(classify(Path::new(name)), expected, "{name}");
        }
    }

    #[test]
    fn import_generic_copies_into_downloads_with_unique_names() {
        let tmp = TempDir::new("generic");
        let instance = tmp.0.join("instance");
        let src = tmp.write("report.pdf", b"first");

        let dest = import_generic(&instance, &src).expect("first import");
        assert_eq!(dest, instance.join("Downloads").join("report.pdf"));
        assert_eq!(std::fs::read(&dest).expect("read copy"), b"first");

        std::fs::write(&src, b"second").expect("rewrite source");
        let dest2 = import_generic(&instance, &src).expect("second import");
        assert_eq!(dest2, instance.join("Downloads").join("report (1).pdf"));
        assert_eq!(std::fs::read(&dest2).expect("read copy"), b"second");
        assert_eq!(
            std::fs::read(&dest).expect("original copy untouched"),
            b"first"
        );

        let dest3 = import_generic(&instance, &src).expect("third import");
        assert_eq!(dest3, instance.join("Downloads").join("report (2).pdf"));
    }

    #[test]
    fn import_generic_handles_names_without_extension() {
        let tmp = TempDir::new("noext");
        let instance = tmp.0.join("instance");
        let src = tmp.write("LICENSE", b"text");

        let dest = import_generic(&instance, &src).expect("first import");
        assert_eq!(dest.file_name().unwrap(), "LICENSE");
        let dest2 = import_generic(&instance, &src).expect("second import");
        assert_eq!(dest2.file_name().unwrap(), "LICENSE (1)");
    }

    #[test]
    fn import_image_copies_into_screenshots_with_unique_names() {
        let tmp = TempDir::new("image");
        let instance = tmp.0.join("instance");
        let src = tmp.write("cat.jpg", b"jpeg-bytes");

        let dest = import_image(&instance, &src).expect("first import");
        assert_eq!(dest, instance.join("screenshots").join("cat.jpg"));
        assert_eq!(std::fs::read(&dest).expect("read copy"), b"jpeg-bytes");

        let dest2 = import_image(&instance, &src).expect("second import");
        assert_eq!(dest2, instance.join("screenshots").join("cat (1).jpg"));
    }

    #[test]
    fn import_rejects_missing_and_directory_sources() {
        let tmp = TempDir::new("reject");
        let instance = tmp.0.join("instance");

        let missing = tmp.0.join("gone.bin");
        assert!(import_generic(&instance, &missing).is_err());
        assert!(import_image(&instance, &missing).is_err());
        assert!(import_generic(&instance, &tmp.0).is_err());
    }

    #[test]
    fn parse_url_shortcut_file() {
        let tmp = TempDir::new("url");
        let path = tmp.write(
            "Example.url",
            b"[InternetShortcut]\r\nURL=https://example.com/page?a=1\r\nIconIndex=0\r\n",
        );
        assert_eq!(
            parse_link_file(&path).expect("parse .url"),
            "https://example.com/page?a=1"
        );
    }

    #[test]
    fn parse_webloc_xml_file_with_entities() {
        let tmp = TempDir::new("webloc");
        let path = tmp.write(
            "Example.webloc",
            b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
              <plist version=\"1.0\"><dict><key>URL</key>\
              <string>https://example.com/?a=1&amp;b=2</string></dict></plist>",
        );
        assert_eq!(
            parse_link_file(&path).expect("parse .webloc"),
            "https://example.com/?a=1&b=2"
        );
    }

    #[test]
    fn parse_binary_webloc_falls_back_to_scan() {
        let tmp = TempDir::new("binwebloc");
        let mut bytes = b"bplist00\xd1\x01\x02\x03URL\x5f\x10\x17".to_vec();
        bytes.extend_from_slice(b"https://example.com/binary");
        bytes.extend_from_slice(b"\x08\x0b\x00\x00");
        let path = tmp.write("Binary.webloc", &bytes);
        assert_eq!(
            parse_link_file(&path).expect("parse binary .webloc"),
            "https://example.com/binary"
        );
    }

    #[test]
    fn parse_link_file_rejects_non_http_and_missing_urls() {
        let tmp = TempDir::new("badlink");

        let file_url = tmp.write("Local.url", b"[InternetShortcut]\nURL=file:///etc/passwd\n");
        assert!(parse_link_file(&file_url).is_err());

        let script = tmp.write("Evil.url", b"[InternetShortcut]\nURL=javascript:alert(1)\n");
        assert!(parse_link_file(&script).is_err());

        let empty = tmp.write("Empty.url", b"[InternetShortcut]\nIconIndex=0\n");
        assert!(parse_link_file(&empty).is_err());

        let no_host = tmp.write("NoHost.url", b"[InternetShortcut]\nURL=https:///path\n");
        assert!(parse_link_file(&no_host).is_err());

        assert!(parse_link_file(&tmp.0.join("gone.url")).is_err());
    }
}
