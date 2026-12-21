//! Shared immediate-mode UI. Hit testing and rendering use the same logical coordinates.
#![allow(clippy::too_many_arguments)]
mod backdrop;
mod bass;
mod bubble;
mod compact;
mod digits;
pub(crate) mod edge;
mod icons;
mod line_bar;
mod media_spot;
mod menu_art;
mod notice;
mod paint;
mod panels;
mod player;
mod pointer;
pub mod preview;
mod release;
mod shape;
mod shelf;
mod transition;
use crate::{
    app::{Action, App, Gadget, View},
    config::{Flag, Mode},
    motion::{Rhythm, Spring},
};
pub use paint::Rect;
use paint::*;
pub use shelf::ShelfPicture;
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use tiny_skia::Pixmap;

#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub bounds: Rect,
    pub action: Action,
}
pub struct Frame {
    pub pix: Pixmap,
    pub center: i32,
    pub top: i32,
    pub(crate) edge_y: Option<i32>,
    pub scale: f32,
    pub left: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub bubble: Option<Rect>,
    pub scroll_range: (f32, f32),
    pub hits: Vec<Hit>,
    pub moving: bool,
}
impl Frame {
    /// Convert from client pixels to logical coordinates local to the island.
    pub fn local(&self, x: i32, y: i32) -> (f32, f32) {
        (
            (x - self.center) as f32 / self.scale - self.left,
            (y - self.top) as f32 / self.scale,
        )
    }
    pub fn hit(&self, p: (f32, f32)) -> Option<Hit> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.bounds.contains(p.0, p.1))
            .copied()
    }
    pub fn contains(&self, p: (f32, f32)) -> bool {
        if self.edge_y.is_some() {
            return rect(0., 0., self.width, self.height).contains(p.0, p.1);
        }
        let x = (self.center as f32 + (p.0 + self.left) * self.scale).round() as i32;
        let y = (self.top as f32 + p.1 * self.scale).round() as i32;
        (x as u32) < self.pix.width()
            && self
                .pix
                .pixel(x as u32, y as u32)
                .is_some_and(|pixel| pixel.alpha() > 120)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Input {
    pub dt: Option<f32>,
    pub pointer: Option<(f32, f32)>,
    pub pressed: bool,
    pub lean: f32,
    pub pull: f32,
    pub edge: bool,
    pub drag_seek: Option<f32>,
    pub slider: Option<crate::app::Slider>,
    pub carried: Option<usize>,
}

#[derive(Default)]
struct Motion {
    last: Option<View>,
    width: Spring,
    height: Spring,
    radius: Spring,
    display: panels::DisplayName,
    city_scroll: f32,
    bubble: bubble::Bubble,
    digits: digits::Counters,
    presets: [Spring; 5],
    timer_buttons: [Spring; 7],
    download: release::Progress,
    hover: Spring,
    hover_y: Spring,
    hover_bottom: Spring,
    squish: Spring,
    sliders: HashMap<crate::app::Slider, panels::Scrubber>,
    switches: HashMap<&'static str, Spring>,
    bass: bass::Bass,
    media: media_spot::MediaSpot,
    compact: compact::Compact,
    backdrop: backdrop::Backdrop,
    seek: player::Seek,
    look: panels::Look,
    shelf: shelf::Shelf,
    icon: Option<(char, f64)>,
    icon_hot: bool,
    zoom: Spring,
    lean: Spring,
    volume: Spring,
    volume_glyph: notice::VolumeGlyph,
    notice_key: Option<(crate::app::NoticeKind, Option<f64>)>,
    notice_since: f64,
    push: Spring,
    growing: bool,
    accent: transition::Fade<u32>,
    rim: transition::Fade<(u32, f32)>,
    glass: transition::Fade<f32>,
    play_swap: Option<(bool, f64)>,
    lyric_room: bool,
    scroll: Spring,
    wave: player::Wave,
    slide: f32,
    active: bool,
    age: f32,
}
impl Motion {
    fn step(
        &mut self,
        view: View,
        size: (f32, f32, f32),
        input: &Input,
        app: &App,
        lean: f32,
        pull: f32,
    ) {
        let (w, h, r) = size;
        let snap = input.dt.is_none() || self.last.is_none();
        let changed = self.last != Some(view);
        if changed || snap {
            self.digits = digits::Counters::default();
            if view == View::TimerSet {
                self.presets = panels::PRESETS.map(|n| Spring::at((n == app.minutes) as u8 as f32));
                self.timer_buttons.fill(Spring::at(1.));
            }
        }
        if changed {
            self.growing = w * h >= self.width.value * self.height.value;
            self.icon = None;
            self.notice_key = None;
            self.play_swap = None;
            if view == View::Volume {
                let ch = &app.audio.master;
                self.volume = Spring::at(if ch.muted { 0. } else { ch.level * 162. });
                self.push = Spring::default();
            }
            if view != View::MediaBig {
                self.seek = player::Seek::default();
                self.backdrop = backdrop::Backdrop::default();
            }
            if view != View::Look {
                self.look = panels::Look::default();
            }
            if view != View::Shelf {
                self.shelf = shelf::Shelf::default();
            }
            self.slide = transition::direction(self.last, view);
            self.last = Some(view);
            self.display = panels::DisplayName::default();
            self.city_scroll = 0.;
            self.hover = Spring::default();
            self.sliders.clear();
            self.squish = Spring::default();
            self.age = 0.;
            self.scroll = Spring::default();
            self.wave = player::Wave::default();
        }
        let dt = input.dt.unwrap_or_default();
        self.age += dt;
        self.icon_hot = false;
        let dragging = input.pull != 0. || input.lean != 0.;
        let hovered = input
            .pointer
            .is_some_and(|(x, y)| rect(0., 0., w, h).contains(x, y));
        let zoom = if dragging || self.bubble.hovered(input) {
            1.
        } else if input.pressed {
            if view.compact() { 0.93 } else { 0.975 }
        } else if hovered && view.compact() {
            1.07
        } else {
            1.
        };
        let dimensions = if dragging {
            ((900., 60.), (900., 60.))
        } else if self.growing {
            ((330., 22.), (220., 22.))
        } else {
            ((260., 27.), (400., 33.))
        };
        let ((wk, wd), (hk, hd)) = dimensions;
        if snap {
            self.width = Spring::at(w);
            self.height = Spring::at(h);
            self.radius = Spring::at(r);
            self.zoom = Spring::at(zoom);
            self.lean = Spring::at(lean);
            self.age = 2.;
            self.active = false;
        } else {
            self.active = self.width.step(w, dt, wk, wd)
                | self.height.step(h, dt, hk, hd)
                | self.radius.step(
                    r,
                    dt,
                    if dragging { 900. } else { 300. },
                    if dragging { 60. } else { 30. },
                )
                | self
                    .zoom
                    .step(zoom, dt, 320., if input.pressed { 20. } else { 36. })
                | self.lean.step(
                    lean,
                    dt,
                    if dragging { 900. } else { 230. },
                    if dragging { 60. } else { 15. },
                )
                | (self.age < 0.45);
        }
        self.active |= self.download.advance(app, snap);
        self.active |= self.bubble.step(
            app,
            view,
            input,
            snap,
            self.width.value.max(24.),
            self.radius.value.min(self.height.value / 2.),
            self.zoom.value,
        );
        self.active |= self.media.step(app, view, input, pull, snap, (hk, hd));
        self.active |= self.bass.step(
            app,
            input,
            view,
            self.width.value,
            self.height.value,
            self.media.eq.levels[0],
            snap,
        );
    }
}

#[derive(Default)]
struct Assets {
    gadget: Option<(Gadget, Pixmap)>,
    thumbs: HashMap<PathBuf, Option<Arc<ShelfPicture>>>,
    icons: HashMap<u32, (String, Arc<Pixmap>)>,
    karaoke: Option<Arc<player::Layout>>,
    notes: Option<release::Notes>,
    scroll_range: (f32, f32),
}
impl Assets {
    fn sheet(&mut self, model: Gadget) -> Option<&Pixmap> {
        if !matches!(&self.gadget,Some((kind,_)) if *kind==model) {
            let bytes: &[u8] = match model {
                Gadget::Earbuds => include_bytes!("../../Gadgets/Earbuds.png"),
                Gadget::Headphones => include_bytes!("../../Gadgets/Headphones.png"),
                Gadget::Speaker => include_bytes!("../../Gadgets/Speaker.png"),
            };
            self.gadget = Pixmap::decode_png(bytes).ok().map(|p| (model, p));
        }
        self.gadget.as_ref().map(|(_, im)| im)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct BaseKey {
    width: f32,
    height: f32,
    radius: f32,
    scale: f32,
    pad: f32,
    up: f32,
    bubble: Option<Rect>,
    glass: f32,
    rim: u32,
    rim_alpha: f32,
    ringing: bool,
}

pub struct Renderer {
    fonts: Fonts,
    motion: Motion,
    assets: Assets,
    base: Option<(BaseKey, Pixmap)>,
    compact_layer: Option<Pixmap>,
    departing: Option<Frame>,
    edge: edge::Edge,
    pointer: pointer::Pointer,
}
impl Renderer {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            fonts: Fonts::system()?,
            motion: Motion::default(),
            assets: Assets::default(),
            base: None,
            compact_layer: None,
            departing: None,
            edge: edge::Edge::default(),
            pointer: pointer::Pointer::default(),
        })
    }
    pub fn pointer_lyric(
        &mut self,
        a: &App,
        scale: f32,
        mouse: (i32, i32),
        screen: (i32, i32, i32, i32),
        hovered: bool,
    ) -> Option<(i32, i32, &Pixmap)> {
        self.pointer.set_hovered(hovered);
        self.pointer.draw(&mut self.fonts, a, scale, mouse, screen)
    }
    pub fn hide_pointer(&mut self) {
        self.pointer.hide();
    }
    pub fn hold_seek(&mut self, fraction: f32, now: f64) {
        self.motion.seek.hold(fraction, now);
    }
    pub fn throw_open(&mut self, speed: f32) {
        let speed = speed.clamp(0., 1000.);
        self.motion.height.speed = self.motion.height.speed.max(speed);
        self.motion.width.speed = self.motion.width.speed.max(speed * 0.5);
    }
    pub fn throw_lean(&mut self, speed: f32) {
        self.motion.lean.speed = speed.clamp(-1000., 1000.);
    }
    pub fn breathing(&self) -> bool {
        self.motion.bass.breathing()
    }
    #[cfg(windows)]
    pub(crate) fn glass_visible(&self) -> bool {
        self.motion.glass.visible()
    }
    #[cfg(windows)]
    pub(crate) fn retain_channels(&mut self, audio: &crate::app::Audio) {
        self.assets
            .icons
            .retain(|id, (name, _)| audio.channel(*id).is_some_and(|ch| ch.label == *name));
    }
    #[cfg(windows)]
    pub(crate) fn mixer_icon(&mut self, id: u32, name: String, picture: Arc<Pixmap>) {
        self.assets.icons.insert(id, (name, picture));
    }
    fn dimensions(&mut self, a: &App, view: View, snap: bool, scale: f32) -> (f32, f32, f32) {
        use View::*;
        match view {
            Idle | Loading => (118., 34., 17.),
            Timer | Record => (132., 34., 17.),
            Activity => (242., 34., 17.),
            Volume => (250., 34., 17.),
            Charge => (230., 34., 17.),
            Focus => (236., 34., 17.),
            Headset | Notice => (320., 64., 29.),
            Toast => (340., 68., 30.),
            Media => {
                let width = self.motion.compact.prepare(
                    a,
                    &mut self.fonts,
                    snap || self.motion.last != Some(Media),
                );
                (width, 34., 17.)
            }
            MediaBig => {
                self.motion.lyric_room = !a.lines.is_empty()
                    || (a.lyrics_pending
                        && self.motion.lyric_room
                        && self.motion.last == Some(MediaBig));
                (380., if self.motion.lyric_room { 250. } else { 176. }, 40.)
            }
            IdleBig => (320., 124., 38.),
            TimerBig => (330., 92., 40.),
            TimerSet => (350., 190., 38.),
            RecordBig => (340., 92., 40.),
            RecordSet => (
                player::record_width(a.obs.link, &mut self.fonts, scale),
                92.,
                40.,
            ),
            Menu => (300., 408., 34.),
            Settings => (320., 454., 34.),
            Look => (352., 482., 34.),
            Mixer => (
                380.,
                98. + a.audio.apps.len().clamp(1, crate::app::MIXER_ROWS) as f32 * 42.,
                34.,
            ),
            Modes => (368., 330., 34.),
            Lyrics => (352., 312., 34.),
            Karaoke => (380., 400., 36.),
            Activities => (
                360.,
                (96. + a.activities.len().min(crate::app::ACTIVITY_ROWS) as f32 * 54.).max(164.),
                34.,
            ),
            Shelf => (380., 136., 34.),
            Weather => {
                let height = if !a.cfg.on(Flag::Weather) {
                    222.
                } else if a.forecast.is_some() {
                    234.
                } else {
                    match a.weather_issue {
                        Some(crate::weather::Issue::NoLocation) => 222.,
                        Some(crate::weather::Issue::Unavailable) => 204.,
                        None => 141.,
                    }
                };
                (340., height, 34.)
            }
            Place => (
                320.,
                137. + a.cities().len().min(5) as f32 * 40.
                    + if a.search_info.is_empty() || !a.cities().is_empty() {
                        0.
                    } else {
                        23.
                    },
                34.,
            ),
            Qr => (320., 104., 34.),
            Update => {
                let extra = release::Notes::prepare(
                    &mut self.assets.notes,
                    &a.update,
                    &mut self.fonts,
                    scale,
                );
                (release::WIDTH, 150. + extra, 34.)
            }
        }
    }
    // Transfer the already painted surface only across a view change; shared media
    // elements move independently and must never be drawn twice.
    #[cfg(windows)]
    pub(crate) fn leave(&mut self, old: Frame, view: View) {
        if let Some(last) = self.motion.last
            && last != view
        {
            let media = |v| matches!(v, View::Media | View::Toast | View::MediaBig);
            self.departing = (!(media(last) && media(view))).then_some(old);
        }
    }
    pub fn render(&mut self, a: &App, scale: f32, mut input: Input) -> Frame {
        let view = a.view();
        if view != View::Headset {
            self.assets.gadget = None;
        }
        if !matches!(view, View::Karaoke | View::MediaBig) || a.lines.is_empty() {
            self.assets.karaoke = None;
        }
        self.assets.scroll_range = (0., 0.);
        if a.reduced_motion {
            input.dt = None;
        }
        let scale = scale.clamp(0.4, 5.);
        if view != View::Update {
            self.assets.notes = None;
        }
        if input.edge {
            if self.motion.last.is_some() {
                self.motion = Motion::default();
                self.departing = None;
                self.base = None;
            }
            return self.edge.draw(&mut self.fonts, scale, input);
        }
        self.edge = edge::Edge::default();
        let (tw, th, r) = self.dimensions(a, view, input.dt.is_none(), scale);
        let rubber = |distance: f32, limit: f32| limit * (1. - 1. / (distance * 0.9 / limit + 1.));
        let lean = rubber(input.lean.abs(), 44.) * input.lean.signum();
        let pull = rubber(input.pull.max(0.), 96.);
        let target = (
            tw + 0.4 * pull + 0.6 * lean.abs(),
            th + pull,
            r + 0.3 * pull,
        );
        self.motion.step(view, target, &input, a, lean, pull);
        let m = &mut self.motion;
        let base_scale = scale;
        let zoom = m.zoom.value;
        let scale = base_scale * zoom;
        let mut lean = m.lean.value / m.zoom.value;
        if a.ringing() && !a.reduced_motion {
            lean += player::sway(
                a.alarm_phase(),
                0.56,
                &[-3.5, 3.5, -3., 3., -2., 1.5, -1., 0.],
            );
        }
        let (w, h) = (m.width.value.max(24.), m.height.value.max(24.));
        let radius = m.radius.value.clamp(0., w.min(h) * 0.5);
        let gap = if a.bass_enabled()
            && (matches!(view, View::Idle | View::Media) || m.bass.pose.opacity > 0.001)
        {
            a.cfg.gap as f32 * 100. / (a.cfg.scale as f32 * m.zoom.value)
        } else {
            0.
        };
        let pad = if h > 45. { 20. } else { 3. };
        let up = (gap.min(21.) + 1.).max(if h > 45. { 6. } else { 1. });
        let bubble = m.bubble.bounds;
        let extra = bubble.map_or(0., |b| (b.x + b.w - w).max(0.));
        let canvas_h = bubble.map_or(h, |b| h.max(b.h));
        let left = -w * 0.5 + lean;
        let cx = w * 0.5 + pad;
        let mut c = Canvas::new(
            &mut self.fonts,
            w + pad * 2. + extra,
            canvas_h + up + pad * 1.45,
            scale,
        );
        // The native window follows the rounded center and top. Keep the same
        // origin for its contents so a resize cannot move the baseline by a pixel.
        let center = ((cx - lean) * scale).round() as i32;
        let top = (up * scale).round() as i32;
        let (pad, up) = if view.compact() {
            (center as f32 / scale + left, top as f32 / scale)
        } else {
            (pad, up)
        };
        c.x = pad;
        c.y = up;
        let body = rect(0., 0., w, h);
        let snap = input.dt.is_none();
        let tint = a.accent();
        let colored = a.cfg.on(Flag::Rim)
            && a.media.available()
            && (a.cfg.accent != 0 || a.media.cover.is_some())
            && (a.active_media() || view == View::MediaBig);
        let rim_target = if colored {
            (tint, 0.55)
        } else {
            (WHITE, 0.125)
        };
        let glass_on = a.cfg.on(Flag::Glass) && a.cfg.mode != Mode::Game;
        c.accent = m.accent.advance(tint, a.now, 0.45, snap, &mut m.active);
        let rim_now = m.rim.advance(rim_target, a.now, 0.45, snap, &mut m.active);
        let glass = m
            .glass
            .advance(u8::from(glass_on) as f32, a.now, 0.3, snap, &mut m.active);
        let alpha = 1. - 0.4 * glass;
        let (rim, rim_alpha) = if a.ringing() {
            let phase = a.alarm_phase() / 1.5;
            let stops = [
                (0., 0.),
                (0.04, 1.),
                (0.13, 0.3),
                (0.19, 0.9),
                (0.5, 0.),
                (1., 0.),
            ];
            let flash = stops.windows(2).find(|s| phase <= s[1].0).map_or(0., |s| {
                s[0].1 + (s[1].1 - s[0].1) * (phase - s[0].0) / (s[1].0 - s[0].0)
            });
            (
                ORANGE,
                if a.reduced_motion {
                    0.75
                } else {
                    0.13 + 0.87 * flash
                },
            )
        } else {
            rim_now
        };
        let base = BaseKey {
            width: w,
            height: h,
            radius,
            scale,
            pad,
            up,
            bubble,
            glass,
            rim,
            rim_alpha,
            ringing: a.ringing(),
        };
        let cacheable = !a.ringing()
            && !m.rim.moving()
            && !m.glass.moving()
            && (snap || (w == target.0 && h == target.1 && m.zoom.speed == 0.));
        if cacheable
            && let Some((key, img)) = &self.base
            && key == &base
        {
            c.pix.data_mut().copy_from_slice(img.data());
        } else {
            if h > 45. {
                let shadow = ((h - 40.) / 50.).min(1.);
                for i in (1..=12).rev() {
                    let d = i as f32 * 1.45;
                    c.rounded(
                        rect(-d, 5. - d, w + 2. * d, h + 2. * d),
                        radius + d,
                        0,
                        (0.009 + 0.003 * (12 - i) as f32) * shadow,
                    );
                }
            }
            c.pill(body, radius, bubble, alpha, rim, rim_alpha, a.ringing());
            if cacheable {
                self.base = Some((base, c.pix.clone()));
            } else {
                self.base = None;
            }
        }
        let tw = if view == View::Media { w } else { tw };
        // Keep artwork and the header in place as lyrics arrive. Only the
        // space between them and the bottom-aligned transport controls grows.
        let th = if view == View::MediaBig {
            h.max(176.)
        } else {
            th
        };
        let slide = transition::Slide::new(view, th, m.slide, m.age);
        m.active |= slide.is_some();
        if m.age >= if m.slide == 0. { 0.14 } else { 0.15 } {
            self.departing = None;
        }
        let fade = if m.slide == 0. {
            (m.age - 0.07).max(0.)
        } else {
            1.
        };
        let enter = (fade / 0.24).min(1.);
        let smooth = !snap && a.cfg.mode == Mode::Normal;
        let blur = if smooth && m.slide == 0. && !input.pressed {
            let velocity = m.width.speed.hypot(m.height.speed);
            (12. * (1. - fade / 0.3).max(0.).powi(3)).max((velocity / 650.).min(4.))
        } else {
            0.
        };
        let layer_needed =
            view != View::Idle && enter > 0.015 && (enter < 1. || blur * scale >= 2.1);
        let mask = (self.departing.is_some() || slide.is_some() || layer_needed)
            .then(|| transition::clip(&c, body, radius));
        if let (Some(old), Some(mask)) = (&self.departing, &mask) {
            transition::depart(&mut c, old, body, mask, m.slide, m.age, smooth);
        }
        let grow = 1. - 0.14 * (1. - fade / 0.38).max(0.).powi(3);
        let fit = (w / tw).min(h / th).min(1.) * grow;
        let offset_x = (w - tw * fit) * 0.5;
        let offset_y = (h - th * fit) * 0.5;
        let mut hits = vec![];
        if view != View::Idle && fit > 0.25 && enter > 0.015 {
            c.x = (pad + offset_x) / fit;
            c.y = (up + offset_y) / fit;
            c.scale = scale * fit;
            let pointer = input
                .pointer
                .map(|(x, y)| ((x - offset_x) / fit, (y - offset_y) / fit));
            let zoom_content = view.compact() && zoom != 1. && fit == 1.;
            let mut draw = |canvas: &mut Canvas<'_>, pointer| {
                let mut ui = Ui {
                    a,
                    c: canvas,
                    m,
                    assets: &mut self.assets,
                    w: tw,
                    h: th,
                    hits: &mut hits,
                    input: Input { pointer, ..input },
                };
                ui.draw(view);
            };
            if let Some(mask) = mask.as_ref().filter(|_| slide.is_some() || layer_needed) {
                let page = {
                    let mut layer = Canvas::new(c.fonts, tw, th, c.scale);
                    layer.accent = c.accent;
                    draw(
                        &mut layer,
                        pointer.and_then(|p| {
                            if let Some(slide) = &slide {
                                slide.pointer(p)
                            } else {
                                Some(p)
                            }
                        }),
                    );
                    layer.pix
                };
                if let Some(slide) = &slide {
                    slide.paint(&mut c, &page, mask);
                    slide.position_hits(&mut hits, tw);
                } else {
                    transition::arrive(&mut c, &page, enter, mask, blur);
                }
            } else if zoom_content {
                // Rasterize once at the monitor's density. Zoom the whole line,
                // not individually rounded glyphs at a new point size each frame.
                let mut layer =
                    Canvas::reuse(c.fonts, tw, th, base_scale, self.compact_layer.take());
                layer.accent = c.accent;
                draw(&mut layer, pointer);
                let pixels = layer.pix;
                c.zoom_layer(&pixels, zoom);
                self.compact_layer = Some(pixels);
            } else {
                c.alpha = enter;
                draw(&mut c, pointer);
            }
            for hit in &mut hits {
                let b = &mut hit.bounds;
                *b = rect(
                    offset_x + b.x * fit,
                    offset_y + b.y * fit,
                    b.w * fit,
                    b.h * fit,
                );
            }
            c.x = pad;
            c.y = up;
            c.scale = scale;
            c.alpha = 1.;
        }
        if !m.icon_hot {
            m.icon = None;
        }
        if a.timer.running()
            && a.timer.left(a.now) <= 10.
            && !a.reduced_motion
            && (view.compact() || view == View::TimerBig)
        {
            m.active |= a.timer.left(a.now).ceil() - a.timer.left(a.now) < 0.46;
        }
        if view == View::Idle {
            c.alpha = enter;
            if zoom != 1. && h == 34. {
                let mut layer = Canvas::reuse(c.fonts, w, h, base_scale, self.compact_layer.take());
                m.active |= m.bass.pose.clock(&mut layer, a, w, h, &mut m.digits.clock);
                let pixels = layer.pix;
                c.zoom_layer(&pixels, zoom);
                self.compact_layer = Some(pixels);
            } else {
                m.active |= m.bass.pose.clock(&mut c, a, w, h, &mut m.digits.clock);
            }
            c.alpha = 1.;
        }
        m.media.draw(&mut c, a, w, h, &m.bass.pose, &mut hits);
        m.bass.pose.draw(&mut c, w, h, gap, &m.media.eq.levels, a);
        m.active |= m.bubble.draw(&mut c, a, &mut m.digits, &mut hits);
        Frame {
            pix: c.pix,
            center,
            top,
            edge_y: None,
            scale,
            left,
            width: w,
            height: h,
            radius,
            bubble,
            scroll_range: self.assets.scroll_range,
            hits,
            moving: m.active,
        }
    }
}

