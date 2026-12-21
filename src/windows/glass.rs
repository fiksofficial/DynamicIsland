//! Optional compositor backdrop. Keep the normal layered surface usable if blur is
//! unavailable on this version of Windows, in Remote Desktop or with effects disabled.
use super::window;
use crate::ui::Frame;
use std::{ffi::c_void, mem::size_of};
use windows::{
    Win32::{
        Foundation::*, Graphics::Gdi::*, System::LibraryLoader::*, UI::WindowsAndMessaging::*,
    },
    core::{BOOL, s, w},
};

#[repr(C)]
struct AccentPolicy {
    state: i32,
    flags: i32,
    color: u32,
    animation: i32,
}
#[repr(C)]
struct Attribute {
    id: i32,
    data: *mut c_void,
    bytes: usize,
}
type SetAttribute = unsafe extern "system" fn(HWND, *const Attribute) -> BOOL;

struct Backdrop(HWND);
impl Drop for Backdrop {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
impl Backdrop {
    fn create() -> Option<Self> {
        unsafe {
            let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
            let func = GetProcAddress(user32, s!("SetWindowCompositionAttribute"))?;
            // Resolve dynamically: this optional user32 export is not part of the import library.
            let set: SetAttribute = std::mem::transmute(func);
            let instance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
            let class = w!("DynamicIsland.Rust.Backdrop");
            let spec = WNDCLASSW {
                hInstance: instance,
                lpszClassName: class,
                lpfnWndProc: Some(window::passthrough),
                ..Default::default()
            };
            if RegisterClassW(&spec) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return None;
            }
            let backdrop = Self(
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                    class,
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    Some(instance),
                    None,
                )
                .ok()?,
            );
            let mut accent = AccentPolicy {
                state: 3,
                flags: 0,
                color: 0,
                animation: 0,
            }; // ACCENT_ENABLE_BLURBEHIND
            let data = Attribute {
                id: 19,
                data: (&mut accent as *mut AccentPolicy).cast(),
                bytes: size_of::<AccentPolicy>(),
            };
            set(backdrop.0, &data).as_bool().then_some(backdrop)
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
struct Shape {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    diameter: i32,
    bubble: i32,
    gap: i32,
    bubble_h: i32,
}

#[derive(Default)]
pub(super) struct Glass {
    window: Option<Backdrop>,
    last: Option<Shape>,
    unavailable: bool,
}
impl Glass {
    pub(super) fn order(&self, front: HWND) -> HWND {
        if let Some(Backdrop(hwnd)) = &self.window {
            unsafe {
                let _ = SetWindowPos(
                    *hwnd,
                    Some(front),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
            *hwnd
        } else {
            front
        }
    }
    pub fn hide(&mut self) {
        self.last = None;
        self.window = None;
    }
    pub fn sync(&mut self, owner: HWND, frame: &Frame, x: i32, y: i32, enabled: bool) {
        if !enabled {
            self.hide();
            self.unavailable = false;
            return;
        }
        if self.unavailable {
            return;
        }
        if self.window.is_none() {
            self.window = Backdrop::create();
        }
        let Some(Backdrop(hwnd)) = self.window.as_ref() else {
            self.unavailable = true;
            return;
        };
        let px = |value: f32| (value * frame.scale).round() as i32;
        let shape = Shape {
            x: x + frame.center + px(frame.left),
            y: y + frame.top,
            w: px(frame.width),
            h: px(frame.height),
            diameter: px(frame.radius * 2.),
            bubble: frame.bubble.map_or(0, |b| px(b.w)),
            gap: frame.bubble.map_or(0, |b| px(b.x) - px(frame.width)),
            bubble_h: frame.bubble.map_or(0, |b| px(b.h)),
        };
        if self.last == Some(shape) {
            return;
        }
        let Shape {
            x,
            y,
            w,
            h,
            diameter,
            bubble,
            gap,
            bubble_h,
        } = shape;
        unsafe {
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, diameter, diameter);
            if region.0.is_null() {
                self.hide();
                return;
            }
            let mut width = w;
            if bubble > 2 {
                let right = w + gap + bubble;
                width = w.max(right);
                let side =
                    CreateRoundRectRgn(w + gap, 0, right + 1, bubble_h + 1, bubble_h, bubble_h);
                if !side.0.is_null() {
                    let _ = CombineRgn(Some(region), Some(region), Some(side), RGN_OR);
                    let _ = DeleteObject(side.into());
                }
            }
            // SetWindowRgn transfers ownership only on success.
            if SetWindowRgn(*hwnd, Some(region), false) == 0 {
                let _ = DeleteObject(region.into());
                self.hide();
                return;
            }
            if SetWindowPos(
                *hwnd,
                Some(owner),
                x,
                y,
                width,
                h.max(bubble_h),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .is_err()
            {
                self.hide();
                return;
            }
        }
        self.last = Some(shape);
    }
}
