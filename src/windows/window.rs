use super::graphics::Surface;
use crate::ui::Frame;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::ScreenToClient,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Result, w},
};

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Down(POINT),
    Up(POINT),
    Move(POINT),
    Right,
    Middle,
    Wheel(i32, bool, POINT),
    Cancel,
    Key(u16),
    Char(u16),
    Display,
    Quit,
}
struct HitMap {
    width: usize,
    alpha: Vec<u8>,
}
thread_local! {
    static QUEUE: RefCell<VecDeque<Event>>=const { RefCell::new(VecDeque::new()) };
    static MASK: RefCell<HitMap>=const { RefCell::new(HitMap{width:0,alpha:Vec::new()}) };
    static TYPING: Cell<bool>=const {Cell::new(false)};
}
pub fn events() -> VecDeque<Event> {
    QUEUE.with(|q| q.take())
}
fn queue(event: Event) {
    QUEUE.with_borrow_mut(|q| {
        if matches!(event, Event::Move(_)) && matches!(q.back(), Some(Event::Move(_))) {
            q.pop_back();
        }
        q.push_back(event);
    });
}
pub fn mouse() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}
fn point(l: LPARAM) -> POINT {
    POINT {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    }
}
pub fn local(hwnd: HWND, frame: &Frame, mut p: POINT) -> (f32, f32) {
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    frame.local(p.x, p.y)
}
fn screen(hwnd: HWND, l: LPARAM) -> POINT {
    let mut p = point(l);
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
    }
    p
}
pub fn capture(hwnd: HWND) {
    unsafe {
        SetCapture(hwnd);
    }
}
pub fn release() {
    unsafe {
        let _ = ReleaseCapture();
    }
}
pub fn ctrl() -> bool {
    unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 }
}

pub(super) unsafe extern "system" fn passthrough(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}
unsafe extern "system" fn callback(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => {
            let mut p = point(l);
            unsafe {
                let _ = ScreenToClient(hwnd, &mut p);
            }
            let hit = MASK.with_borrow(|m| {
                p.x >= 0
                    && p.y >= 0
                    && (p.x as usize) < m.width
                    && m.alpha
                        .get(p.y as usize * m.width + p.x as usize)
                        .is_some_and(|a| *a > 120)
            });
            return LRESULT(if hit {
                HTCLIENT as isize
            } else {
                HTTRANSPARENT as isize
            });
        }
        WM_MOUSEACTIVATE if !TYPING.get() => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => queue(Event::Down(screen(hwnd, l))),
        WM_LBUTTONUP => queue(Event::Up(screen(hwnd, l))),
        WM_MOUSEMOVE => queue(Event::Move(screen(hwnd, l))),
        WM_RBUTTONUP => queue(Event::Right),
        WM_MBUTTONUP => queue(Event::Middle),
        WM_MOUSEWHEEL => queue(Event::Wheel(
            (w.0 >> 16) as i16 as i32,
            w.0 & 8 != 0 || ctrl(),
            point(l),
        )),
        WM_CAPTURECHANGED | WM_CANCELMODE => queue(Event::Cancel),
        WM_CHAR => queue(Event::Char(w.0 as u16)),
        WM_KEYDOWN => queue(Event::Key(w.0 as u16)),
        WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => queue(Event::Display),
        WM_CLOSE | WM_DESTROY => queue(Event::Quit),
        WM_ERASEBKGND => return LRESULT(1),
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
    LRESULT(0)
}
pub fn pump(timeout: u32) {
    unsafe {
        if timeout > 0 {
            let _ = MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                queue(Event::Quit);
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub struct Window {
    pub hwnd: HWND,
    surface: Surface,
    shown: bool,
    secondary: bool,
}
impl Window {
    pub fn new(secondary: bool) -> Result<Self> {
        unsafe {
            let module: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = if secondary {
                w!("DynamicIsland.Rust.Lyric")
            } else {
                w!("DynamicIsland.Rust.Overlay")
            };
            let proc: WNDPROC = if secondary {
                Some(passthrough)
            } else {
                Some(callback)
            };
            let spec = WNDCLASSW {
                hInstance: module,
                lpszClassName: class,
                lpfnWndProc: proc,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            if RegisterClassW(&spec) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(windows::core::Error::from_thread());
            }
            let mut ex = WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            if secondary {
                ex |= WS_EX_TRANSPARENT;
            }
            let title = if secondary {
                w!("Dynamic Island · Текст")
            } else {
                w!("Dynamic Island")
            };
            let hwnd = CreateWindowExW(
                ex,
                class,
                title,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(module),
                None,
            )?;
            Ok(Self {
                hwnd,
                surface: Surface::default(),
                shown: false,
                secondary,
            })
        }
    }
    pub fn show(&mut self, x: i32, y: i32, img: &tiny_skia::Pixmap) -> Result<()> {
        if !self.secondary {
            MASK.with_borrow_mut(|mask| {
                mask.width = img.width() as usize;
                mask.alpha.clear();
                mask.alpha
                    .extend(img.data().as_chunks::<4>().0.iter().map(|p| p[3]));
            });
        }
        self.surface.draw(self.hwnd, x, y, img)?;
        if !self.shown {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                )?;
            }
            self.shown = true;
        }
        Ok(())
    }
    pub fn is_shown(&self) -> bool {
        self.shown
    }
    pub fn hide(&mut self) {
        if self.shown {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.shown = false;
            self.surface.clear();
        }
    }
    pub fn typing(&self, on: bool) {
        if TYPING.replace(on) == on {
            return;
        }
        unsafe {
            let style = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
            let next = if on {
                style & !WS_EX_NOACTIVATE.0
            } else {
                style | WS_EX_NOACTIVATE.0
            };
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, next as i32);
            if on {
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(Some(self.hwnd));
            } else {
                let _ = SetFocus(None);
            }
        }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub fn alert() {
    use windows::Win32::Media::Audio::*;
    unsafe {
        let _ = PlaySoundW(
            w!("SystemExclamation"),
            None,
            SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
        );
    }
}
