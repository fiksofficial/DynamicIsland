//! Shared immediate-mode UI. Hit testing and rendering use the same logical coordinates.
#![allow(clippy::too_many_arguments)]
mod icons;
mod paint;
mod panels;
mod player;
pub mod preview;
use crate::{
    app::{Action, App, Gadget, View},
    config::{Flag, Mode},
    motion::{Rhythm, Spring},
};
pub use paint::Rect;
use paint::*;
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
    pub scale: f32,
    pub left: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub bubble: f32,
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
        rect(0., 0., self.width, self.height).contains(p.0, p.1) || self.hit(p).is_some()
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
}

#[derive(Default)]
struct Motion {
    last: Option<View>,
    width: Spring,
    height: Spring,
    radius: Spring,
    enter: Spring,
    bubble: Spring,
    hover: Spring,
    hover_y: Spring,
    switches: HashMap<&'static str, Spring>,
    rhythm: Rhythm,
    nod: f32,
    sway: f32,
    line: Spring,
    scroll: Spring,
    slide: f32,
    active: bool,
    age: f32,
    track: String,
}
impl Motion {
    fn step(&mut self, view: View, size: (f32, f32, f32), bubble: f32, input: &Input, app: &App) {
        let (w, h, r) = size;
        let snap = input.dt.is_none() || app.reduced_motion || self.last.is_none();
        if self.last != Some(view) {
            self.slide = if self.last == view.parent() {
                1.
            } else if self.last.and_then(View::parent) == Some(view) {
                -1.
            } else {
                0.
            };
            self.last = Some(view);
            self.enter = Spring::at(0.);
            self.hover = Spring::default();
            self.age = 0.;
            self.line = Spring::at(app.line().unwrap_or(0) as f32);
            self.scroll = Spring::default();
        }
        let dt = input.dt.unwrap_or_default();
        self.age += dt;
        if snap {
            self.width = Spring::at(w);
            self.height = Spring::at(h);
            self.radius = Spring::at(r);
            self.enter = Spring::at(1.);
            self.bubble = Spring::at(bubble);
            self.age = 1.;
            self.active = false;
        } else {
            self.active = self.width.tick(w, dt)
                | self.height.tick(h, dt)
                | self.radius.tick(r, dt)
                | self.enter.step(1., dt, 250., 29.)
                | self.bubble.step(bubble, dt, 260., 24.);
        }
        if app.media.playing && !app.reduced_motion && app.cfg.on(Flag::Bass) {
            (self.nod, self.sway) = self.rhythm.advance(app.levels[0].max(app.levels[1]), dt);
        } else {
            self.rhythm = Rhythm::default();
            self.nod = 0.;
            self.sway = 0.;
        }
        let line = app.line().unwrap_or(0) as f32;
        if snap || self.track != app.media.title || !app.cfg.on(Flag::LyricEffects) {
            self.line = Spring::at(line);
            self.track = app.media.title.clone();
        }
        self.active |= self.line.step(line, dt, 170., 24.);
    }
}

#[derive(Default)]
struct Assets {
    gadget: Option<(Gadget, Pixmap)>,
    thumbs: HashMap<PathBuf, Arc<Pixmap>>,
    karaoke: Option<Arc<player::Layout>>,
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
    extra: f32,
    edge: bool,
    glass: bool,
    rim: u32,
    rim_alpha: f32,
    ringing: bool,
}

