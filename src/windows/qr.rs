//! Screen images are transient grayscale buffers and only exist during an explicit scan.
use super::{graphics, window};
use crate::app::{App, Notice, NoticeKind, NoticeTarget};
use std::cell::Cell;
use windows::{
    Foundation::Uri,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, w},
};

pub fn decode(img: image::GrayImage) -> Option<String> {
    fn read(image: image::GrayImage) -> Option<String> {
        let mut prepared = rqrr::PreparedImage::prepare(image);
        prepared.detect_grids().into_iter().find_map(|g| {
            g.decode()
                .ok()
                .map(|(_, text)| text)
                .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
        })
    }
    let mut img = img;
    let ratio = (img.width() as f64 / 5500.).max(img.height() as f64 / 3500.);
    if ratio > 1. {
        let size = |n: u32| (n as f64 / ratio).round().max(1.) as u32;
        img = image::imageops::thumbnail(&img, size(img.width()), size(img.height()));
    }
    if let Some(code) = read(img.clone()) {
        return Some(code);
    }
    image::imageops::invert(&mut img);
    read(img)
}

fn web_link(text: &str) -> Option<String> {
    let (scheme, rest) = text.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || text
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\')
        || rest.starts_with(['/', '?', '#'])
    {
        return None;
    }
    let uri = Uri::CreateUri(&HSTRING::from(text)).ok()?;
    if uri.Host().ok()?.is_empty()
        || !uri.UserName().ok()?.is_empty()
        || !uri.Password().ok()?.is_empty()
    {
        return None;
    }
    Some(uri.AbsoluteUri().ok()?.to_string_lossy())
}

pub(super) fn report(
    a: &mut App,
    result: Option<&str>,
    area: bool,
    copy: impl FnOnce(&str) -> bool,
) {
    let Some(text) = result.map(str::trim).filter(|s| !s.is_empty()) else {
        a.message(
            NoticeKind::NoQr,
            "QR-код не найден",
            if area {
                "В выбранной области его не видно"
            } else {
                "На экране его не видно"
            },
            true,
        );
        return;
    };
    let target = web_link(text).map(NoticeTarget::Link);
    let title = match (target.is_some(), copy(text)) {
        (true, true) => "Скопировано · клик откроет",
        (true, false) => "Ссылка · клик откроет",
        (false, true) => "Текст скопирован",
        (false, false) => "Не удалось скопировать",
    };
    a.notify(
        Notice {
            title: title.into(),
            detail: text.lines().collect::<Vec<_>>().join(" "),
            kind: NoticeKind::Qr,
            target,
        },
        7.,
        true,
    );
}
fn normalized(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        right: a.x.max(b.x),
        top: a.y.min(b.y),
        bottom: a.y.max(b.y),
    }
}
// There is one selector on the UI thread. Keep its state out of the main window
// so timer expiry and activation changes can cancel it without a nested pump.
#[derive(Clone, Copy, Default)]
struct Selection {
    anchor: Option<POINT>,
    area: RECT,
    dpi: u32,
}
impl Selection {
    fn finish(&mut self, end: POINT) -> Option<RECT> {
        let area = normalized(self.anchor.take()?, end);
        self.area = RECT::default();
        let side = (self.dpi as i32 + 5) / 6; // 16 DIPs
        (area.right - area.left >= side && area.bottom - area.top >= side).then_some(area)
    }
}
thread_local! {static SELECTION:Cell<Option<Selection>>=const {Cell::new(None)};}
pub(super) fn picking() -> bool {
    SELECTION.get().is_some()
}
const HOLE: COLORREF = COLORREF(0x010101);
fn finish(selection: Option<RECT>) {
    if SELECTION.take().is_some() {
        window::queue(window::Event::Pick(selection));
    }
}
unsafe extern "system" fn picker_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let Some(mut s) = SELECTION.get() else {
            return DefWindowProcW(hwnd, msg, w, l);
        };
        match msg {
            WM_LBUTTONDOWN => {
                s.anchor = Some(window::point(l));
                SELECTION.set(Some(s));
                SetCapture(hwnd);
                if GetCapture() != hwnd {
                    finish(None);
                }
            }
            WM_MOUSEMOVE if s.anchor.is_some() => {
                let area = normalized(s.anchor.unwrap(), window::point(l));
                if s.area != area {
                    let previous = s.area;
                    s.area = area;
                    SELECTION.set(Some(s));
                    let _ = InvalidateRect(Some(hwnd), Some(&previous), false);
                    let _ = InvalidateRect(Some(hwnd), Some(&area), false);
                }
            }
            WM_LBUTTONUP if s.anchor.is_some() => {
                let selection = s.finish(window::point(l));
                SELECTION.set(Some(s)); // Releasing our own capture is not a cancellation.
                let _ = ReleaseCapture();
                if let Some(mut area) = selection {
                    let mut origin = POINT::default();
                    if ClientToScreen(hwnd, &mut origin).as_bool() {
                        area.left += origin.x;
                        area.right += origin.x;
                        area.top += origin.y;
                        area.bottom += origin.y;
                        finish(Some(area));
                    } else {
                        finish(None);
                    }
                } else {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                FillRect(dc, &ps.rcPaint, HBRUSH(GetStockObject(BLACK_BRUSH).0));
                let r = s.area;
                if r.right > r.left && r.bottom > r.top {
                    let pen = SelectObject(dc, GetStockObject(NULL_PEN));
                    let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
                    let diameter = (s.dpi / 8) as i32;
                    let inset = ((s.dpi + 32) / 64) as i32;
                    SetDCBrushColor(dc, COLORREF(0xffffff));
                    let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, diameter, diameter);
                    if r.right - r.left > 2 * inset && r.bottom - r.top > 2 * inset {
                        SetDCBrushColor(dc, HOLE);
                        let _ = RoundRect(
                            dc,
                            r.left + inset,
                            r.top + inset,
                            r.right - inset,
                            r.bottom - inset,
                            diameter,
                            diameter,
                        );
                    }
                    SelectObject(dc, brush);
                    SelectObject(dc, pen);
                }
                let _ = EndPaint(hwnd, &ps);
            }
            WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => finish(None),
            WM_CAPTURECHANGED if s.anchor.is_some() => finish(None),
            WM_RBUTTONUP | WM_KILLFOCUS | WM_CANCELMODE | WM_CLOSE | WM_DISPLAYCHANGE => {
                finish(None)
            }
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
        LRESULT(0)
    }
}

