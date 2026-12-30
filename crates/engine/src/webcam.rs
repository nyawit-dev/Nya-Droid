//! Zero-dependency live host webcam capture.
//!
//! On Windows, uses Media Foundation (`IMFSourceReader` loaded dynamically via
//! `LoadLibraryA`/`GetProcAddress`) on a dedicated background thread:
//! - Only started when the user opens the Camera app (0 MB / 0% idle cost).
//! - Automatically stopped & releases the hardware camera on exit.
//! - Gracefully falls back to the synthetic viewfinder if unavailable/denied.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

#[derive(Clone)]
pub struct CameraFrame {
    pub width: u32,
    pub height: u32,
    /// Row-major `0xFFRRGGBB` pixels (matches `gfx::Framebuffer`).
    pub pixels: Vec<u32>,
}

pub struct WebcamCapture {
    stop: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<CameraFrame>>>,
    error: Arc<Mutex<Option<String>>>,
    active: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WebcamCapture {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let latest = Arc::new(Mutex::new(None));
        let error = Arc::new(Mutex::new(None));
        let active = Arc::new(AtomicBool::new(false));

        let s = stop.clone();
        let l = latest.clone();
        let e = error.clone();
        let a = active.clone();

        let thread = std::thread::Builder::new()
            .name("nyawit-webcam".to_owned())
            .spawn(move || {
                #[cfg(target_os = "windows")]
                if let Err(msg) = run_mf_capture(s, l, a) {
                    if let Ok(mut g) = e.lock() {
                        *g = Some(msg);
                    }
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = (s, l, a);
                    if let Ok(mut g) = e.lock() {
                        *g = Some("Webcam capture not yet implemented on this OS".to_owned());
                    }
                }
            })
            .ok();

        Self {
            stop,
            latest,
            error,
            active,
            thread,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    pub fn latest_frame(&self) -> Option<CameraFrame> {
        self.latest.lock().ok().and_then(|g| g.clone())
    }

    pub fn last_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|g| g.clone())
    }
}

