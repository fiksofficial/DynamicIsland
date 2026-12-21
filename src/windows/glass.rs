//! Host backdrop clipped to the inside of the pill and its companion, behind the layered UI.
use super::window;
use crate::ui::{Frame, Rect};
use std::{ffi::c_void, mem::size_of};
use windows::{
    System::{DispatcherQueue, DispatcherQueueController},
    UI::Composition::{
        CompositionBackdropBrush, CompositionRoundedRectangleGeometry, Compositor,
        Desktop::DesktopWindowTarget, SpriteVisual,
    },
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{
            LibraryLoader::*,
            WinRT::{
                Composition::ICompositorDesktopInterop, CreateDispatcherQueueController,
                DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
            },
        },
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, Interface, Result, s, w},
};
use windows_numerics::Vector2;

struct Pane {
    visual: SpriteVisual,
    outline: CompositionRoundedRectangleGeometry,
}
impl Pane {
    fn new(compositor: &Compositor, brush: &CompositionBackdropBrush) -> Result<Self> {
        let outline = compositor.CreateRoundedRectangleGeometry()?;
        let visual = compositor.CreateSpriteVisual()?;
        visual.SetRelativeSizeAdjustment(Vector2::one())?;
        visual.SetBrush(brush)?;
        visual.SetClip(&compositor.CreateGeometricClipWithGeometry(&outline)?)?;
        visual.SetIsVisible(false)?;
        Ok(Self { visual, outline })
    }
    fn fit(&self, area: Option<Rect>, radius: f32, scale: f32) -> Result<()> {
        let Some(b) = area.filter(|b| b.w > 2. && b.h > 2.) else {
            return self.visual.SetIsVisible(false);
        };
        self.outline
            .SetOffset(Vector2::new((b.x + 1.) * scale, (b.y + 1.) * scale))?;
        self.outline
            .SetSize(Vector2::new((b.w - 2.) * scale, (b.h - 2.) * scale))?;
        let r = (radius.min(b.w.min(b.h) * 0.5) - 1.).max(0.) * scale;
        self.outline.SetCornerRadius(Vector2::new(r, r))?;
        self.visual.SetIsVisible(true)
    }
}

struct Host {
    target: DesktopWindowTarget,
    compositor: Compositor,
    pill: Pane,
    bubble: Pane,
}
impl Host {
    fn new(hwnd: HWND, queue: &mut Option<DispatcherQueueController>) -> Result<Self> {
        if queue.is_none() && DispatcherQueue::GetForCurrentThread().is_err() {
            *queue = Some(unsafe {
                CreateDispatcherQueueController(DispatcherQueueOptions {
                    dwSize: size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_STA,
                })?
            });
        }
        unsafe {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            let on = BOOL(1);
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&raw const on).cast(),
                size_of::<BOOL>() as u32,
            )?;
        }
        let compositor = Compositor::new()?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2::one())?;
        let brush = compositor.CreateHostBackdropBrush()?;
        let pill = Pane::new(&compositor, &brush)?;
        let bubble = Pane::new(&compositor, &brush)?;
        let children = root.Children()?;
        children.InsertAtTop(&pill.visual)?;
        children.InsertAtTop(&bubble.visual)?;
        target.SetRoot(&root)?;
        Ok(Self {
            target,
            compositor,
            pill,
            bubble,
        })
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.target.Close();
        let _ = self.compositor.Close();
    }
}