pub(super) struct Picker(HWND);
impl Picker {
    pub(super) fn open() -> Option<Self> {
        Self::over(graphics::desktop())
    }
    fn over(r: RECT) -> Option<Self> {
        unsafe {
            let class = w!("DynamicIsland.Rust.QrPicker");
            let instance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
            let spec = WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: Some(picker_proc),
                lpszClassName: class,
                hCursor: LoadCursorW(None, IDC_CROSS).ok()?,
                ..Default::default()
            };
            if RegisterClassW(&spec) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return None;
            }
            // Leave one row uncovered so Windows doesn't enter full-screen quiet hours.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
                class,
                w!("Выделите QR-код · Esc для отмены"),
                WS_POPUP,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top - 1,
                None,
                None,
                Some(instance),
                None,
            )
            .ok()?;
            let picker = Self(hwnd);
            SetLayeredWindowAttributes(hwnd, HOLE, 128, LWA_ALPHA | LWA_COLORKEY).ok()?;
            SELECTION.set(Some(Selection {
                dpi: GetDpiForWindow(hwnd),
                ..Default::default()
            }));
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
            let _ = UpdateWindow(hwnd);
            Some(picker)
        }
    }
}
impl Drop for Picker {
    fn drop(&mut self) {
        SELECTION.set(None);
        unsafe {
            if GetCapture() == self.0 {
                let _ = ReleaseCapture();
            }
            let _ = DestroyWindow(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Run explicitly on an unlocked desktop. All mouse messages go to our own
    // 200 px picker and only the published fixture underneath it is captured.
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn native_picker_retries_then_reads_the_unshaded_fixture_and_cancels() {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
        };
        // The test binary doesn't carry the GUI manifest. Use physical pixels just as the app does.
        let old =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let (x, y) = (96, 240);
        let rect = RECT {
            left: x,
            top: y,
            right: x + 200,
            bottom: y + 200,
        };
        let mut sample = window::Window::new(true).unwrap();
        let code = tiny_skia::Pixmap::decode_png(include_bytes!("fixtures/qr.png")).unwrap();
        let mut graphic = tiny_skia::Pixmap::new(200, 200).unwrap();
        graphic.fill(tiny_skia::Color::WHITE);
        graphic.draw_pixmap(
            26,
            26,
            code.as_ref(),
            &Default::default(),
            tiny_skia::Transform::identity(),
            None,
        );
        sample.show(x, y, &graphic, false, 255).unwrap();
        let send = |p: &Picker, msg, w, pos: i32| unsafe {
            let _ = SendMessageW(
                p.0,
                msg,
                Some(WPARAM(w)),
                Some(LPARAM(((pos << 16) | pos) as isize)),
            );
        };
        let picker = Picker::over(rect).unwrap();
        send(&picker, WM_LBUTTONDOWN, 1, 30);
        send(&picker, WM_LBUTTONUP, 0, 32);
        assert!(picking() && window::events().is_empty());
        send(&picker, WM_LBUTTONDOWN, 1, 182);
        send(&picker, WM_MOUSEMOVE, 1, 18);
        unsafe {
            let _ = UpdateWindow(picker.0);
            windows::Win32::Graphics::Dwm::DwmFlush().unwrap();
        }
        let shown = graphics::screenshot(rect).unwrap();
        let pixel = |i| shown.get_pixel(i, i).0[0];
        assert!(
            (110..=150).contains(&pixel(5)) && pixel(24) > 230,
            "shade {}, selection {}",
            pixel(5),
            pixel(24)
        );
        send(&picker, WM_LBUTTONUP, 0, 18);
        let Some(window::Event::Pick(Some(area))) = window::events().pop_front() else {
            panic!("no selection");
        };
        assert_eq!(
            area,
            RECT {
                left: x + 18,
                top: y + 18,
                right: x + 182,
                bottom: y + 182
            }
        );
        drop(picker);
        unsafe {
            windows::Win32::Graphics::Dwm::DwmFlush().unwrap();
        }
        assert_eq!(
            decode(graphics::screenshot(area).unwrap()).as_deref(),
            Some("DynamicIsland / Rust / test")
        );
        for (msg, key) in [(WM_KEYDOWN, VK_ESCAPE.0 as usize), (WM_RBUTTONUP, 0)] {
            let p = Picker::over(rect).unwrap();
            send(&p, WM_LBUTTONDOWN, 1, 60);
            send(&p, msg, key, 90);
            drop(p);
            assert!(matches!(
                window::events().as_slices(),
                ([window::Event::Pick(None)], [])
            ));
        }
        drop(sample);
        unsafe {
            let _ = SetThreadDpiAwarenessContext(old);
        }
    }

    #[test]
    fn accidental_click_can_be_retried_at_the_dpi_threshold() {
        let mut s = Selection {
            anchor: Some(POINT { x: 10, y: 10 }),
            dpi: 144,
            ..Default::default()
        };
        assert_eq!(s.finish(POINT { x: 33, y: 55 }), None);
        assert_eq!(s.anchor, None);
        s.anchor = Some(POINT { x: 34, y: 34 });
        assert_eq!(
            s.finish(POINT { x: 10, y: 10 }),
            Some(RECT {
                left: 10,
                top: 10,
                right: 34,
                bottom: 34
            })
        );
    }
    #[test]
    fn qr_links_require_an_absolute_web_address_and_do_not_leak_to_next_notice() {
        let _apt = super::super::Apartment::mta().unwrap();
        for text in [
            "file:///C:/file",
            "https://",
            "https:///test",
            "https://a.example/\ncmd",
            "https://user@host.example/",
            "https://foo.example/\\bar",
        ] {
            assert!(web_link(text).is_none(), "{text}");
        }
        let mut a = App::default();
        report(
            &mut a,
            Some("  HTTPS://example.org/read?q=1\r\n"),
            true,
            |s| {
                assert_eq!(s, "HTTPS://example.org/read?q=1");
                false
            },
        );
        assert!(
            matches!(&a.notice.target,Some(NoticeTarget::Link(url)) if url.eq_ignore_ascii_case("https://example.org/read?q=1"))
        );
        assert_eq!(a.notice.title, "Ссылка · клик откроет");
        a.tick(6.9);
        assert_eq!(a.view(), crate::app::View::Notice);
        report(&mut a, Some(" первая\r\nвторая "), false, |s| {
            s == "первая\r\nвторая"
        });
        assert_eq!(a.notice.title, "Текст скопирован");
        assert_eq!(a.notice.detail, "первая вторая");
        assert!(a.notice.target.is_none());
        for area in [true, false] {
            report(&mut a, None, area, |_| {
                panic!("empty scan overwritten clipboard")
            });
            assert_eq!(a.notice.kind, NoticeKind::NoQr);
            assert_eq!(a.notice.detail.contains("области"), area);
        }
        a.tick(10.2);
        assert_eq!(a.view(), crate::app::View::Idle);
    }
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
