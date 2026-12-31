//! Cross-platform host clipboard access without extra dependencies.
//!
//! Text is supported on Windows (Win32 clipboard), macOS (`pbpaste` /
//! `pbcopy`), and Linux (`wl-paste` / `wl-copy`, then `xclip`, then
//! `xsel`, ordered by session type). PNG images are supported on macOS
//! (`pngpaste` when present, otherwise `osascript`) and Linux
//! (`wl-paste` / `wl-copy` or `xclip` with the `image/png` target).
//! Windows image *writing* goes through a raw `CF_DIB` block built
//! from ARGB pixels (see [`write_image_argb`]); image reading on
//! Windows is not implemented yet and honestly reports `None`.
//!
//! Every failure degrades silently: reads return `None`, writes return
//! `false`, and external helper tools are killed after a short timeout
//! so a stuck tool can never hang the simulator.

#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::io::{Read, Write};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::{Command, Stdio};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::time::{Duration, Instant};

/// How long a text clipboard helper may run before it is killed.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const TEXT_TIMEOUT: Duration = Duration::from_secs(2);
/// How long an image clipboard helper may run before it is killed.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const IMAGE_TIMEOUT: Duration = Duration::from_secs(5);
/// Upper bound on captured clipboard text; anything larger is rejected.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
/// Upper bound on a captured clipboard PNG; anything larger is rejected.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;

/// Reads text from the host clipboard.
///
/// Returns `None` when the clipboard is empty, holds no text, or no
/// clipboard mechanism is available on this platform.
pub fn read_text() -> Option<String> {
    platform::read_text().filter(|text| !text.is_empty())
}

/// Writes text to the host clipboard. Returns `false` on any failure.
pub fn write_text(text: &str) -> bool {
    platform::write_text(text)
}

/// Reads a PNG image from the host clipboard, if one is present.
///
/// Returns `None` when the clipboard holds no PNG image or image access
/// is unavailable on this platform (currently Windows).
pub fn read_image_png() -> Option<Vec<u8>> {
    platform::read_image_png()
}

/// Writes a PNG image to the host clipboard.
///
/// `png` must be a complete PNG byte stream. Returns `false` on any
/// failure, including when `png` is not a PNG at all.
pub fn write_image_png(png: &[u8]) -> bool {
    if !is_png(png) {
        return false;
    }
    platform::write_image_png(png)
}

/// Writes raw `0xAARRGGBB` pixels to the host clipboard as an image
/// (the iOS Simulator's Edit > Copy Screen). Returns `false` on any
/// failure or on platforms without a raw-image clipboard path.
pub fn write_image_argb(width: u32, height: u32, pixels: &[u32]) -> bool {
    #[cfg(target_os = "windows")]
    {
        return platform::write_image_argb(width, height, pixels);
    }
    #[allow(unreachable_code)]
    false
}

/// One external clipboard helper invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
struct Candidate {
    program: &'static str,
    args: &'static [&'static str],
}

/// Linux session flavour, used only to order helper candidates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
enum Session {
    Wayland,
    X11,
    Unknown,
}

/// Classifies a Linux session from the usual environment variables.
/// Empty values count as unset. Wayland wins when both are present,
/// because XWayland selections are bridged to the Wayland clipboard.
#[allow(dead_code)]
fn session_from_env(wayland_display: Option<&str>, display: Option<&str>) -> Session {
    if wayland_display.is_some_and(|value| !value.is_empty()) {
        Session::Wayland
    } else if display.is_some_and(|value| !value.is_empty()) {
        Session::X11
    } else {
        Session::Unknown
    }
}

#[cfg(target_os = "linux")]
fn current_session() -> Session {
    session_from_env(
        std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
        std::env::var("DISPLAY").ok().as_deref(),
    )
}

