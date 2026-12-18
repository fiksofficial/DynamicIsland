//! Screen images are transient grayscale buffers and only exist during an explicit scan.
use super::graphics;
use std::{mem::size_of, ptr};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*, Ole::CF_UNICODETEXT,
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Result, w},
};

pub fn decode(img: image::GrayImage) -> Option<String> {
    fn read(image: image::GrayImage) -> Option<String> {
        let mut prepared = rqrr::PreparedImage::prepare(image);
        prepared.detect_grids().into_iter().find_map(|g| {
            g.decode()
                .ok()
                .map(|(_, text)| text)
                .filter(|s| !s.is_empty())
        })
    }
    let mut img = img;
    if img.width() > 5500 || img.height() > 3500 {
        img = image::imageops::thumbnail(&img, 5500, 3500);
    }
    if let Some(code) = read(img.clone()) {
        return Some(code);
    }
    image::imageops::invert(&mut img);
    read(img)
}
pub fn copy(hwnd: HWND, s: &str) -> Result<()> {
    let data: Vec<u16> = s.encode_utf16().chain([0]).collect();
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, data.len() * size_of::<u16>())?;
        let out = GlobalLock(mem);
        if out.is_null() {
            let _ = GlobalFree(Some(mem));
            return Err(windows::core::Error::from_hresult(E_OUTOFMEMORY));
        }
        ptr::copy_nonoverlapping(data.as_ptr(), out.cast(), data.len());
        let _ = GlobalUnlock(mem);
        let result = OpenClipboard(Some(hwnd)).and_then(|_| {
            let result = EmptyClipboard().and_then(|_| {
                SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(mem.0))).map(|_| ())
            });
            let _ = CloseClipboard();
            result
        });
        if result.is_err() {
            let _ = GlobalFree(Some(mem));
        }
        result
    }
}

fn normalized(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        right: a.x.max(b.x),
        top: a.y.min(b.y),
        bottom: a.y.max(b.y),
    }
}
fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}
fn border(hwnd: HWND, a: POINT, b: POINT, bounds: RECT) {
    let r = normalized(a, b);
    unsafe {
        let dc = GetDC(Some(hwnd));
        let local = RECT {
            left: r.left - bounds.left,
            top: r.top - bounds.top,
            right: r.right - bounds.left,
            bottom: r.bottom - bounds.top,
        };
        let _ = DrawFocusRect(dc, &local);
        ReleaseDC(Some(hwnd), dc);
    }
}

// Focus/capture messages are sent synchronously and never reach the GetMessage loop.
unsafe extern "system" fn picker_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if matches!(msg, WM_KILLFOCUS | WM_CANCELMODE | WM_CAPTURECHANGED) {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

/// A modal, cross-monitor selector. Escape, right click and loss of activation all cancel.
pub fn pick() -> Option<RECT> {
    unsafe {
        let r = graphics::desktop();
        let class = w!("DynamicIsland.Rust.QrPicker");
        let instance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        let spec = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(picker_proc),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_CROSS).ok()?,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        let _ = RegisterClassW(&spec);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            class,
            w!("Выделите QR-код · Esc для отмены"),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(instance),
            None,
        )
        .ok()?;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 80, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        let mut start = None;
        let mut last = POINT::default();
        let mut msg = MSG::default();
        let mut selection = None;
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.hwnd == hwnd {
                match msg.message {
                    WM_LBUTTONDOWN => {
                        last = cursor();
                        start = Some(last);
                        SetCapture(hwnd);
                        continue;
                    }
                    WM_MOUSEMOVE if start.is_some() => {
                        if let Some(a) = start {
                            border(hwnd, a, last, r);
                            last = cursor();
                            border(hwnd, a, last, r);
                        }
                        continue;
                    }
                    WM_LBUTTONUP => {
                        if let Some(a) = start {
                            let area = normalized(a, cursor());
                            if area.right - area.left > 8 && area.bottom - area.top > 8 {
                                selection = Some(area);
                            }
                            break;
                        }
                    }
                    WM_KEYDOWN if msg.wParam.0 == VK_ESCAPE.0 as usize => break,
                    WM_RBUTTONDOWN | WM_CLOSE | WM_CANCELMODE | WM_KILLFOCUS => break,
                    _ => {}
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if msg.message == WM_QUIT {
            PostQuitMessage(msg.wParam.0 as i32);
        }
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
        let _ = windows::Win32::Graphics::Dwm::DwmFlush();
        selection
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qr_region_supports_negative_origin_and_reverse_drag() {
        let r = normalized(POINT { x: 0, y: 100 }, POINT { x: -300, y: 20 });
        assert_eq!((r.left, r.top, r.right, r.bottom), (-300, 20, 0, 100));
    }
    #[test]
    fn qr_decode_and_inverted_code() {
        let mut image = image::load_from_memory(include_bytes!("fixtures/qr.png"))
            .unwrap()
            .to_luma8();
        assert_eq!(
            decode(image.clone()).as_deref(),
            Some("DynamicIsland / Rust / test")
        );
        image::imageops::invert(&mut image);
        assert_eq!(
            decode(image).as_deref(),
            Some("DynamicIsland / Rust / test")
        );
        assert!(decode(image::GrayImage::new(128, 128)).is_none());
    }
}
