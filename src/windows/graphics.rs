use crate::config::Monitor;
use std::{ffi::c_void, mem::size_of, ptr::null_mut};
use tiny_skia::Pixmap;
use windows::{
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*},
    core::{Error, Result},
};

fn header(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Owns a top-down BGRA DIB and its memory DC. Reuse until the window changes size.
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut c_void,
    size: SIZE,
}
impl Dib {
    fn new(w: i32, h: i32) -> Result<Self> {
        if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 70_000_000 {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        unsafe {
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(None, &header(w, h), DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            if dc.0.is_null() || bits.is_null() {
                let _ = DeleteObject(bitmap.into());
                if !dc.0.is_null() {
                    let _ = DeleteDC(dc);
                }
                return Err(Error::from_hresult(E_OUTOFMEMORY));
            }
            let previous = SelectObject(dc, bitmap.into());
            if previous.0.is_null() {
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
                return Err(Error::from_hresult(E_FAIL));
            }
            Ok(Self {
                dc,
                bitmap,
                previous,
                bits,
                size: SIZE { cx: w, cy: h },
            })
        }
    }
    fn data(&mut self) -> &mut [u8] {
        // A 32-bit DIB has exactly four contiguous bytes per pixel, with no row padding.
        unsafe {
            std::slice::from_raw_parts_mut(
                self.bits.cast(),
                self.size.cx as usize * self.size.cy as usize * 4,
            )
        }
    }
}
impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[derive(Default)]
pub struct Surface(Option<Dib>);
impl Surface {
    pub fn draw(&mut self, hwnd: HWND, x: i32, y: i32, img: &Pixmap) -> Result<()> {
        let w = img.width() as i32;
        let h = img.height() as i32;
        if self
            .0
            .as_ref()
            .is_none_or(|d| d.size.cx != w || d.size.cy != h)
        {
            self.0 = Some(Dib::new(w, h)?);
        }
        let Some(dib) = self.0.as_mut() else {
            return Err(Error::from_hresult(E_FAIL));
        };
        for (dst, src) in dib
            .data()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(img.data().as_chunks::<4>().0.iter())
        {
            dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT { x, y }),
                Some(&dib.size),
                Some(dib.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
    pub fn clear(&mut self) {
        self.0 = None;
    }
}
pub fn desktop() -> RECT {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        RECT {
            left,
            top,
            right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}
pub fn bounds(m: &Monitor) -> RECT {
    RECT {
        left: m.left,
        top: m.top,
        right: m.left + m.width,
        bottom: m.top + m.height,
    }
}
pub fn screenshot(r: RECT) -> Result<image::GrayImage> {
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    let mut dib = Dib::new(w, h)?;
    unsafe {
        let screen = GetDC(None);
        if screen.0.is_null() {
            return Err(Error::from_hresult(E_FAIL));
        }
        let copy = BitBlt(
            dib.dc,
            0,
            0,
            w,
            h,
            Some(screen),
            r.left,
            r.top,
            SRCCOPY | CAPTUREBLT,
        );
        ReleaseDC(None, screen);
        copy?;
        let _ = GdiFlush();
    }
    let bytes = dib
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| ((u32::from(v[2]) * 77 + u32::from(v[1]) * 150 + u32::from(v[0]) * 29) >> 8) as u8)
        .collect::<Vec<_>>();
    image::GrayImage::from_raw(w as u32, h as u32, bytes).ok_or_else(|| Error::from_hresult(E_FAIL))
}

pub fn shell_bitmap(bitmap: HBITMAP) -> Option<Pixmap> {
    unsafe {
        let mut meta = BITMAP::default();
        if GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&mut meta as *mut BITMAP).cast()),
        ) == 0
        {
            return None;
        }
        let (w, h) = (meta.bmWidth, meta.bmHeight.abs());
        if !(1..=2048).contains(&w) || !(1..=2048).contains(&h) {
            return None;
        }
        let mut img = Pixmap::new(w as u32, h as u32)?;
        let dc = GetDC(None);
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            h as u32,
            Some(img.data_mut().as_mut_ptr().cast()),
            &mut header(w, h),
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        if lines != h {
            return None;
        }
        let opaque = img.data().as_chunks::<4>().0.iter().all(|p| p[3] == 0);
        for p in img.data_mut().as_chunks_mut::<4>().0.iter_mut() {
            p.swap(0, 2);
            if opaque {
                p[3] = 255;
            }
            for i in 0..3 {
                p[i] = p[i].min(p[3]);
            }
        }
        Some(img)
    }
}