/// Orders three candidates for a session: Wayland tools first on
/// Wayland (and when unknown, matching the documented preference),
/// X11 tools first on X11. Every candidate is still tried in turn, so
/// a missing tool or a bridged selection can fall through.
#[allow(dead_code)]
fn order_for_session(
    session: Session,
    wayland: Candidate,
    x11_first: Candidate,
    x11_second: Candidate,
) -> [Candidate; 3] {
    match session {
        Session::Wayland | Session::Unknown => [wayland, x11_first, x11_second],
        Session::X11 => [x11_first, x11_second, wayland],
    }
}

#[allow(dead_code)]
fn linux_read_text_candidates(session: Session) -> [Candidate; 3] {
    order_for_session(
        session,
        Candidate {
            program: "wl-paste",
            args: &["--no-newline"],
        },
        Candidate {
            program: "xclip",
            args: &["-selection", "clipboard", "-o"],
        },
        Candidate {
            program: "xsel",
            args: &["--clipboard", "--output"],
        },
    )
}

#[allow(dead_code)]
fn linux_write_text_candidates(session: Session) -> [Candidate; 3] {
    order_for_session(
        session,
        Candidate {
            program: "wl-copy",
            args: &[],
        },
        Candidate {
            program: "xclip",
            args: &["-selection", "clipboard", "-i"],
        },
        Candidate {
            program: "xsel",
            args: &["--clipboard", "--input"],
        },
    )
}

/// Image candidates have no `xsel` entry: it only serves text targets.
#[allow(dead_code)]
fn linux_read_image_candidates(session: Session) -> [Candidate; 2] {
    let wayland = Candidate {
        program: "wl-paste",
        args: &["--no-newline", "--type", "image/png"],
    };
    let x11 = Candidate {
        program: "xclip",
        args: &["-selection", "clipboard", "-t", "image/png", "-o"],
    };
    match session {
        Session::Wayland | Session::Unknown => [wayland, x11],
        Session::X11 => [x11, wayland],
    }
}

#[allow(dead_code)]
fn linux_write_image_candidates(session: Session) -> [Candidate; 2] {
    let wayland = Candidate {
        program: "wl-copy",
        args: &["--type", "image/png"],
    };
    let x11 = Candidate {
        program: "xclip",
        args: &["-selection", "clipboard", "-t", "image/png", "-i"],
    };
    match session {
        Session::Wayland | Session::Unknown => [wayland, x11],
        Session::X11 => [x11, wayland],
    }
}

#[allow(dead_code)]
const MACOS_READ_TEXT: Candidate = Candidate {
    program: "pbpaste",
    args: &[],
};
#[allow(dead_code)]
const MACOS_WRITE_TEXT: Candidate = Candidate {
    program: "pbcopy",
    args: &[],
};
#[allow(dead_code)]
const MACOS_READ_IMAGE_PNGPASTE: Candidate = Candidate {
    program: "pngpaste",
    args: &["-"],
};

/// True when `bytes` starts with the PNG signature.
#[allow(dead_code)]
fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

/// Decodes captured clipboard bytes as text. Invalid UTF-8 (for
/// example a helper that dumped image bytes instead) is rejected so
/// the next candidate can be tried. Content is returned exactly as
/// captured; nothing is trimmed.
#[allow(dead_code)]
fn decode_text(bytes: &[u8]) -> Option<String> {
    if is_png(bytes) {
        return None;
    }
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

/// Escapes a path for embedding in a double-quoted AppleScript string.
#[allow(dead_code)]
fn applescript_quote(path: &str) -> String {
    let mut quoted = String::with_capacity(path.len());
    for ch in path.chars() {
        if ch == '\\' || ch == '"' {
            quoted.push('\\');
        }
        quoted.push(ch);
    }
    quoted
}

/// A unique temporary path for handing a PNG to or from `osascript`.
#[allow(dead_code)]
fn temp_png_path() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "nyctl-clipboard-{}-{nanos}-{sequence}.png",
        std::process::id()
    ))
}