impl Drop for WebcamCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(target_os = "windows")]
#[allow(non_snake_case, clippy::upper_case_acronyms)]
mod mf {
    use super::CameraFrame;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    type HRESULT = i32;
    type ULONG = u32;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct GUID {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[allow(clippy::too_many_arguments)]
    const fn guid(
        d1: u32,
        d2: u16,
        d3: u16,
        b0: u8,
        b1: u8,
        b2: u8,
        b3: u8,
        b4: u8,
        b5: u8,
        b6: u8,
        b7: u8,
    ) -> GUID {
        GUID {
            data1: d1,
            data2: d2,
            data3: d3,
            data4: [b0, b1, b2, b3, b4, b5, b6, b7],
        }
    }

    // Verified against MinGW-w64 mfapi.h / mfidl.h / mfobjects.h / mfreadwrite.h.
    const MF_VERSION: u32 = 0x0002_0070;
    const MFSTARTUP_NOSOCKET: u32 = 1;
    const MF_SOURCE_READER_FIRST_VIDEO_STREAM: u32 = 0xFFFF_FFFC;
    const COINIT_MULTITHREADED: u32 = 0;

    const MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE: GUID = guid(
        0xc60a_c5fe,
        0x252a,
        0x478f,
        0xa0,
        0xef,
        0xbc,
        0x8f,
        0xa5,
        0xf7,
        0xca,
        0xd3,
    );
    const MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID: GUID = guid(
        0x8ac3_587a,
        0x4ae7,
        0x42d8,
        0x99,
        0xe0,
        0x0a,
        0x60,
        0x13,
        0xee,
        0xf9,
        0x0f,
    );
    const MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING: GUID = guid(
        0xfb39_4f3d,
        0xccf1,
        0x42ee,
        0xbb,
        0xb3,
        0xf9,
        0xb8,
        0x45,
        0xd5,
        0x68,
        0x1d,
    );
    const MF_MT_MAJOR_TYPE: GUID = guid(
        0x48eb_a18e,
        0xf8c9,
        0x4687,
        0xbf,
        0x11,
        0x0a,
        0x74,
        0xc9,
        0xf9,
        0x6a,
        0x8f,
    );
    const MF_MT_SUBTYPE: GUID = guid(
        0xf7e3_4c9a,
        0x42e8,
        0x4714,
        0xb7,
        0x4b,
        0xcb,
        0x29,
        0xd7,
        0x2c,
        0x35,
        0xe5,
    );
    const MF_MT_FRAME_SIZE: GUID = guid(
        0x1652_c33d,
        0xd6b2,
        0x4012,
        0xb8,
        0x34,
        0x72,
        0x03,
        0x08,
        0x49,
        0xa3,
        0x7d,
    );
    const MF_MT_DEFAULT_STRIDE: GUID = guid(
        0x644b_4e48,
        0x1e02,
        0x4516,
        0xb0,
        0xeb,
        0xc0,
        0x1c,
        0xa9,
        0xd4,
        0x9a,
        0xc6,
    );
    const MF_MEDIA_TYPE_VIDEO: GUID = guid(
        0x7364_6976,
        0x0000,
        0x0010,
        0x80,
        0x00,
        0x00,
        0xaa,
        0x00,
        0x38,
        0x9b,
        0x71,
    );
    // D3DFMT_X8R8G8B8 (22 = 0x16) -> little-endian [B, G, R, X] matching Framebuffer.
    const MF_VIDEO_FORMAT_RGB32: GUID = guid(
        0x0000_0016,
        0x0000,
        0x0010,
        0x80,
        0x00,
        0x00,
        0xaa,
        0x00,
        0x38,
        0x9b,
        0x71,
    );
    const IID_IMF_MEDIA_SOURCE: GUID = guid(
        0x279a_808d,
        0xaec7,
        0x40c8,
        0x9c,
        0x6b,
        0xa6,
        0xb4,
        0x92,
        0xc7,
        0x8a,
        0x66,
    );

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(name: *const u8) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, co_init: u32) -> HRESULT;
        fn CoUninitialize();
        fn CoTaskMemFree(pv: *mut c_void);
    }

    unsafe fn com_slot(obj: *mut c_void, slot: usize) -> *mut c_void {
        let vtbl = *(obj as *mut *mut *mut c_void);
        *vtbl.add(slot)
    }

    unsafe fn com_release(obj: *mut c_void) {
        if !obj.is_null() {
            let f: extern "system" fn(*mut c_void) -> ULONG = std::mem::transmute(com_slot(obj, 2));
            let _ = f(obj);
        }
    }

    unsafe fn attr_get_u32(obj: *mut c_void, key: &GUID) -> Option<u32> {
        let f: extern "system" fn(*mut c_void, *const GUID, *mut u32) -> HRESULT =
            std::mem::transmute(com_slot(obj, 7));
        let mut out = 0u32;
        if f(obj, key, &mut out) >= 0 {
            Some(out)
        } else {
            None
        }
    }

    unsafe fn attr_get_u64(obj: *mut c_void, key: &GUID) -> Option<u64> {
        let f: extern "system" fn(*mut c_void, *const GUID, *mut u64) -> HRESULT =
            std::mem::transmute(com_slot(obj, 8));
        let mut out = 0u64;
        if f(obj, key, &mut out) >= 0 {
            Some(out)
        } else {
            None
        }
    }

    unsafe fn attr_set_u32(obj: *mut c_void, key: &GUID, val: u32) -> HRESULT {
        let f: extern "system" fn(*mut c_void, *const GUID, u32) -> HRESULT =
            std::mem::transmute(com_slot(obj, 21));
        f(obj, key, val)
    }

    unsafe fn attr_set_guid(obj: *mut c_void, key: &GUID, val: &GUID) -> HRESULT {
        let f: extern "system" fn(*mut c_void, *const GUID, *const GUID) -> HRESULT =
            std::mem::transmute(com_slot(obj, 24));
        f(obj, key, val)
    }

    unsafe fn activate_object(act: *mut c_void, iid: &GUID, out: *mut *mut c_void) -> HRESULT {
        let f: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT =
            std::mem::transmute(com_slot(act, 33));
        f(act, iid, out)
    }

    unsafe fn activate_shutdown(act: *mut c_void) {
        let f: extern "system" fn(*mut c_void) -> HRESULT = std::mem::transmute(com_slot(act, 34));
        let _ = f(act);
    }

    unsafe fn reader_get_current_type(
        reader: *mut c_void,
        stream: u32,
        out: *mut *mut c_void,
    ) -> HRESULT {
        let f: extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT =
            std::mem::transmute(com_slot(reader, 6));
        f(reader, stream, out)
    }

    unsafe fn reader_set_current_type(
        reader: *mut c_void,
        stream: u32,
        media_type: *mut c_void,
    ) -> HRESULT {
        let f: extern "system" fn(*mut c_void, u32, *mut u32, *mut c_void) -> HRESULT =
            std::mem::transmute(com_slot(reader, 7));
        f(reader, stream, std::ptr::null_mut(), media_type)
    }

    unsafe fn reader_read_sample(
        reader: *mut c_void,
        stream: u32,
        out_flags: *mut u32,
        out_sample: *mut *mut c_void,
    ) -> HRESULT {
        let f: extern "system" fn(
            *mut c_void,
            u32,
            u32,
            *mut u32,
            *mut u32,
            *mut i64,
            *mut *mut c_void,
        ) -> HRESULT = std::mem::transmute(com_slot(reader, 9));
        let mut actual = 0u32;
        let mut ts = 0i64;
        f(
            reader,
            stream,
            0,
            &mut actual,
            out_flags,
            &mut ts,
            out_sample,
        )
    }

    unsafe fn sample_to_buffer(sample: *mut c_void, out: *mut *mut c_void) -> HRESULT {
        let f: extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
            std::mem::transmute(com_slot(sample, 41));
        f(sample, out)
    }

    unsafe fn buffer_lock(
        buf: *mut c_void,
        out_ptr: *mut *mut u8,
        out_max: *mut u32,
        out_cur: *mut u32,
    ) -> HRESULT {
        let f: extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32) -> HRESULT =
            std::mem::transmute(com_slot(buf, 3));
        f(buf, out_ptr, out_max, out_cur)
    }

    unsafe fn buffer_unlock(buf: *mut c_void) {
        let f: extern "system" fn(*mut c_void) -> HRESULT = std::mem::transmute(com_slot(buf, 4));
        let _ = f(buf);
    }

    unsafe fn load_sym(dll: *mut c_void, name: &'static [u8]) -> Result<*mut c_void, String> {
        let p = GetProcAddress(dll, name.as_ptr());
        if p.is_null() {
            Err(format!(
                "missing symbol {:?}",
                String::from_utf8_lossy(name)
            ))
        } else {
            Ok(p)
        }
    }

    pub fn run_mf_capture(
        stop: Arc<AtomicBool>,
        latest: Arc<Mutex<Option<CameraFrame>>>,
        active: Arc<AtomicBool>,
    ) -> Result<(), String> {
        unsafe {
            let mfplat = LoadLibraryA(c"mfplat.dll".as_ptr().cast());
            let mf_dll = LoadLibraryA(c"mf.dll".as_ptr().cast());
            let mfrw = LoadLibraryA(c"mfreadwrite.dll".as_ptr().cast());
            if mfplat.is_null() || mf_dll.is_null() || mfrw.is_null() {
                return Err("Media Foundation DLLs unavailable".to_owned());
            }

            let mf_startup: extern "system" fn(u32, u32) -> HRESULT =
                std::mem::transmute(load_sym(mfplat, b"MFStartup\0")?);
            let mf_shutdown: extern "system" fn() -> HRESULT =
                std::mem::transmute(load_sym(mfplat, b"MFShutdown\0")?);
            let mf_create_attrs: extern "system" fn(*mut *mut c_void, u32) -> HRESULT =
                std::mem::transmute(load_sym(mfplat, b"MFCreateAttributes\0")?);
            let mf_create_type: extern "system" fn(*mut *mut c_void) -> HRESULT =
                std::mem::transmute(load_sym(mfplat, b"MFCreateMediaType\0")?);
            let mf_enum_devices: extern "system" fn(
                *mut c_void,
                *mut *mut *mut c_void,
                *mut u32,
            ) -> HRESULT = std::mem::transmute(load_sym(mf_dll, b"MFEnumDeviceSources\0")?);
            let mf_create_reader: extern "system" fn(
                *mut c_void,
                *mut c_void,
                *mut *mut c_void,
            ) -> HRESULT =
                std::mem::transmute(load_sym(mfrw, b"MFCreateSourceReaderFromMediaSource\0")?);

            let com_hr = CoInitializeEx(std::ptr::null_mut(), COINIT_MULTITHREADED);
            let mf_hr = mf_startup(MF_VERSION, MFSTARTUP_NOSOCKET);
            if mf_hr < 0 {
                if com_hr >= 0 {
                    CoUninitialize();
                }
                return Err(format!("MFStartup failed: 0x{mf_hr:08x}"));
            }

            let res = capture_loop(
                &stop,
                &latest,
                &active,
                mf_create_attrs,
                mf_create_type,
                mf_enum_devices,
                mf_create_reader,
            );

            active.store(false, Ordering::Relaxed);
            let _ = mf_shutdown();
            if com_hr >= 0 {
                CoUninitialize();
            }
            res
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn capture_loop(
        stop: &AtomicBool,
        latest: &Mutex<Option<CameraFrame>>,
        active: &AtomicBool,
        mf_create_attrs: extern "system" fn(*mut *mut c_void, u32) -> HRESULT,
        mf_create_type: extern "system" fn(*mut *mut c_void) -> HRESULT,
        mf_enum_devices: extern "system" fn(
            *mut c_void,
            *mut *mut *mut c_void,
            *mut u32,
        ) -> HRESULT,
        mf_create_reader: extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT,
    ) -> Result<(), String> {
        let mut enum_attrs: *mut c_void = std::ptr::null_mut();
        if mf_create_attrs(&mut enum_attrs, 1) < 0 || enum_attrs.is_null() {
            return Err("MFCreateAttributes failed".to_owned());
        }
        let _ = attr_set_guid(
            enum_attrs,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        );

        let mut devices: *mut *mut c_void = std::ptr::null_mut();
        let mut count: u32 = 0;
        let hr = mf_enum_devices(enum_attrs, &mut devices, &mut count);
        com_release(enum_attrs);
        if hr < 0 || count == 0 || devices.is_null() {
            if !devices.is_null() {
                CoTaskMemFree(devices.cast());
            }
            return Err("No camera found (or access denied)".to_owned());
        }

        let dev0 = *devices;
        let mut source: *mut c_void = std::ptr::null_mut();
        let act_hr = activate_object(dev0, &IID_IMF_MEDIA_SOURCE, &mut source);
        if act_hr < 0 || source.is_null() {
            for i in 0..count as usize {
                com_release(*devices.add(i));
            }
            CoTaskMemFree(devices.cast());
            return Err(format!("Camera activate failed: 0x{act_hr:08x}"));
        }

        let mut reader_attrs: *mut c_void = std::ptr::null_mut();
        if mf_create_attrs(&mut reader_attrs, 1) >= 0 && !reader_attrs.is_null() {
            let _ = attr_set_u32(reader_attrs, &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        }
        let mut reader: *mut c_void = std::ptr::null_mut();
        let r_hr = mf_create_reader(source, reader_attrs, &mut reader);
        com_release(reader_attrs);
        com_release(source);
        if r_hr < 0 || reader.is_null() {
            activate_shutdown(dev0);
            for i in 0..count as usize {
                com_release(*devices.add(i));
            }
            CoTaskMemFree(devices.cast());
            return Err(format!("SourceReader failed: 0x{r_hr:08x}"));
        }

        // Request uncompressed RGB32 so Media Foundation handles NV12/YUY2/MJPEG conversion.
        let mut want_type: *mut c_void = std::ptr::null_mut();
        if mf_create_type(&mut want_type) >= 0 && !want_type.is_null() {
            let _ = attr_set_guid(want_type, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO);
            let _ = attr_set_guid(want_type, &MF_MT_SUBTYPE, &MF_VIDEO_FORMAT_RGB32);
            let set_hr =
                reader_set_current_type(reader, MF_SOURCE_READER_FIRST_VIDEO_STREAM, want_type);
            com_release(want_type);
            if set_hr < 0 {
                com_release(reader);
                activate_shutdown(dev0);
                for i in 0..count as usize {
                    com_release(*devices.add(i));
                }
                CoTaskMemFree(devices.cast());
                return Err(format!("RGB32 format negotiation failed: 0x{set_hr:08x}"));
            }
        }

        // Read actual negotiated width, height, and stride.
        let (mut frame_w, mut frame_h, mut stride): (u32, u32, i32) = (640, 480, 640 * 4);
        let mut cur_type: *mut c_void = std::ptr::null_mut();
        if reader_get_current_type(reader, MF_SOURCE_READER_FIRST_VIDEO_STREAM, &mut cur_type) >= 0
            && !cur_type.is_null()
        {
            if let Some(packed) = attr_get_u64(cur_type, &MF_MT_FRAME_SIZE) {
                frame_w = (packed >> 32) as u32;
                frame_h = (packed & 0xFFFF_FFFF) as u32;
            }
            stride = attr_get_u32(cur_type, &MF_MT_DEFAULT_STRIDE)
                .map(|u| u as i32)
                .unwrap_or((frame_w * 4) as i32);
            com_release(cur_type);
        }
        if frame_w == 0 || frame_h == 0 {
            frame_w = 640;
            frame_h = 480;
            stride = 640 * 4;
        }
        let abs_stride = stride.unsigned_abs().max(frame_w * 4) as usize;
        let bottom_up = stride < 0;

        active.store(true, Ordering::Relaxed);
        let mut scratch: Vec<u32> = Vec::with_capacity((frame_w * frame_h) as usize);

        while !stop.load(Ordering::Relaxed) {
            let mut flags = 0u32;
            let mut sample: *mut c_void = std::ptr::null_mut();
            let hr = reader_read_sample(
                reader,
                MF_SOURCE_READER_FIRST_VIDEO_STREAM,
                &mut flags,
                &mut sample,
            );
            if hr < 0 {
                break;
            }
            if sample.is_null() {
                std::thread::sleep(std::time::Duration::from_millis(12));
                continue;
            }
            let mut buf: *mut c_void = std::ptr::null_mut();
            if sample_to_buffer(sample, &mut buf) >= 0 && !buf.is_null() {
                let mut ptr: *mut u8 = std::ptr::null_mut();
                let mut max_len = 0u32;
                let mut cur_len = 0u32;
                if buffer_lock(buf, &mut ptr, &mut max_len, &mut cur_len) >= 0 && !ptr.is_null() {
                    let needed = abs_stride.saturating_mul(frame_h as usize);
                    if (cur_len as usize) >= needed {
                        scratch.clear();
                        let w = frame_w as usize;
                        let h = frame_h as usize;
                        for y in 0..h {
                            let sy = if bottom_up { h - 1 - y } else { y };
                            let row = ptr.add(sy * abs_stride) as *const u32;
                            for x in 0..w {
                                // RGB32 is little-endian [B, G, R, X] -> force opaque alpha 0xFF.
                                scratch.push(row.add(x).read_unaligned() | 0xFF00_0000);
                            }
                        }
                        if let Ok(mut g) = latest.lock() {
                            *g = Some(CameraFrame {
                                width: frame_w,
                                height: frame_h,
                                pixels: scratch.clone(),
                            });
                        }
                    }
                    buffer_unlock(buf);
                }
                com_release(buf);
            }
            com_release(sample);
            std::thread::sleep(std::time::Duration::from_millis(16));
        }

        com_release(reader);
        activate_shutdown(dev0);
        for i in 0..count as usize {
            com_release(*devices.add(i));
        }
        CoTaskMemFree(devices.cast());
        Ok(())
    }
}

#[cfg(target_os = "windows")]
use mf::run_mf_capture;