struct Backdrop(HWND);
impl Drop for Backdrop {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
impl Backdrop {
    fn new(style: WINDOW_EX_STYLE) -> Result<Self> {
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = w!("DynamicIsland.Rust.Backdrop");
            let spec = WNDCLASSW {
                hInstance: instance,
                lpszClassName: class,
                lpfnWndProc: Some(window::passthrough),
                ..Default::default()
            };
            if RegisterClassW(&spec) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(windows::core::Error::from_thread());
            }
            CreateWindowExW(
                style | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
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
            .map(Self)
        }
    }
    // Windows 10 lacks DWMWA_USE_HOSTBACKDROPBRUSH. Retain its blur-behind path.
    fn legacy() -> Option<Self> {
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
        unsafe {
            let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
            let func = GetProcAddress(user32, s!("SetWindowCompositionAttribute"))?;
            let set: SetAttribute = std::mem::transmute(func);
            let backdrop = Self::new(WINDOW_EX_STYLE::default()).ok()?;
            let mut accent = AccentPolicy {
                state: 3,
                flags: 0,
                color: 0,
                animation: 0,
            };
            let data = Attribute {
                id: 19,
                data: (&raw mut accent).cast(),
                bytes: size_of::<AccentPolicy>(),
            };
            set(backdrop.0, &data).as_bool().then_some(backdrop)
        }
    }
    fn clip(&self, shape: Shape) -> bool {
        let px = |v: f32| (v * shape.scale).round() as i32;
        let pane = |b: Rect, radius: f32| unsafe {
            let d = px((radius - 1.).max(0.) * 2.);
            CreateRoundRectRgn(
                px(b.x + 1.),
                px(b.y + 1.),
                px(b.x + b.w - 1.) + 1,
                px(b.y + b.h - 1.) + 1,
                d,
                d,
            )
        };
        let region = pane(shape.pill, shape.radius);
        if region.0.is_null() {
            return false;
        }
        unsafe {
            if let Some(b) = shape.side.filter(|b| b.w > 2. && b.h > 2.) {
                let side = pane(b, b.h * 0.5);
                if !side.0.is_null() {
                    let _ = CombineRgn(Some(region), Some(region), Some(side), RGN_OR);
                    let _ = DeleteObject(side.into());
                }
            }
            // SetWindowRgn takes ownership only on success.
            if SetWindowRgn(self.0, Some(region), false) == 0 {
                let _ = DeleteObject(region.into());
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Shape {
    x: i32,
    y: i32,
    scale: f32,
    pill: Rect,
    radius: f32,
    side: Option<Rect>,
}

#[derive(Default)]
pub(super) struct Glass {
    // Drop the target before its HWND, and keep the thread's dispatcher across toggles.
    host: Option<Host>,
    window: Option<Backdrop>,
    queue: Option<DispatcherQueueController>,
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
        self.host = None;
        self.window = None;
    }
    fn create(&mut self) -> Option<Backdrop> {
        if let Ok(window) = Backdrop::new(WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED)
            && let Ok(host) = Host::new(window.0, &mut self.queue)
        {
            self.host = Some(host);
            return Some(window);
        }
        Backdrop::legacy()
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
        let s = frame.scale;
        let shape = Shape {
            x: x + frame.center + (frame.left * s).round() as i32,
            y: y + frame.top,
            scale: s,
            pill: Rect {
                x: 0.,
                y: 0.,
                w: frame.width,
                h: frame.height,
            },
            radius: frame.radius,
            side: frame.bubble,
        };
        if self.last == Some(shape) {
            return;
        }
        if self.window.is_none() {
            self.window = self.create();
        }
        let Some(window) = &self.window else {
            self.unavailable = true;
            return;
        };
        let clipped = if let Some(host) = &self.host {
            host.pill.fit(Some(shape.pill), shape.radius, s).is_ok()
                && host
                    .bubble
                    .fit(shape.side, shape.side.map_or(0., |b| b.h * 0.5), s)
                    .is_ok()
        } else {
            window.clip(shape)
        };
        let w = shape
            .side
            .map_or(frame.width, |b| frame.width.max(b.x + b.w));
        let h = shape
            .side
            .map_or(frame.height, |b| frame.height.max(b.y + b.h));
        if !clipped
            || unsafe {
                SetWindowPos(
                    window.0,
                    Some(owner),
                    shape.x,
                    shape.y,
                    (w * s).ceil() as i32,
                    (h * s).ceil() as i32,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            }
            .is_err()
        {
            self.hide();
            self.unavailable = true;
            return;
        }
        self.last = Some(shape);
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a local Windows 11 desktop with transparency effects enabled"]
fn native_glass_blurs_stripes_inside_but_not_outside_the_pill() {
    use super::graphics;
    use crate::{
        app::View,
        config::Flag,
        ui::{Input, Renderer, preview},
    };
    use tiny_skia::Pixmap;
    use windows::Win32::{System::Ole::OleInitialize, UI::HiDpi::*};
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None).unwrap();
    }
    let _ole = super::Ole;
    let mut a = preview::sample(View::Idle);
    a.cfg.set(Flag::Glass, true);
    let mut renderer = Renderer::new().unwrap();
    let mut pattern = Pixmap::new(360, 152).unwrap();
    for (index, pixel) in pattern
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let v = if index % 8 < 4 { 255 } else { 0 };
        *pixel = [v, v, v, 255];
    }
    let mut stripes = window::Window::new(true).unwrap();
    let mut ui = window::Window::new(false).unwrap();
    let mut glass = Glass::default();
    let (x, y) = (100, 220);
    stripes.show(x, y, &pattern, false, 255).unwrap();
    let frame = renderer.render(&a, 2., Input::default());
    let (left, top) = (x + 180 - frame.center, y + 42 - frame.top);
    ui.show(left, top, &frame.pix, false, 255).unwrap();
    let sample = || {
        for _ in 0..8 {
            window::pump(10);
            unsafe { DwmFlush().unwrap() };
        }
        let image = graphics::screenshot(RECT {
            left: x,
            top: y,
            right: x + 360,
            bottom: y + 152,
        })
        .unwrap();
        let band = |start: u32| {
            let values: Vec<_> = (start..start + 24)
                .map(|i| image.get_pixel(i, 76).0[0])
                .collect();
            let contrast = values.iter().max().unwrap() - values.iter().min().unwrap();
            let mean = values.iter().map(|&v| u32::from(v)).sum::<u32>() / 24;
            (contrast, mean)
        };
        (band(92), band(20))
    };
    let original = sample();
    assert!(
        original.0.0 > 90 && original.1.0 > 240,
        "fixture: {original:?}"
    );
    for _ in 0..2 {
        glass.sync(ui.hwnd, &frame, left, top, true);
        let (inside, outside) = sample();
        eprintln!("glass: inside {inside:?}, outside {outside:?}");
        assert!(inside.0 < 30 && inside.1 > 15 && outside.0 > 240);
        glass.sync(ui.hwnd, &frame, left, top, false);
        assert_eq!(sample(), original);
    }
}