/// Runs one clipboard helper, feeding `input` to its stdin when given.
///
/// Returns the captured stdout (empty when `capture_stdout` is false)
/// only when the helper exits successfully within `timeout` and its
/// output stays within `max_output` bytes. Spawn failure, a non-zero
/// exit, a timeout, or oversized output all return `None`.
///
/// Stdout is only piped for read helpers, which never daemonize.
/// Write helpers (`wl-copy`, `xclip`, `xsel`) fork a daemon that owns
/// the selection and may inherit pipe ends, so capturing their stdout
/// could block on EOF long after the parent exits; they get
/// `Stdio::null()` instead. The stdin writer thread is detached for
/// the same reason: a successful exit already means the helper read
/// its input, and joining could hang on an inherited pipe.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn run_command(
    program: &str,
    args: &[&str],
    input: Option<&[u8]>,
    capture_stdout: bool,
    timeout: Duration,
    max_output: usize,
) -> Option<Vec<u8>> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(if capture_stdout {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::null());
    let mut child = command.spawn().ok()?;

    if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
        let bytes = bytes.to_vec();
        let _writer = std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
        });
    }

    let reader = child.stdout.take().map(|mut stdout| {
        std::thread::spawn(move || {
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 8192];
            let mut overflow = false;
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => {
                        if buffer.len() + read <= max_output {
                            buffer.extend_from_slice(&chunk[..read]);
                        } else {
                            // Keep draining so the helper never blocks
                            // on a full pipe; the result is rejected.
                            overflow = true;
                        }
                    }
                    Err(_) => break,
                }
            }
            (buffer, overflow)
        })
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => break None,
        }
    };

    let output = match reader {
        Some(reader) => reader.join().ok(),
        None => Some((Vec::new(), false)),
    };
    match (status, output) {
        (Some(status), Some((buffer, false))) if status.success() => Some(buffer),
        _ => None,
    }
}

