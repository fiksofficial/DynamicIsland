use super::graphics::Surface;
use crate::{app::Action, ui::Frame};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::ScreenToClient,
        System::{
            LibraryLoader::GetModuleHandleW,
            SystemServices::{
                APPCOMMAND_ID, APPCOMMAND_MEDIA_NEXTTRACK, APPCOMMAND_MEDIA_PREVIOUSTRACK,
                APPCOMMAND_VOLUME_DOWN, APPCOMMAND_VOLUME_UP,
            },
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, Result, w},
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
    Key(VIRTUAL_KEY, bool, bool),
    Blur,
    Char(u16),
    Display,
    TrackKey(i32),
    Pick(Option<RECT>),
    VolumeKey(bool),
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
    static CURSOR: Cell<PCWSTR> = const { Cell::new(IDC_ARROW) };
    static SHELL_MESSAGE: Cell<u32> = const {Cell::new(0)};
}
pub fn events() -> VecDeque<Event> {
    QUEUE.with(|q| q.take())
}
pub(super) fn queue(event: Event) {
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
pub(super) fn point(l: LPARAM) -> POINT {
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
fn apply_cursor() {
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, CURSOR.get()) {
            SetCursor(Some(cursor));
        }
    }
}
pub(super) fn cursor(hwnd: HWND, p: POINT, action: Option<Action>, edge: bool) {
    let style = match action {
        Some(Action::Search) => IDC_IBEAM,
        Some(_) => IDC_HAND,
        None if edge => IDC_HAND,
        None => IDC_ARROW,
    };
    // A stationary mouse can acquire a button while its row slides under it.
    if CURSOR.replace(style) != style && unsafe { WindowFromPoint(p) == hwnd } {
        apply_cursor();
    }
}

pub(super) unsafe extern "system" fn passthrough(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}
// Shell notifications describe commands already handled by Windows. Never send them again.
fn media_key(data: isize) -> Option<Event> {
    match APPCOMMAND_ID(((data >> 16) & 0xfff) as u32) {
        APPCOMMAND_MEDIA_NEXTTRACK => Some(Event::TrackKey(1)),
        APPCOMMAND_MEDIA_PREVIOUSTRACK => Some(Event::TrackKey(-1)),
        APPCOMMAND_VOLUME_UP => Some(Event::VolumeKey(true)),
        APPCOMMAND_VOLUME_DOWN => Some(Event::VolumeKey(false)),
        _ => None,
    }
}
unsafe extern "system" fn callback(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST if super::qr::picking() => return LRESULT(HTTRANSPARENT as isize),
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
        WM_SETCURSOR if (l.0 & 0xffff) == HTCLIENT as isize => {
            apply_cursor();
            return LRESULT(1);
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
        WM_KEYDOWN => queue(Event::Key(VIRTUAL_KEY(w.0 as u16), ctrl(), unsafe {
            GetKeyState(VK_SHIFT.0 as i32) < 0
        })),
        WM_KILLFOCUS if TYPING.get() => queue(Event::Blur),
        WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => queue(Event::Display),
        WM_CLOSE | WM_DESTROY => queue(Event::Quit),
        WM_ERASEBKGND => return LRESULT(1),
        _ if w.0 == HSHELL_APPCOMMAND as usize && msg >= 0xc000 && msg == SHELL_MESSAGE.get() => {
            if let Some(event) = media_key(l.0) {
                queue(event);
            }
        }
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
    prior_focus: Option<HWND>,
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
                prior_focus: None,
            })
        }
    }
    pub fn show(
        &mut self,
        x: i32,
        y: i32,
        img: &tiny_skia::Pixmap,
        edge: bool,
        opacity: u8,
    ) -> Result<()> {
        if !self.secondary {
            MASK.with_borrow_mut(|mask| {
                mask.width = img.width() as usize;
                mask.alpha.clear();
                if edge {
                    mask.alpha
                        .resize(img.width() as usize * img.height() as usize, 255);
                } else {
                    mask.alpha
                        .extend(img.data().as_chunks::<4>().0.iter().map(|p| p[3]));
                }
            });
        }
        self.surface.draw(self.hwnd, x, y, img, opacity)?;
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
    pub(super) fn order(&self, after: HWND) {
        if self.shown {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(after),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
        }
    }
    pub(super) fn watch_media_keys(&self) {
        unsafe {
            let message = RegisterWindowMessageW(w!("SHELLHOOK"));
            if message != 0 && RegisterShellHookWindow(self.hwnd).as_bool() {
                SHELL_MESSAGE.set(message);
            }
        }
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
    pub fn focused(&self) -> bool {
        unsafe { GetForegroundWindow() == self.hwnd }
    }
    pub fn typing(&mut self, on: bool) {
        unsafe {
            if TYPING.replace(on) != on {
                let style = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
                let next = if on {
                    style & !WS_EX_NOACTIVATE.0
                } else {
                    style | WS_EX_NOACTIVATE.0
                };
                SetWindowLongW(self.hwnd, GWL_EXSTYLE, next as i32);
            }
            if on {
                let active = GetForegroundWindow();
                if active != self.hwnd {
                    self.prior_focus = Some(active);
                    let _ = SetForegroundWindow(self.hwnd);
                }
                let _ = SetFocus(Some(self.hwnd));
            } else if let Some(previous) = self.prior_focus.take()
                && self.focused()
                && IsWindow(Some(previous)).as_bool()
            {
                let _ = SetForegroundWindow(previous);
            }
        }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if !self.secondary && SHELL_MESSAGE.replace(0) != 0 {
                let _ = DeregisterShellHookWindow(self.hwnd);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[derive(Default)]
pub(super) struct Alarm(bool);
impl Alarm {
    pub fn set(&mut self, ringing: bool) {
        use windows::Win32::Media::Audio::*;
        if self.0 == ringing {
            return;
        }
        self.0 = ringing;
        unsafe {
            if !ringing {
                let _ = PlaySoundW(PCWSTR::null(), None, SND_SYNC);
                return;
            }
            let mut dir = [0; 260];
            let n = windows::Win32::System::SystemInformation::GetWindowsDirectoryW(Some(&mut dir))
                as usize;
            if n > 0 && n < dir.len() {
                let file = HSTRING::from(format!(
                    r"{}\Media\Alarm01.wav",
                    String::from_utf16_lossy(&dir[..n])
                ));
                if PlaySoundW(
                    &file,
                    None,
                    SND_FILENAME | SND_LOOP | SND_ASYNC | SND_NODEFAULT,
                )
                .as_bool()
                {
                    return;
                }
            }
            let _ = PlaySoundW(
                w!("SystemExclamation"),
                None,
                SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }
}
impl Drop for Alarm {
    fn drop(&mut self) {
        self.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_keys_ignore_origin_and_modifier_bits_but_not_direction() {
        assert!(matches!(media_key(0x800b_0008), Some(Event::TrackKey(1))));
        assert!(matches!(media_key(0x000c_0000), Some(Event::TrackKey(-1))));
        assert!(matches!(
            media_key(0x1009_0004),
            Some(Event::VolumeKey(false))
        ));
        assert!(matches!(
            media_key(0x000a_0000),
            Some(Event::VolumeKey(true))
        ));
        assert!(media_key(0x000e_0000).is_none());
    }
}
