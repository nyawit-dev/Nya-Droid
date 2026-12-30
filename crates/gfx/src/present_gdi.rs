//! Lightweight Win32 GDI presenter (zero GPU driver overhead).
//!
//! Directly blits [`super::Framebuffer`]'s native `0xAARRGGBB` (little-endian
//! BGRA) pixels via `StretchDIBits` with a top-down 32-bit `BI_RGB` DIB.
//! Avoids loading DX12/Vulkan/shader-compiler DLLs (~240 MB on Intel GPUs),
//! keeping simulator idle RAM well under 60 MB on Windows.

use super::Framebuffer;
use std::ffi::c_void;
use std::sync::Arc;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

const DIB_RGB_COLORS: u32 = 0;
const SRCCOPY: u32 = 0x00CC_0020;
const BI_RGB: u32 = 0;
const COLORONCOLOR: i32 = 3;
const HALFTONE: i32 = 4;

#[repr(C)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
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

#[repr(C)]
struct BitmapInfo {
    bmi_header: BitmapInfoHeader,
    bmi_colors: [u32; 1],
}

#[link(name = "user32")]
extern "system" {
    fn GetDC(hwnd: isize) -> isize;
    fn ReleaseDC(hwnd: isize, hdc: isize) -> i32;
    fn GetClientRect(hwnd: isize, rect: *mut Rect) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn SetStretchBltMode(hdc: isize, mode: i32) -> i32;
    fn SetBrushOrgEx(hdc: isize, x: i32, y: i32, lppt: *mut c_void) -> i32;
    fn StretchDIBits(
        hdc: isize,
        x_dest: i32,
        y_dest: i32,
        dest_width: i32,
        dest_height: i32,
        x_src: i32,
        y_src: i32,
        src_width: i32,
        src_height: i32,
        lp_bits: *const c_void,
        lpbmi: *const BitmapInfo,
        i_usage: u32,
        rop: u32,
    ) -> i32;
}

/// Zero-copy CPU-to-window presenter backed by Win32 GDI.
pub struct GdiPresenter {
    hwnd: isize,
    _window: Arc<winit::window::Window>,
}

impl GdiPresenter {
    /// Create a GDI presenter bound to `window`'s Win32 `HWND`.
    pub fn new(window: Arc<winit::window::Window>) -> Result<Self, String> {
        let handle = window
            .window_handle()
            .map_err(|e| format!("window_handle failed: {e}"))?;
        let hwnd = match handle.as_raw() {
            RawWindowHandle::Win32(h) => h.hwnd.get(),
            other => return Err(format!("expected Win32 window handle, got {other:?}")),
        };
        Ok(Self {
            hwnd,
            _window: window,
        })
    }

    pub fn resize(&mut self, _width: u32, _height: u32) {
        // Client dimensions are queried dynamically via GetClientRect on present.
    }

    /// Blit `fb` directly to the window client area with zero staging copy.
    pub fn present(&mut self, fb: &Framebuffer) -> Result<(), String> {
        if fb.width == 0 || fb.height == 0 || fb.pixels.is_empty() {
            return Ok(());
        }
        unsafe {
            let mut rect = Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetClientRect(self.hwnd, &mut rect) == 0 {
                return Err("GetClientRect failed".to_owned());
            }
            let dst_w = (rect.right - rect.left).max(1);
            let dst_h = (rect.bottom - rect.top).max(1);

            let hdc = GetDC(self.hwnd);
            if hdc == 0 {
                return Err("GetDC returned null".to_owned());
            }

            let src_w = fb.width as i32;
            let src_h = fb.height as i32;
            if dst_w == src_w && dst_h == src_h {
                SetStretchBltMode(hdc, COLORONCOLOR);
            } else {
                SetStretchBltMode(hdc, HALFTONE);
                SetBrushOrgEx(hdc, 0, 0, std::ptr::null_mut());
            }

            let bmi = BitmapInfo {
                bmi_header: BitmapInfoHeader {
                    bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                    bi_width: src_w,
                    // Negative height selects top-down DIB matching Framebuffer row order.
                    bi_height: -src_h,
                    bi_planes: 1,
                    bi_bit_count: 32,
                    bi_compression: BI_RGB,
                    bi_size_image: 0,
                    bi_x_pels_per_meter: 0,
                    bi_y_pels_per_meter: 0,
                    bi_clr_used: 0,
                    bi_clr_important: 0,
                },
                bmi_colors: [0],
            };

            let copied = StretchDIBits(
                hdc,
                0,
                0,
                dst_w,
                dst_h,
                0,
                0,
                src_w,
                src_h,
                fb.pixels.as_ptr().cast::<c_void>(),
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            ReleaseDC(self.hwnd, hdc);

            if copied == 0 {
                return Err("StretchDIBits failed".to_owned());
            }
        }
        Ok(())
    }
}