pub struct Renderer {
    fonts: Fonts,
    motion: Motion,
    assets: Assets,
    base: Option<(BaseKey, Pixmap)>,
}
impl Renderer {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            fonts: Fonts::system()?,
            motion: Motion::default(),
            assets: Assets::default(),
            base: None,
        })
    }
    pub fn thumbnail(&mut self, path: PathBuf, picture: Arc<Pixmap>) {
        if self.assets.thumbs.len() >= 100 {
            self.assets.thumbs.clear();
        }
        self.assets.thumbs.insert(path, picture);
    }
    fn dimensions(&mut self, a: &App, view: View) -> (f32, f32, f32) {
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
                let word = compact_text(a);
                let width = word
                    .chars()
                    .take(90)
                    .map(|c| self.fonts.glyph_width(c, 12.5))
                    .sum::<f32>();
                ((width + 82.).clamp(210., 440.), 34., 17.)
            }
            MediaBig => (380., if a.lines.is_empty() { 176. } else { 250. }, 40.),
            IdleBig => (320., 124., 38.),
            TimerBig => (330., 92., 40.),
            TimerSet => (350., 190., 38.),
            RecordBig => (340., 92., 40.),
            RecordSet => (320., 92., 40.),
            Menu => (300., 408., 34.),
            Settings => (330., 454., 34.),
            Look => (366., 466., 34.),
            Mixer => (
                380.,
                (104. + a.audio.apps.len().min(7) as f32 * 48.).max(148.),
                34.,
            ),
            Modes => (368., 330., 34.),
            Lyrics => (352., 312., 34.),
            Karaoke => (380., 400., 36.),
            Activities => (
                360.,
                (110. + a.activities.len().min(6) as f32 * 52.).max(164.),
                34.,
            ),
            Shelf => (380., 136., 34.),
            Weather => (
                340.,
                if a.forecast.is_some() && a.cfg.on(Flag::Weather) {
                    234.
                } else {
                    190.
                },
                34.,
            ),
            Place => (336., 168. + a.results.len().min(5) as f32 * 43., 34.),
            Qr => (320., 104., 34.),
            Update => (
                340.,
                match &a.update {
                    crate::update::Stage::Available(r) => 166. + r.notes.len() as f32 * 24.,
                    _ => 158.,
                },
                34.,
            ),
        }
    }
    pub fn render(&mut self, a: &App, scale: f32, mut input: Input) -> Frame {
        let view = a.view();
        if view != View::Headset {
            self.assets.gadget = None;
        }
        if view != View::Karaoke {
            self.assets.karaoke = None;
        }
        self.assets.scroll_range = (0., 0.);
        if a.reduced_motion {
            input.dt = None;
        }
        let scale = scale.clamp(0.4, 5.);
        let (tw, th, r) = self.dimensions(a, view);
        let lean = 44. * (input.lean / 55.).tanh();
        let pull = 96. * (input.pull.max(0.) / 105.).tanh();
        let press = if input.pressed && view.compact() {
            -1.5
        } else {
            0.
        };
        let mut target = (
            tw + 0.4 * pull + 0.6 * lean.abs() + press,
            th + pull + press,
            r + 0.25 * pull,
        );
        let mut bubbles = vec![];
        if view.compact() && !input.edge {
            if a.obs.recording && view != View::Record {
                bubbles.push((View::RecordBig, 82.));
            }
            if a.timer.active() && view != View::Timer {
                bubbles.push((View::TimerBig, 80.));
            }
            if !a.cfg.shelf.is_empty() {
                bubbles.push((View::Shelf, 55.));
            }
        }
        let total = bubbles.iter().map(|(_, w)| *w).sum::<f32>();
        if input.edge {
            target = (84. + pull * 0.75, 6. + pull * 0.13, 5.);
        }
        self.motion.step(view, target, total, &input, a);
        let m = &mut self.motion;
        let (w, h) = (m.width.value.max(24.), m.height.value.max(5.));
        let radius = m.radius.value.min(h * 0.5).max(3.);
        let ears = a.cfg.on(Flag::Bass)
            && a.cfg.mode != Mode::Game
            && matches!(view, View::Idle | View::Media)
            && !input.edge;
        let pad = if h > 45. { 20. } else { 3. };
        let up = if ears {
            a.cfg.gap.min(18) as f32 + 1.
        } else if h > 45. {
            6.
        } else {
            1.
        };
        let extra = if total > 0. { total + 9. } else { 0. };
        let left = -w * 0.5 + lean;
        let cx = w * 0.5 + pad;
        let mut c = Canvas::new(
            &mut self.fonts,
            w + pad * 2. + extra,
            h + up + pad * 1.45,
            scale,
        );
        c.x = pad;
        c.y = up;
        let body = rect(0., 0., w, h);
        let accent = a.accent();
        let glass = a.cfg.on(Flag::Glass) && a.cfg.mode == Mode::Normal;
        let alpha = if glass { 0.69 } else { 1. };
        let rim = if a.ringing() { ORANGE } else { accent };
        let rim_alpha = if a.ringing() {
            0.75 + 0.25 * (a.now as f32 * 9.).sin()
        } else if a.cfg.on(Flag::Rim) {
            0.45
        } else {
            0.
        };
        let base = BaseKey {
            width: w,
            height: h,
            radius,
            scale,
            extra,
            edge: input.edge,
            glass,
            rim,
            rim_alpha,
            ringing: a.ringing(),
        };
        let cacheable =
            !ears && !a.ringing() && (input.dt.is_none() || (w == target.0 && h == target.1));
        if cacheable
            && let Some((key, img)) = &self.base
            && key == &base
        {
            c.pix.data_mut().copy_from_slice(img.data());
        } else {
            if h > 45. && !input.edge {
                for i in (1..=12).rev() {
                    let d = i as f32 * 1.45;
                    c.rounded(
                        rect(-d, 5. - d, w + 2. * d, h + 2. * d),
                        radius + d,
                        0,
                        0.009 + 0.003 * (12 - i) as f32,
                    );
                }
            }
            if ears {
                player::ears(&mut c, a, w, m);
            }
            if glass && !input.edge {
                c.glass(body, radius, alpha);
            } else {
                c.rounded(body, radius, 0, if input.edge { 0.84 } else { 1. });
            }
            if !input.edge && rim_alpha > 0. {
                c.rounded(body, radius, rim, rim_alpha);
                let stroke = if a.ringing() { 1.6 } else { 0.7 };
                let inside = rect(stroke, stroke, w - 2. * stroke, h - 2. * stroke);
                if glass {
                    c.glass(inside, radius - stroke, alpha);
                } else {
                    c.rounded(inside, radius - stroke, 0, 1.);
                }
            }
            if glass && !input.edge {
                c.rounded(rect(2., 1.5, w - 4., h - 3.), radius - 1., WHITE, 0.055);
                c.line(radius, 1.5, w - radius, 1.5, 0.8, WHITE, 0.23);
            }
            if cacheable {
                self.base = Some((base, c.pix.clone()));
            } else {
                self.base = None;
            }
        }
        let fit = (w / tw).min(h / th).min(1.);
        let enter = m.enter.value.clamp(0., 1.);
        let offset_x = (w - tw * fit) * 0.5 + (1. - enter) * m.slide * 22.;
        let offset_y = (h - th * fit) * 0.5;
        let mut hits = vec![];
        if !input.edge && fit > 0.25 && enter > 0.015 {
            c.x = (pad + offset_x) / fit;
            c.y = (up + offset_y) / fit;
            c.scale = scale * fit;
            c.alpha = enter;
            let mut ui = Ui {
                a,
                c: &mut c,
                m,
                assets: &mut self.assets,
                w: tw,
                h: th,
                hits: &mut hits,
                input,
            };
            ui.draw(view);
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
        if input.edge {
            c.line(w * 0.3, h * 0.5, w * 0.7, h * 0.5, 1., WHITE, 0.4);
        }
        if total > 0. && m.bubble.value > 2. {
            let bw = m.bubble.value.min(total);
            let x = w + 7.;
            let t = (bw / total).clamp(0., 1.);
            if t < 0.96 {
                let bridge = (1. - t) * 18.;
                c.rounded(rect(w - 6., 17. - bridge * 0.5, 21., bridge), 4., 0, 1.);
            }
            c.rounded(rect(x, 0., bw, 34.), 17., 0, alpha);
            if rim_alpha > 0. {
                c.rounded(rect(x, 0., bw, 34.), 17., rim, rim_alpha);
                let inside = rect(x + 0.7, 0.7, bw - 1.4, 32.6);
                if glass {
                    c.glass(inside, 16.5, alpha);
                } else {
                    c.rounded(inside, 16.5, 0, 1.);
                }
            }
            if t > 0.93 {
                let mut bx = x;
                for (v, size) in bubbles {
                    let b = rect(bx, 0., size, 34.);
                    if input.pointer.is_some_and(|p| b.contains(p.0, p.1)) {
                        c.rounded(b, 17., WHITE, 0.13);
                    }
                    hits.push(Hit {
                        bounds: b,
                        action: Action::Open(v),
                    });
                    player::bubble(&mut c, a, b, v);
                    bx += size;
                }
            }
        }
        Frame {
            pix: c.pix,
            center: ((cx - lean) * scale).round() as i32,
            top: (up * scale).round() as i32,
            scale,
            left,
            width: w,
            height: h,
            radius,
            bubble: m.bubble.value.clamp(0., total),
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
fn compact_text(a: &App) -> &str {
    if let Some(i) = a.line()
        && a.cfg.on(Flag::Lyrics)
    {
        let l = &a.lines[i];
        if !l.text.trim().is_empty() {
            return &l.text;
        }
        return "• • •";
    }
    &a.media.title
}