struct Ui<'a, 'f> {
    a: &'a App,
    c: &'a mut Canvas<'f>,
    m: &'a mut Motion,
    assets: &'a mut Assets,
    w: f32,
    h: f32,
    hits: &'a mut Vec<Hit>,
    input: Input,
}
impl Ui<'_, '_> {
    fn draw(&mut self, v: View) {
        use View::*;
        match v {
            Menu | Settings | Modes | Lyrics | Look | TimerSet | Mixer | Activities | Shelf
            | Weather | Place | Qr | Update => self.panel(v),
            _ => self.player(v),
        }
    }
    fn hot(&self, b: Rect) -> bool {
        self.input.pointer.is_some_and(|(x, y)| b.contains(x, y))
    }
    fn hit(&mut self, b: Rect, action: Action) -> bool {
        self.hits.push(Hit { bounds: b, action });
        self.hot(b)
    }
    fn button(&mut self, b: Rect, label: &str, bg: u32, fg: u32, size: f32, action: Action) {
        let hot = self.hit(b, action);
        let color = if hot {
            mix(bg, if self.input.pressed { 0 } else { WHITE }, 0.16)
        } else {
            bg
        };
        self.c.rounded(b, (b.h * 0.5).min(14.), color, 1.);
        self.c
            .center(b.cx(), b.cy() - 0.4, label, size, fg, b.w - 5.);
    }
    fn icon_button(&mut self, b: Rect, icon: char, size: f32, color: u32, action: Action) {
        let hot = self.hit(b, action);
        if hot {
            self.c.rounded(
                b,
                b.h * 0.5,
                WHITE,
                if self.input.pressed { 0.22 } else { 0.11 },
            );
        }
        self.c.icon(b.cx(), b.cy(), icon, size, color);
    }
    fn header(&mut self, title: &str) {
        let b = rect(12., 6., self.w - 24., 32.);
        let hot = self.hit(b, Action::Back);
        let color = if hot { WHITE } else { DIM };
        self.c.icon(26., 22., '\u{e76b}', 11., color);
        self.c.text(40., 21.5, title, 11.5, color, self.w - 64.);
    }
}