/// Tries each read candidate in turn. Empty output counts as a miss so
/// a later candidate serving a different selection can still answer.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn read_text_via(candidates: &[Candidate]) -> Option<String> {
    for candidate in candidates {
        if let Some(bytes) = run_command(
            candidate.program,
            candidate.args,
            None,
            true,
            TEXT_TIMEOUT,
            MAX_TEXT_BYTES,
        ) {
            if let Some(text) = decode_text(&bytes).filter(|text| !text.is_empty()) {
                return Some(text);
            }
        }
    }
    None
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn write_text_via(candidates: &[Candidate], text: &str) -> bool {
    candidates.iter().any(|candidate| {
        run_command(
            candidate.program,
            candidate.args,
            Some(text.as_bytes()),
            false,
            TEXT_TIMEOUT,
            MAX_TEXT_BYTES,
        )
        .is_some()
    })
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn read_image_via(candidates: &[Candidate]) -> Option<Vec<u8>> {
    for candidate in candidates {
        if let Some(bytes) = run_command(
            candidate.program,
            candidate.args,
            None,
            true,
            IMAGE_TIMEOUT,
            MAX_IMAGE_BYTES,
        ) {
            if is_png(&bytes) {
                return Some(bytes);
            }
        }
    }
    None
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn write_image_via(candidates: &[Candidate], png: &[u8]) -> bool {
    candidates.iter().any(|candidate| {
        run_command(
            candidate.program,
            candidate.args,
            Some(png),
            false,
            IMAGE_TIMEOUT,
            MAX_IMAGE_BYTES,
        )
        .is_some()
    })
}

#[cfg(target_os = "windows")]
mod platform {
    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hwnd: isize) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn GetClipboardData(format: u32) -> isize;
        fn SetClipboardData(format: u32, hmem: isize) -> isize;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> isize;
        fn GlobalLock(hmem: isize) -> *mut u8;
        fn GlobalUnlock(hmem: isize) -> i32;
        fn GlobalSize(hmem: isize) -> usize;
        fn GlobalFree(hmem: isize) -> isize;
    }

    const CF_TEXT: u32 = 1;
    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;

    /// The clipboard can be briefly held by another application, so
    /// retry a few times before giving up.
    fn open_clipboard() -> bool {
        for attempt in 0..5 {
            if unsafe { OpenClipboard(0) } != 0 {
                return true;
            }
            if attempt < 4 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        false
    }

    pub fn read_text() -> Option<String> {
        if !open_clipboard() {
            return None;
        }
        let result = unsafe { read_text_locked() };
        unsafe { CloseClipboard() };
        result
    }

    /// Reads while the clipboard is open. Prefers `CF_UNICODETEXT` so
    /// non-ANSI text survives; falls back to the `CF_TEXT` handling
    /// this module inherited from `main.rs`.
    unsafe fn read_text_locked() -> Option<String> {
        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle != 0 {
            let ptr = GlobalLock(handle);
            if !ptr.is_null() {
                let units = GlobalSize(handle) / 2;
                let slice = std::slice::from_raw_parts(ptr.cast::<u16>(), units);
                let len = slice.iter().position(|&unit| unit == 0).unwrap_or(units);
                let text = String::from_utf16_lossy(&slice[..len]);
                GlobalUnlock(handle);
                return Some(text);
            }
        }
        let handle = GetClipboardData(CF_TEXT);
        if handle == 0 {
            return None;
        }
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            return None;
        }
        let text = std::ffi::CStr::from_ptr(ptr.cast::<std::ffi::c_char>())
            .to_string_lossy()
            .into_owned();
        GlobalUnlock(handle);
        Some(text)
    }

    pub fn write_text(text: &str) -> bool {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            // Prepare the handle before opening the clipboard so an
            // allocation failure leaves the current contents intact.
            let handle = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
            if handle == 0 {
                return false;
            }
            let dst = GlobalLock(handle);
            if dst.is_null() {
                GlobalFree(handle);
                return false;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), dst.cast::<u16>(), wide.len());
            GlobalUnlock(handle);
            if !open_clipboard() {
                GlobalFree(handle);
                return false;
            }
            EmptyClipboard();
            let placed = SetClipboardData(CF_UNICODETEXT, handle) != 0;
            if !placed {
                // Ownership only transfers to the system on success.
                GlobalFree(handle);
            }
            CloseClipboard();
            placed
        }
    }

    /// Places a 32-bit top-down DIB (`CF_DIB`) built from raw
    /// `0xAARRGGBB` pixels. Little-endian ARGB bytes are exactly
    /// BGRA, which is the layout a 32bpp `BI_RGB` DIB expects, so the
    /// pixel block is a plain memcpy — no codec needed.
    pub fn write_image_argb(width: u32, height: u32, pixels: &[u32]) -> bool {
        if width == 0 || height == 0 || pixels.len() != (width * height) as usize {
            return false;
        }
        #[repr(C)]
        struct BitmapInfoHeader {
            bi_size: u32,
            bi_width: i32,
            bi_height: i32,
            bi_planes: u16,
            bi_bit_count: u16,
            bi_compression: u32,
            bi_size_image: u32,
            bi_x_pels_per_meter: i32,
            bi_y_pels_per_meter: i32,
            bi_clr_used: u32,
            bi_clr_important: u32,
        }
        let header = BitmapInfoHeader {
            bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
            bi_width: width as i32,
            // Negative height selects top-down row order, matching the
            // framebuffer's row-major pixels.
            bi_height: -(height as i32),
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: 0, // BI_RGB
            bi_size_image: (pixels.len() * 4) as u32,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        };
        let header_bytes = std::mem::size_of::<BitmapInfoHeader>();
        let total = header_bytes + pixels.len() * 4;
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, total);
            if handle == 0 {
                return false;
            }
            let dst = GlobalLock(handle);
            if dst.is_null() {
                let _ = GlobalFree(handle);
                return false;
            }
            std::ptr::copy_nonoverlapping(
                &header as *const BitmapInfoHeader as *const u8,
                dst,
                header_bytes,
            );
            std::ptr::copy_nonoverlapping(
                pixels.as_ptr() as *const u8,
                dst.add(header_bytes),
                pixels.len() * 4,
            );
            GlobalUnlock(handle);
            if !open_clipboard() {
                let _ = GlobalFree(handle);
                return false;
            }
            EmptyClipboard();
            let placed = SetClipboardData(CF_DIB, handle) != 0;
            if !placed {
                // Ownership only transfers to the system on success.
                let _ = GlobalFree(handle);
            }
            CloseClipboard();
            placed
        }
    }

    // Reading a clipboard image back on Windows would need CF_DIB
    // parsing, which this dependency-free module does not have.
    // Report the limitation honestly instead of faking support.
    pub fn read_image_png() -> Option<Vec<u8>> {
        None
    }

    pub fn write_image_png(_png: &[u8]) -> bool {
        false
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;

    pub fn read_text() -> Option<String> {
        read_text_via(&[MACOS_READ_TEXT])
    }

    pub fn write_text(text: &str) -> bool {
        write_text_via(&[MACOS_WRITE_TEXT], text)
    }

    pub fn read_image_png() -> Option<Vec<u8>> {
        // `pngpaste` is not part of macOS; when it is missing the
        // spawn fails and the `osascript` path below takes over.
        if let Some(bytes) = run_command(
            MACOS_READ_IMAGE_PNGPASTE.program,
            MACOS_READ_IMAGE_PNGPASTE.args,
            None,
            true,
            IMAGE_TIMEOUT,
            MAX_IMAGE_BYTES,
        ) {
            if is_png(&bytes) {
                return Some(bytes);
            }
        }
        read_image_via_osascript()
    }

    fn read_image_via_osascript() -> Option<Vec<u8>> {
        let path = temp_png_path();
        let quoted = applescript_quote(&path.to_string_lossy());
        let script = format!(
            "try\n\
             set pngData to the clipboard as \u{ab}class PNGf\u{bb}\n\
             set fh to open for access POSIX file \"{quoted}\" with write permission\n\
             set eof fh to 0\n\
             write pngData to fh\n\
             close access fh\n\
             on error\n\
             error \"no PNG image on clipboard\"\n\
             end try"
        );
        let ran = run_command(
            "osascript",
            &["-e", script.as_str()],
            None,
            true,
            IMAGE_TIMEOUT,
            MAX_TEXT_BYTES,
        );
        let bytes = if ran.is_some() {
            std::fs::read(&path).ok()
        } else {
            None
        };
        let _ = std::fs::remove_file(&path);
        bytes.filter(|bytes| is_png(bytes))
    }

    pub fn write_image_png(png: &[u8]) -> bool {
        let path = temp_png_path();
        if std::fs::write(&path, png).is_err() {
            return false;
        }
        let quoted = applescript_quote(&path.to_string_lossy());
        let script = format!(
            "set the clipboard to (read (POSIX file \"{quoted}\") as \u{ab}class PNGf\u{bb})"
        );
        let placed = run_command(
            "osascript",
            &["-e", script.as_str()],
            None,
            false,
            IMAGE_TIMEOUT,
            MAX_TEXT_BYTES,
        )
        .is_some();
        let _ = std::fs::remove_file(&path);
        placed
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    pub fn read_text() -> Option<String> {
        read_text_via(&linux_read_text_candidates(current_session()))
    }

    pub fn write_text(text: &str) -> bool {
        write_text_via(&linux_write_text_candidates(current_session()), text)
    }

    pub fn read_image_png() -> Option<Vec<u8>> {
        read_image_via(&linux_read_image_candidates(current_session()))
    }

    pub fn write_image_png(png: &[u8]) -> bool {
        write_image_via(&linux_write_image_candidates(current_session()), png)
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
mod platform {
    pub fn read_text() -> Option<String> {
        None
    }

    pub fn write_text(_text: &str) -> bool {
        false
    }

    pub fn read_image_png() -> Option<Vec<u8>> {
        None
    }

    pub fn write_image_png(_png: &[u8]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn programs(candidates: &[Candidate]) -> Vec<&str> {
        candidates
            .iter()
            .map(|candidate| candidate.program)
            .collect()
    }

    #[test]
    fn session_prefers_wayland_then_x11() {
        assert_eq!(
            session_from_env(Some("wayland-1"), Some(":0")),
            Session::Wayland
        );
        assert_eq!(session_from_env(None, Some(":0")), Session::X11);
        assert_eq!(session_from_env(None, None), Session::Unknown);
    }

    #[test]
    fn session_treats_empty_values_as_unset() {
        assert_eq!(session_from_env(Some(""), Some(":0")), Session::X11);
        assert_eq!(session_from_env(Some(""), Some("")), Session::Unknown);
    }

    #[test]
    fn linux_text_candidates_follow_session() {
        assert_eq!(
            programs(&linux_read_text_candidates(Session::Wayland)),
            ["wl-paste", "xclip", "xsel"]
        );
        assert_eq!(
            programs(&linux_read_text_candidates(Session::Unknown)),
            ["wl-paste", "xclip", "xsel"]
        );
        assert_eq!(
            programs(&linux_read_text_candidates(Session::X11)),
            ["xclip", "xsel", "wl-paste"]
        );
        assert_eq!(
            programs(&linux_write_text_candidates(Session::Wayland)),
            ["wl-copy", "xclip", "xsel"]
        );
        assert_eq!(
            programs(&linux_write_text_candidates(Session::X11)),
            ["xclip", "xsel", "wl-copy"]
        );
    }

    #[test]
    fn linux_image_candidates_skip_xsel_and_request_png() {
        for session in [Session::Wayland, Session::X11, Session::Unknown] {
            for candidate in linux_read_image_candidates(session) {
                assert_ne!(candidate.program, "xsel");
                assert!(candidate.args.contains(&"image/png"));
            }
            for candidate in linux_write_image_candidates(session) {
                assert_ne!(candidate.program, "xsel");
                assert!(candidate.args.contains(&"image/png"));
            }
        }
        assert_eq!(
            programs(&linux_read_image_candidates(Session::X11)),
            ["xclip", "wl-paste"]
        );
        assert_eq!(
            programs(&linux_write_image_candidates(Session::Wayland)),
            ["wl-copy", "xclip"]
        );
    }

    #[test]
    fn linux_text_candidates_target_the_clipboard_selection() {
        for candidate in linux_read_text_candidates(Session::X11) {
            if candidate.program == "xclip" {
                assert!(candidate.args.contains(&"clipboard"));
                assert!(candidate.args.contains(&"-o"));
            }
            if candidate.program == "xsel" {
                assert!(candidate.args.contains(&"--clipboard"));
            }
        }
        // wl-paste appends a newline by default; text must be exact.
        assert!(linux_read_text_candidates(Session::Wayland)[0]
            .args
            .contains(&"--no-newline"));
    }

    #[test]
    fn is_png_checks_the_signature() {
        assert!(is_png(b"\x89PNG\r\n\x1a\nrest"));
        assert!(!is_png(b"\x89PNG"));
        assert!(!is_png(b"plain text"));
        assert!(!is_png(b""));
    }

    #[test]
    fn decode_text_is_exact_and_rejects_binary() {
        assert_eq!(decode_text("halo\n".as_bytes()).as_deref(), Some("halo\n"));
        assert_eq!(decode_text("".as_bytes()).as_deref(), Some(""));
        assert_eq!(decode_text(&[0xff, 0xfe]), None);
        assert_eq!(decode_text(b"\x89PNG\r\n\x1a\nrest"), None);
    }

    #[test]
    fn applescript_quote_escapes_quotes_and_backslashes() {
        assert_eq!(applescript_quote("/tmp/a b.png"), "/tmp/a b.png");
        assert_eq!(applescript_quote("/tmp/a\"b.png"), "/tmp/a\\\"b.png");
        assert_eq!(applescript_quote("C:\\tmp\\a.png"), "C:\\\\tmp\\\\a.png");
    }
}
