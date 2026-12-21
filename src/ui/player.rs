use super::*;
use crate::{
    app::{Action::*, Slider, Transport, time, timer_time},
    lyrics, obs,
};
use tiny_skia::PathBuilder;
use unicode_segmentation::UnicodeSegmentation;

fn record_hint(link: obs::Link) -> Option<(&'static str, &'static str)> {
    match link {
        obs::Link::Ready => None,
        obs::Link::Disabled => Some((
            "Инструменты → Настройки сервера WebSocket",
            "Включите сервер в OBS",
        )),
        obs::Link::Refused => Some(("Пароль сервера WebSocket не подошёл", "OBS не пустил")),
        obs::Link::Closed => Some(("Остров подключится сам", "OBS не запущен")),
    }
}
pub(super) fn record_width(link: obs::Link, fonts: &mut Fonts, scale: f32) -> f32 {
    let Some((caption, title)) = record_hint(link) else {
        return 320.;
    };
    let text = fonts
        .measure(caption, 12., Face::Regular, scale)
        .max(fonts.measure(title, 21., Face::Bold, scale));
    (52. + 2. * (text * 0.5).ceil()).min(320.)
}
fn record_beat(a: &App) -> f32 {
    if a.reduced_motion || a.obs.paused {
        return 1.;
    }
    let t = a.recording_time().fract() as f32 / 0.9;
    let phase = if t < 0.45 {
        t / 0.45
    } else {
        ((1. - t) / 0.55).max(0.)
    };
    0.675 + 0.325 * (phase * std::f32::consts::PI).cos()
}
fn timer_motion(a: &App) -> (u32, f32) {
    let left = a.timer.left(a.now);
    let tint = if left <= 10. { RED } else { ORANGE };
    if left > 10. || a.reduced_motion || !a.timer.running() {
        return (tint, 0.);
    }
    let age = (left.ceil() - left) as f32;
    let pulse = if age < 0.11 {
        1. - (1. - age / 0.11).powi(3)
    } else if age < 0.46 {
        0.5 + 0.5 * ((age - 0.11) * std::f32::consts::PI / 0.35).cos()
    } else {
        0.
    };
    (tint, pulse)
}
pub(super) fn sway(t: f32, duration: f32, frames: &[f32]) -> f32 {
    if t < 0. || t >= duration {
        return 0.;
    }
    let pos = t * frames.len() as f32 / duration;
    let index = (pos as usize).min(frames.len() - 1);
    let start = if index == 0 { 0. } else { frames[index - 1] };
    start + (frames[index] - start) * (0.5 - 0.5 * (std::f32::consts::PI * pos.fract()).cos())
}
pub(super) fn land(t: f32, amplitude: f32) -> f32 {
    let p = 1. - t.clamp(0., 1.);
    1. - p * p * p + amplitude * p * (std::f32::consts::PI * p).sin()
}
fn headset_icon(kind: Gadget) -> char {
    if kind == Gadget::Speaker {
        '\u{e7f5}'
    } else {
        '\u{e7f6}'
    }
}
pub(super) fn bubble(
    c: &mut Canvas<'_>,
    a: &App,
    b: Rect,
    v: View,
    digits: &mut digits::Counters,
) -> bool {
    match v {
        View::TimerBig => {
            let (color, pulse) = timer_motion(a);
            c.arc(
                b.x + 18.,
                17.,
                7.5 * (1. + 0.24 * pulse),
                a.timer.share(a.now),
                2.4,
                color,
            );
            digits.timer.draw(
                c,
                a.now,
                b.x + 67.,
                16.5,
                &timer_time(a.timer.left(a.now)),
                12.5,
                if a.timer.running() {
                    color
                } else {
                    mix(color, 0, 0.5)
                },
                42.,
                1.,
            )
        }
        View::RecordBig => {
            let color = if a.obs.paused { ORANGE } else { RED };
            c.dot(b.x + 16., 17., 4., color, record_beat(a));
            let elapsed = time(a.recording_time());
            digits.record.draw(
                c,
                a.now,
                b.x + 67.,
                16.5,
                &elapsed,
                if elapsed.len() > 5 { 10.5 } else { 12.5 },
                if a.obs.paused {
                    mix(color, 0, 0.5)
                } else {
                    color
                },
                46.,
                1.,
            )
        }
        _ => {
            c.menu_icon(b.x + 19., 17., '\u{e8b7}', 15., WHITE, -1.);
            digits.shelf.draw(
                c,
                a.now,
                b.x + b.w - 12.,
                16.5,
                &a.cfg.shelf.len().to_string(),
                12.5,
                WHITE,
                b.w - 30.,
                1.,
            )
        }
    }
}

#[derive(Default)]
pub(super) struct Seek {
    bar: line_bar::LineBar,
    fill: Spring,
    thickness: Spring,
    held: Option<(f32, f64)>,
    track: Option<f64>,
}
impl Seek {
    pub(super) fn hold(&mut self, value: f32, now: f64) {
        self.held = Some((value, now + 1.));
    }
    fn fraction(&mut self, position: f32, now: f64, drag: Option<f32>) -> f32 {
        if let Some(drag) = drag {
            self.held = None;
            return drag;
        }
        if let Some((value, until)) = self.held {
            if now < until && (value - position).abs() >= 0.02 {
                return value;
            }
            self.held = None;
        }
        position
    }
}
fn volume_icon(level: f32, muted: bool) -> char {
    if muted || (level * 100.).round() == 0. {
        '\u{e74f}'
    } else if level < 0.34 {
        '\u{e993}'
    } else if level < 0.67 {
        '\u{e994}'
    } else {
        '\u{e995}'
    }
}
fn battery(c: &mut Canvas<'_>, x: f32, y: f32, q: u8, color: u32, age: f32) {
    let fill = 1. - (1. - ((age - 0.25) / 0.7).clamp(0., 1.)).powi(3);
    c.rounded(rect(x, y - 6.5, 24., 13.), 4., WHITE, 0.4);
    c.rounded(rect(x + 1., y - 5.5, 22., 11.), 3., 0, 1.);
    c.rounded(
        rect(x + 2., y - 4.5, 20. * q as f32 / 100. * fill, 9.),
        2.,
        color,
        1.,
    );
    c.rounded(rect(x + 25., y - 2.5, 2., 5.), 1., WHITE, 0.4);
}
fn play_icon(c: &mut Canvas<'_>, x: f32, y: f32, playing: bool, col: u32, size: f32) {
    if playing {
        for dx in [-0.23, 0.23] {
            c.rounded(
                rect(
                    x + (dx - 0.145) * size,
                    y - size * 0.48,
                    size * 0.29,
                    size * 0.96,
                ),
                size * 0.08,
                col,
                1.,
            );
        }
    } else {
        triangle(c, x + size * 0.08, y, size, col);
    }
}
fn triangle(c: &mut Canvas<'_>, x: f32, y: f32, s: f32, col: u32) {
    let mut p = PathBuilder::new();
    p.move_to(x - s * 0.36, y - s.abs() * 0.47);
    p.line_to(x + s * 0.41, y);
    p.line_to(x - s * 0.36, y + s.abs() * 0.47);
    p.close();
    c.path(p.clone(), col, 1., 0.);
    c.path(p, col, 1., 1.4);
}

/// Only recompute line wrapping when the song, scale or panel width changes.
pub(super) struct Layout {
    scale: f32,
    width: f32,
    source: Vec<lyrics::Line>,
    rows: Vec<Row>,
    height: f32,
    karaoke: bool,
}
struct Row {
    top: f32,
    height: f32,
    span: f32,
    parts: Vec<(String, f32)>,
}
#[derive(Default)]
pub(super) struct Wave {
    current: Option<usize>,
    offsets: Vec<(usize, Spring, f32)>,
}
impl Layout {
    fn new(c: &mut Canvas<'_>, source: &[lyrics::Line], width: f32, karaoke: bool) -> Self {
        let mut height = 0.;
        let mut rows = Vec::with_capacity(source.len());
        let size = if karaoke { 19. } else { 14. };
        for line in source {
            let mut lines = if line.text.trim().is_empty() {
                vec!["• • •".into()]
            } else {
                c.fonts.wrap(&line.text, size, Face::Bold, c.scale, width)
            };
            if !karaoke && lines.len() > 2 {
                lines.truncate(2);
                let second = &mut lines[1];
                let mut used =
                    c.measure(second, size, Face::Bold) + c.measure("…", size, Face::Bold);
                let mut end = second.len();
                for (i, cluster) in second.grapheme_indices(true).rev() {
                    if used <= width && !cluster.trim().is_empty() {
                        break;
                    }
                    used -= c.measure(cluster, size, Face::Bold);
                    end = i;
                }
                second.truncate(end);
                second.push('…');
            }
            let h = if karaoke {
                lines.len() as f32 * 24. + 14.
            } else {
                lines.len() as f32 * 18. + 4.
            };
            let parts: Vec<_> = lines
                .into_iter()
                .map(|s| {
                    let span = c.measure(&s, size, Face::Bold) + 26.;
                    (s, span)
                })
                .collect();
            let span = parts.iter().map(|p| p.1).sum();
            rows.push(Row {
                top: height,
                height: h,
                span,
                parts,
            });
            height += h;
        }
        Self {
            scale: c.scale,
            width,
            source: source.to_vec(),
            rows,
            height,
            karaoke,
        }
    }
}

impl Ui<'_, '_> {
    pub(super) fn player(&mut self, v: View) {
        let a = self.a;
        let audio = &a.audio.master;
        match v {
            View::Media => {
                self.m.active |= self.m.compact.draw(self.c, a, self.w, self.input);
            }
            View::Activity => {
                if let Some(t) = a.activities.first() {
                    media_spot::activity(self.c, t, 19., 17., 19., a);
                    self.c.text(36., 16.5, &t.name, 13., WHITE, 104.);
                    if a.activities.len() > 1 {
                        self.c.right(
                            151.,
                            16.5,
                            &format!("+{}", a.activities.len() - 1),
                            12.,
                            DIM,
                            28.,
                        );
                    }
                    self.c
                        .right(self.w - 15., 16.5, &t.amount, 12.5, GREEN, 71.);
                }
            }
            View::Timer | View::Record => {
                let timer = v == View::Timer;
                let paused = if timer {
                    !a.timer.running()
                } else {
                    a.obs.paused
                };
                let (tint, pulse) = timer_motion(a);
                let col = if timer {
                    tint
                } else if paused {
                    ORANGE
                } else {
                    RED
                };
                if timer {
                    self.c.arc(
                        18.,
                        17.,
                        8. * (1. + pulse * 0.24),
                        a.timer.share(a.now),
                        2.4,
                        col,
                    );
                } else {
                    self.c.dot(19., 17., 5., col, record_beat(a));
                }
                let s = if timer {
                    timer_time(a.timer.left(a.now))
                } else {
                    time(a.recording_time())
                };
                let counter = if timer {
                    &mut self.m.digits.timer
                } else {
                    &mut self.m.digits.record
                };
                self.m.active |= counter.draw(
                    self.c,
                    a.now,
                    self.w - 14.,
                    16.5,
                    &s,
                    13.5,
                    if paused { mix(col, 0, 0.5) } else { col },
                    89.,
                    1.,
                );
            }
            View::Volume => {
                self.m.active |= self.m.volume_glyph.draw(
                    self.c,
                    a,
                    self.input.dt.is_none() || self.m.age < 0.14,
                );
                let target = if audio.muted { 0. } else { audio.level * 162. };
                if let Some(dt) = self.input.dt {
                    self.m.active |= self.m.volume.step(target, dt, 480., 38.)
                        | self.m.push.step(
                            if a.now < a.push_until { 7. } else { 0. },
                            dt,
                            420.,
                            18.,
                        );
                } else {
                    self.m.volume = Spring::at(target);
                    self.m.push = Spring::default();
                }
                let push = self.m.push.value.max(-7.);
                let h = 5. * (1. - push * 0.22 / 7.);
                let x = if audio.level <= 0.001 {
                    42. - push
                } else {
                    42.
                };
                self.c
                    .rounded(rect(x, 17. - h * 0.5, 162. + push, h), h / 2., 0x343438, 1.);
                self.c.rounded(
                    rect(
                        x,
                        17. - h * 0.5,
                        self.m.volume.value.clamp(0., 162.) * (1. + push / 162.),
                        h,
                    ),
                    h / 2.,
                    WHITE,
                    1.,
                );
                let label = format!("{}", (audio.level * 100.).round());
                self.m.active |= self
                    .m
                    .digits
                    .volume
                    .draw(self.c, a.now, 227., 16.5, &label, 12.5, WHITE, 40., 0.5);
            }
            View::Charge => {
                let q = a.battery.unwrap_or_default().0;
                let age = self.m.age;
                let grow = land((age - 0.07) / 0.52, 0.7);
                self.m.active |= age < 0.95;
                self.c.status_icon(
                    20.,
                    17.,
                    &icons::CHARGING,
                    16. * (0.3 + 0.7 * grow),
                    GREEN,
                    35. * (grow - 1.),
                    12.,
                );
                self.c.text(33., 16.5, "Зарядка", 13., WHITE, 104.);
                self.m.active |= self.m.digits.battery.draw(
                    self.c,
                    a.now,
                    self.w - 47.,
                    16.5,
                    &format!("{q}%"),
                    13.,
                    GREEN,
                    45.,
                    1.,
                );
                battery(self.c, self.w - 40., 17., q, GREEN, age);
            }
            View::Focus => {
                let age = self.m.age - 0.07;
                let (angle, scale, tint) = if a.focus {
                    (
                        80. * (land(age / 0.62, 0.5) - 1.),
                        0.4 + 0.6 * land(age / 0.52, 0.5),
                        VIOLET,
                    )
                } else {
                    let p = land(age / 0.42, 0.);
                    (24. * p, 1. - 0.16 * p, DIM)
                };
                self.m.active |= age < 0.62;
                self.c
                    .status_icon(21., 17., &icons::MOON, 18. * scale, tint, angle, 12.);
                self.c.text(39., 16.5, "Не беспокоить", 13., WHITE, 128.);
                self.c.right(
                    self.w - 15.,
                    16.5,
                    if a.focus { "Вкл." } else { "Выкл." },
                    13.,
                    tint,
                    60.,
                );
            }
            View::Headset => {
                if let Some(device) = &a.headset {
                    let low = device.charge <= 20;
                    let tint = if low { RED } else { WHITE };
                    let t = self.m.age - 0.08;
                    let swing = |duration: f32, period: f32, from: f32, amplitude: f32| {
                        if a.reduced_motion {
                            return 0.;
                        }
                        if t < duration {
                            return from * (1. - land(t / duration, 0.45));
                        }
                        let u = (t - duration) / period;
                        let k = 0.5 - 0.5 * (std::f32::consts::PI * u.fract()).cos();
                        amplitude
                            * if u < 1. {
                                k
                            } else if (u as u32).is_multiple_of(2) {
                                2. * k - 1.
                            } else {
                                1. - 2. * k
                            }
                    };
                    let turn = swing(0.9, 1.25, -140., 11.);
                    let lift = swing(0.7, 1.05, -34., 1.);
                    let rock = if low && !a.reduced_motion {
                        sway(t - 0.9, 0.7, &[-13., 11., -8., 5., -2., 0.])
                    } else {
                        0.
                    };
                    if let Some(sheet) = self.assets.sheet(device.kind) {
                        self.c
                            .gadget(sheet, rect(11., 9.5 + lift, 58., 45.), turn, rock);
                    }
                    self.c.text(76., 22., &device.name, 14., WHITE, 152.);
                    self.c.sub(
                        76.,
                        41.,
                        if low {
                            "Низкий заряд"
                        } else {
                            "Подключено"
                        },
                        12.,
                        if low { RED } else { DIM },
                        152.,
                    );
                    self.m.active |= self.m.digits.headset.draw(
                        self.c,
                        a.now,
                        self.w - 54.,
                        31.5,
                        &format!("{}%", device.charge),
                        14.,
                        tint,
                        44.,
                        1.,
                    );
                    battery(self.c, self.w - 47., 32., device.charge, tint, self.m.age);
                }
            }
            View::Toast => {
                self.c.text(68., 23., a.media.name(), 14., WHITE, 207.);
                self.artist(68., 43., 207.);
            }
            View::Notice => self.notice(),
            View::Loading => {
                let crate::update::Stage::Downloading(done, info) = &a.update else {
                    return;
                };
                self.download_ring(18., 17., 7.75, 2.5);
                self.m.active |= self.m.digits.loading.draw(
                    self.c,
                    a.now,
                    self.w - 14.,
                    16.5,
                    &format!("{}%", info.percent(*done)),
                    13.5,
                    ORANGE,
                    65.,
                    1.,
                );
            }
            View::IdleBig => self.clock(),
            View::MediaBig => self.expanded(),
            View::Karaoke => self.karaoke(),
            View::TimerBig | View::RecordBig => self.controls(v == View::TimerBig),
            View::RecordSet => self.record_setup(),
            _ => {}
        }
    }
    fn clock(&mut self) {
        let a = self.a;
        self.m.active |= self
            .m
            .digits
            .clock
            .draw(self.c, a.now, 26., 48., &a.clock, 46., WHITE, 181., 0.);
        self.c.sub(28., 89., &a.date, 13., DIM, 173.);
        if a.focus {
            let moon = 41. + self.c.measure(&a.date, 13., Face::Regular).min(173.);
            self.c
                .status_icon(moon, 89., &icons::MOON, 13., VIOLET, 0., 12.);
        }
        let weather = a.forecast.as_ref().filter(|_| a.cfg.on(Flag::Weather));
        let rows = 1
            + weather.is_some() as usize
            + a.headset.is_some() as usize
            + a.battery.is_some() as usize;
        let mut y = 62. - (rows - 1) as f32 * 13.;
        let mut row = |ui: &mut Self, icon: char, text: &str, color, action| {
            let bounds = rect(222., y - 13., 84., 26.);
            if ui.hit(bounds, action) {
                ui.c.rounded(bounds, 9., CHIP, 1.);
            }
            let x = 280. - ui.c.measure(text, 13., Face::Bold).min(48.);
            if weather.is_some() && action == Open(View::Weather) {
                ui.c.menu_icon(x, y, icon, 16., DIM, ui.m.age);
                ui.m.active |= ui.m.age < menu_art::DURATION;
            } else {
                ui.c.icon(x, y, icon, 16., DIM);
            }
            let counter = match action {
                Open(View::Weather) => &mut ui.m.digits.weather,
                Open(View::Menu) => &mut ui.m.digits.battery,
                _ if icon == '\u{e7f6}' || icon == '\u{e7f5}' => &mut ui.m.digits.headset,
                _ => &mut ui.m.digits.volume,
            };
            ui.m.active |= counter.draw(ui.c, a.now, 296., y - 0.4, text, 13., color, 48., 1.);
            y += 26.;
        };
        if let Some(f) = weather {
            row(
                self,
                menu_art::weather_code(f.now),
                &crate::weather::temperature(f.now.degrees),
                WHITE,
                Open(View::Weather),
            );
        }
        let master = &a.audio.master;
        let level = if master.muted {
            "выкл".into()
        } else {
            format!("{}%", (master.level * 100.).round())
        };
        row(
            self,
            volume_icon(master.level, master.muted),
            &level,
            WHITE,
            Open(View::Mixer),
        );
        if let Some(d) = &a.headset {
            row(
                self,
                headset_icon(d.kind),
                &format!("{}%", d.charge),
                if d.charge <= 20 { RED } else { WHITE },
                Open(View::Mixer),
            );
        }
        if let Some((percent, plugged)) = a.battery {
            row(
                self,
                '\u{e850}',
                &format!("{percent}%"),
                if plugged { GREEN } else { WHITE },
                Open(View::Menu),
            );
        }
    }
    fn controls(&mut self, timer: bool) {
        let a = self.a;
        let paused = if timer {
            !a.timer.running()
        } else {
            a.obs.paused
        };
        let (tint, pulse) = timer_motion(a);
        let color = if timer {
            tint
        } else if paused {
            ORANGE
        } else {
            RED
        };
        let label = if timer {
            format!("Таймер · {}", a.timer.description())
        } else if paused {
            "OBS · Пауза".into()
        } else {
            "OBS · Запись".into()
        };
        let txt = if timer {
            timer_time(a.timer.left(a.now))
        } else {
            time(a.recording_time())
        };
        let right = self.w - 26.;
        let label_color = if timer || paused { color } else { WHITE };
        let label_y = if timer { 22. } else { 16. };
        self.c
            .right(right, label_y, &label, 12., mix(0, label_color, 0.8), 174.);
        let size = if timer {
            40. * (1. + pulse * 0.05)
        } else if txt.len() > 7 {
            34.
        } else {
            40.
        };
        let counter = if timer {
            &mut self.m.digits.timer
        } else {
            &mut self.m.digits.record
        };
        self.m.active |= counter.draw(
            self.c,
            a.now,
            right,
            if timer { 51. } else { 43. },
            &txt,
            size,
            if paused {
                mix(0, label_color, 0.5)
            } else {
                label_color
            },
            right - 140.,
            1.,
        );
        if !timer {
            let width = self.c.measure(&label, 12., Face::Bold);
            self.c.dot(
                right - width - 10.,
                label_y + 0.5,
                3.5,
                color,
                record_beat(a),
            );
            let mut info = if a.obs.bytes >= 1 << 30 {
                format!("{:.1} ГБ", a.obs.bytes as f64 / 1073741824.)
            } else if a.obs.bytes > 0 {
                format!("{:.0} МБ", a.obs.bytes as f64 / 1048576.)
            } else {
                String::new()
            };
            if !a.obs.scene.is_empty() {
                if !info.is_empty() {
                    info.push_str(" · ");
                }
                info.push('«');
                info.push_str(&a.obs.scene);
                info.push('»');
            }
            self.c
                .label(right, 72., &info, 11., Face::Regular, DIM, 180., 1.);
        }
        let (toggle, stop) = if timer {
            (Pause, Stop)
        } else {
            (
                Obs(if paused {
                    obs::Command::Resume
                } else {
                    obs::Command::Pause
                }),
                Obs(obs::Command::Stop),
            )
        };
        let (pause_x, stop_x) = if timer { (45., 105.) } else { (105., 45.) };
        let toggle_hot = self.hit(rect(pause_x - 25., 21., 50., 50.), toggle);
        let stop_hot = self.hit(rect(stop_x - 25., 21., 50., 50.), stop);
        let pause_color = if timer || paused { color } else { WHITE };
        let stop_color = if timer { WHITE } else { RED };
        if timer {
            self.c.arc(
                pause_x,
                46.,
                23.5 * (1. + pulse * 0.05),
                a.timer.share(a.now),
                3.,
                color,
            );
        }
        self.c.dot(
            pause_x,
            46.,
            if timer { 19. } else { 25. },
            pause_color,
            if toggle_hot {
                0.38
            } else if timer || paused {
                0.25
            } else {
                0.18
            },
        );
        self.c.dot(
            stop_x,
            46.,
            25.,
            stop_color,
            if stop_hot {
                0.38
            } else if timer {
                0.18
            } else {
                0.25
            },
        );
        self.play_button(pause_x, 46., !paused, pause_color, 16.);
        if timer {
            for side in [-1., 1.] {
                self.c.line(
                    stop_x - 6.,
                    46. - side * 6.,
                    stop_x + 6.,
                    46. + side * 6.,
                    2.4,
                    WHITE,
                    1.,
                );
            }
        } else {
            self.c
                .rounded(rect(stop_x - 8., 38., 16., 16.), 4., RED, 1.);
        }
    }
    fn record_setup(&mut self) {
        let status = &self.a.obs;
        if let Some((caption, title)) = record_hint(status.link) {
            let x = self.w * 0.5;
            self.c.label(
                x,
                31.,
                caption,
                12.,
                Face::Regular,
                SECOND,
                self.w - 52.,
                0.5,
            );
            self.c.center(x, 53., title, 21., WHITE, self.w - 52.);
            return;
        }
        if status.scene.is_empty() {
            self.c.sub(26., 31., "OBS", 12., SECOND, 148.);
        } else {
            self.c.sub(
                26.,
                31.,
                &format!("OBS · Сцена «{}»", status.scene),
                12.,
                SECOND,
                148.,
            );
        }
        let title = if status.busy {
            "Запускается…"
        } else {
            "Не пишет"
        };
        self.c.text(26., 53., title, 21., WHITE, 148.);
        let b = rect(self.w - 138., 26., 118., 40.);
        let hot = !status.busy && self.hit(b, Obs(obs::Command::Start));
        let alpha = self.c.alpha;
        if status.busy {
            self.c.alpha *= 0.5;
        }
        let color = if hot {
            mix(RED, if self.input.pressed { 0 } else { WHITE }, 0.16)
        } else {
            RED
        };
        self.c.rounded(b, 20., color, 1.);
        let width = self.c.measure("Записать", 13.5, Face::Bold);
        let x = b.cx() - (width + 18.) * 0.5;
        self.c.dot(x + 5., b.cy(), 5., 0, 1.);
        self.c.text(x + 18., b.cy(), "Записать", 13.5, 0, width);
        self.c.alpha = alpha;
    }
    fn artist(&mut self, x: f32, y: f32, max: f32) {
        let m = &self.a.media;
        let artist = if m.artist.trim().is_empty() {
            "Неизвестный исполнитель"
        } else {
            &m.artist
        };
        if self.a.show_source && !m.source_name.is_empty() {
            self.c.sub(
                x,
                y,
                &format!("{} · {artist}", m.source_name),
                13.,
                SECOND,
                max,
            );
        } else {
            self.c.sub(x, y, artist, 13., SECOND, max);
        }
    }
    fn play_button(&mut self, x: f32, y: f32, playing: bool, color: u32, size: f32) {
        let a = self.a;
        let swap = self.m.play_swap.get_or_insert((playing, f64::NEG_INFINITY));
        if swap.0 != playing {
            *swap = (playing, a.now);
        }
        let age = if a.reduced_motion {
            1.
        } else {
            (a.now - swap.1) as f32
        };
        let alpha = self.c.alpha;
        if age < 0.15 {
            let t = age / 0.15;
            self.c.alpha = alpha * (1. - t);
            play_icon(self.c, x, y, !playing, color, size * (1. - 0.5 * t * t));
        }
        let t = (age / 0.36).min(1.) - 1.;
        self.c.alpha = alpha * (age / 0.2).min(1.);
        play_icon(
            self.c,
            x,
            y,
            playing,
            color,
            size * (1. + 0.5 * t * t * (1.6 * t + 0.6)),
        );
        self.c.alpha = alpha;
        self.m.active |= age < 0.36;
    }
    fn expanded(&mut self) {
        let a = self.a;
        self.m.active |= self.m.backdrop.draw(
            self.c,
            a,
            self.w,
            self.h,
            &self.m.media.eq.background_levels,
            &self.m.media.eq.levels,
            self.input.dt,
        );
        self.c.text(98., 40., a.media.name(), 16., WHITE, 208.);
        self.artist(98., 62., 208.);
        let reveal = ((self.h - 176.) / 74. * 2. - 1.).clamp(0., 1.);
        if reveal > 0. {
            let alpha = self.c.alpha;
            self.c.alpha *= reveal;
            if !a.lines.is_empty() {
                self.hit(rect(20., 92., 340., 70.), Open(View::Karaoke));
                self.lyric_rows(false);
            } else if self.m.lyric_room && a.lyrics_pending {
                self.shimmer();
            }
            self.c.alpha = alpha;
        }
        self.seek(self.h - 69.);
        let y = self.h - 34.;
        for (n, step) in [-1, 0, 1].into_iter().enumerate() {
            let x = self.w * 0.5 + (n as f32 - 1.) * 64.;
            let b = rect(x - 22., y - 19., 44., 38.);
            let cmd = if step == 0 {
                Transport::Toggle
            } else {
                Transport::Skip(step)
            };
            if self.hit(b, Player(cmd)) {
                self.c.rounded(b, 18., WHITE, 0.11);
            }
            if step == 0 {
                self.play_button(x, y, a.media.playing, WHITE, 20.);
            } else {
                let progress = if a.reduced_motion || a.direction != step {
                    1.
                } else {
                    ((a.now - a.skip_at) / 0.42).clamp(0., 1.) as f32
                };
                self.m.active |= progress < 1.;
                let turn = 1. - (1. - progress).powi(3);
                for (center, size) in [
                    (-10.5 + 5. * turn, turn),
                    (-5.5 + 11. * turn, 1.),
                    (10.5 - 5. * (1. - turn), 1. - turn),
                ] {
                    if size < 0.02 {
                        continue;
                    }
                    let alpha = self.c.alpha;
                    self.c.alpha *= (size * 2.).min(1.);
                    triangle(
                        self.c,
                        x + center * step as f32,
                        y,
                        14. * step as f32 * size,
                        WHITE,
                    );
                    self.c.alpha = alpha;
                }
            }
        }
        if a.volume_until > a.now {
            let ch = a.audio.channel(a.volume_id).unwrap_or(&a.audio.master);
            let color = if a.volume_id == 0 { DIM } else { self.c.accent };
            let alpha = self.c.alpha;
            if !a.reduced_motion {
                let left = (a.volume_until - a.now) as f32;
                self.c.alpha *= ((1.9 - left) / 0.12).min(left / 0.4).clamp(0., 1.);
                self.m.active = true;
            }
            self.c.icon(
                31.,
                y,
                if a.volume_id != 0 {
                    '\u{e8d6}'
                } else {
                    volume_icon(ch.level, ch.muted)
                },
                14.,
                color,
            );
            let label = if ch.muted {
                "выкл".into()
            } else {
                format!("{}%", (ch.level * 100.).round())
            };
            self.m.active |= self
                .m
                .digits
                .volume
                .draw(self.c, a.now, 43., y, &label, 11., color, 51., 0.);
            self.c.alpha = alpha;
        }
        if let Some(device) = &a.headset {
            let color = if device.charge <= 20 { RED } else { DIM };
            self.c
                .icon(self.w - 59., y, headset_icon(device.kind), 14., color);
            self.m.active |= self.m.digits.headset.draw(
                self.c,
                a.now,
                self.w - 20.,
                y,
                &format!("{}%", device.charge),
                11.,
                color,
                32.,
                1.,
            );
        }
    }
    fn seek(&mut self, y: f32) {
        let a = self.a;
        let track = rect(60., y - 10., self.w - 120., 20.);
        let known = a.media.duration >= 1.;
        let hover = a.media.seekable && self.hit(track, Slide(Slider::Seek));
        let drag = self.input.drag_seek;
        let pointer = self
            .input
            .pointer
            .filter(|_| hover || drag.is_some())
            .map(|(x, _)| x.clamp(track.x, track.x + track.w));
        let seek = &mut self.m.seek;
        if seek.track != Some(a.cover_switch) {
            seek.held = None;
            seek.track = Some(a.cover_switch);
            seek.fill = Spring::default();
            seek.thickness = Spring::at(6.);
        }
        let played = a.media.progress(a.now);
        let fraction = seek.fraction(played, a.now, drag);
        let thickness = if drag.is_some() { 12. } else { 6. };
        let width = track.w * fraction;
        if let Some(dt) = self.input.dt {
            let (k, d) = if drag.is_some() {
                (900., 60.)
            } else {
                (170., 26.)
            };
            self.m.active |= seek.fill.step(width, dt, k, d)
                | seek.thickness.step(thickness, dt, 420., 26.)
                | seek.held.is_some();
        } else {
            seek.fill = Spring::at(width);
            seek.thickness = Spring::at(thickness);
        }
        let elapsed = a.media.duration * fraction as f64;
        let tone = if drag.is_some() { WHITE } else { SECOND };
        if known || a.media.seekable || a.position() > 0. {
            let at = if known { elapsed } else { a.position() };
            self.m.active |= self.m.digits.elapsed.draw(
                self.c,
                a.now,
                18.,
                y - 0.5,
                &time(at),
                11.,
                tone,
                42.,
                0.,
            );
        } else {
            self.c.text(18., y - 0.5, "–:––", 11., tone, 42.);
        }
        if known {
            self.m.active |= self.m.digits.remaining.draw(
                self.c,
                a.now,
                self.w - 17.,
                y - 0.5,
                &format!("-{}", time(a.media.duration - elapsed)),
                11.,
                tone,
                43.,
                1.,
            );
        } else {
            self.c.right(self.w - 17., y - 0.5, "–:––", 11., tone, 43.);
        }
        self.m.active |= seek.bar.draw(
            self.c,
            a,
            track,
            (seek.fill.value / track.w).clamp(0., 1.),
            seek.thickness.value.max(2.),
            pointer,
            self.input.dt,
        );
    }
    fn shimmer(&mut self) {
        let phase = (self.a.now % 2.1 / 1.5).min(1.) as f32;
        let center = if self.a.reduced_motion {
            125.
        } else {
            -108. + 335. * (1. - (phase * std::f32::consts::PI).cos())
        };
        let tint = mix(self.c.accent, WHITE, 0.55);
        for (i, (width, opacity)) in [(197., 0.55), (286., 1.), (143., 0.55)]
            .into_iter()
            .enumerate()
        {
            let y = 100. + i as f32 * 22.;
            self.c
                .rounded(rect(20., y, width, 10.), 5., WHITE, 0.1 * opacity);
            for n in 0..17 {
                let x = center + (n as f32 - 8.) * 10. - i as f32 * 7.7;
                let l = x.max(20.);
                let right = (x + 10.).min(20. + width);
                if right > l {
                    self.c.rounded(
                        rect(l, y, right - l, 10.),
                        1.,
                        tint,
                        opacity * 0.7 * (1. - ((n as f32 - 8.) / 8.).abs()),
                    );
                }
            }
        }
        self.m.active |= !self.a.reduced_motion;
    }
    fn sung(&mut self, x: f32, y: f32, text: &str, size: f32, progress: f32, karaoke: bool) {
        let a = self.a;
        let active = progress >= 0.;
        let effects = !a.reduced_motion && a.cfg.on(Flag::LyricEffects);
        if text == "• • •" || (!karaoke && !text.chars().any(char::is_alphanumeric)) {
            let spent = if active && effects { 0.3 } else { 1. };
            let left = (1. - progress) * 3.;
            let swell = 1.
                + 0.12 * (1. - spent) * (1. - (a.now as f32 * std::f32::consts::TAU / 1.8).cos());
            for i in 0..3 {
                self.c.dot(
                    x + 4. + 11. * i as f32,
                    y,
                    3. * swell,
                    WHITE,
                    spent + (1. - spent) * ((left - i as f32) / 0.3).clamp(0., 1.),
                );
            }
            return;
        }
        let part = !karaoke
            && a.cfg.on(Flag::LyricParting)
            && a.cfg.mode != Mode::Game
            && !a.reduced_motion
            && self.input.pointer.is_some_and(|p| (p.1 - y).abs() < 40.);
        if !part && (!active || !effects) {
            self.c.text(x, y, text, size, WHITE, self.w - x - 19.);
            return;
        }
        let mut dx = 0.;
        let alpha = self.c.alpha;
        for letter in text.graphemes(true) {
            let w = self.c.measure(letter, size, Face::Bold);
            let center = x + dx + w * 0.5;
            let (shift, lift) = if part && let Some((mx, my)) = self.input.pointer {
                compact::parting(center - mx, y - my)
            } else {
                (0., 0.)
            };
            if active && effects {
                let fade = if karaoke { 0.36 } else { 0.4 };
                self.c.alpha =
                    alpha * (1. - fade + fade * ((progress - dx - w * 0.5) / 26.).clamp(0., 1.));
            }
            self.c
                .text(x + dx + shift, y + lift, letter, size, WHITE, w + 2.);
            dx += w;
        }
        self.c.alpha = alpha;
    }
    fn karaoke(&mut self) {
        self.header("КАРАОКЕ");
        let a = self.a;
        self.c
            .text(24., 51., a.media.name(), 13., DIM, self.w - 48.);
        if a.lines.is_empty() {
            self.c.center(
                self.w / 2.,
                self.h / 2.,
                if a.lyrics_pending {
                    "Ищу текст…"
                } else {
                    "Нет синхронного текста"
                },
                14.,
                DIM,
                self.w - 48.,
            );
            return;
        }
        let hint = if a.karaoke_resume > a.now {
            "Вернуться к текущей строке"
        } else if !a.media.seekable || a.media.duration <= 0. {
            "Перемотка недоступна"
        } else {
            "Нажмите на строку для перехода"
        };
        let b = rect(15., self.h - 46., self.w - 30., 32.);
        let hot = self.hit(b, FollowLyrics);
        self.c.center(
            b.cx(),
            b.cy(),
            hint,
            12.,
            if hot { WHITE } else { DIM },
            b.w,
        );
        self.lyric_rows(true);
    }
    fn lyric_rows(&mut self, karaoke: bool) {
        let a = self.a;
        let (top, room, width, step, size, x) = if karaoke {
            (66., self.h - 112., self.w - 48., 24., 19., 24.)
        } else {
            (92., 70., 340., 18., 14., 20.)
        };
        let bottom = top + room;
        let index = a.line();
        let active = index.unwrap_or(0);
        let fresh = self.assets.karaoke.as_ref().is_none_or(|layout| {
            layout.source != a.lines
                || layout.width != width
                || layout.karaoke != karaoke
                || (layout.scale - self.c.scale).abs() > 0.15
        });
        if fresh {
            self.assets.karaoke = Some(Arc::new(Layout::new(self.c, &a.lines, width, karaoke)));
        }
        let layout = self.assets.karaoke.as_ref().unwrap().clone();
        let rows = &layout.rows;
        let center = rows[active].top + rows[active].height / 2.;
        let limit = (layout.height - room).max(0.);
        let anchor = if karaoke {
            (center - room / 2.).clamp(0., limit)
        } else {
            center - room / 2.
        };
        if karaoke {
            self.assets.scroll_range = (-anchor, limit - anchor);
        }
        let manual = karaoke && a.karaoke_resume > a.now;
        let target = if manual {
            a.karaoke_offset.clamp(0., limit)
        } else {
            anchor
        };
        let dt = self.input.dt.unwrap_or_default();
        let wave = &mut self.m.wave;
        let scroll = &mut self.m.scroll;
        if fresh || self.input.dt.is_none() || !a.cfg.on(Flag::LyricEffects) {
            *scroll = Spring::at(target);
            wave.offsets.clear();
        } else if manual || (scroll.value - target).abs() >= room / 2. {
            wave.offsets.clear();
        } else if wave.current != index {
            let up = target > scroll.value;
            wave.offsets.clear();
            let visible =
                rows.partition_point(|row| row.top + row.height < scroll.value.min(target));
            for (i, row) in rows.iter().enumerate().skip(visible) {
                if row.top > scroll.value.max(target) + room {
                    break;
                }
                let delta = i as i32 - active as i32;
                let delay = (1 + if up { delta } else { -delta }).clamp(0, 5) as f32 * 0.04;
                if delay > 0. {
                    wave.offsets.push((i, *scroll, delay));
                }
            }
        }
        wave.current = index;
        self.m.active |= scroll.step(target, dt, 170., 22.);
        let offset = if karaoke {
            scroll.value.clamp(0., limit)
        } else {
            scroll.value
        };
        wave.offsets.retain_mut(|(_, spring, wait)| {
            let used = wait.min(dt);
            *wait -= used;
            *wait > 0. || spring.step(target, dt - used, 170., 22.)
        });
        self.m.active |= !wave.offsets.is_empty();
        let lower = wave
            .offsets
            .iter()
            .fold(offset, |y, (_, s, _)| y.min(s.value));
        let upper = wave
            .offsets
            .iter()
            .fold(offset, |y, (_, s, _)| y.max(s.value));
        let first = rows.partition_point(|row| row.top + row.height < lower);
        self.c.clip = Some(rect(x - 4., top, width + 8., room));
        self.c.fade = if karaoke { (0., 0.) } else { (0., 14.) };
        let alpha = self.c.alpha;
        for (i, row) in rows.iter().enumerate().skip(first) {
            if row.top > upper + room {
                break;
            }
            let pos = self
                .m
                .wave
                .offsets
                .iter()
                .find(|(k, _, _)| *k == i)
                .map_or(offset, |(_, s, _)| s.value);
            let y = top + row.top - pos;
            if y + row.height <= top || y >= bottom {
                continue;
            }
            let current = Some(i) == index;
            self.c.alpha = alpha;
            if karaoke && a.media.seekable && a.media.duration > 0. {
                let b = rect(
                    10.,
                    y.max(top),
                    self.w - 20.,
                    (y + row.height).min(bottom) - y.max(top),
                );
                if b.h > 0. && self.hit(b, Player(Transport::Seek(a.lines[i].at))) {
                    self.c.rounded(b, 9., WHITE, 0.1);
                }
            }
            let line = &a.lines[i];
            let mut progress = if !current {
                0.
            } else if karaoke || !line.text.chars().any(char::is_alphanumeric) {
                let end = a.lines.get(i + 1).map_or(a.media.duration, |l| l.at);
                ((a.lyric_time() - line.at) / (end - line.at).max(0.3)).clamp(0., 1.) as f32
            } else {
                lyrics::fill(&a.lines, i, a.lyric_time(), a.media.duration)
            } * row.span;
            let mut size = size;
            if !current {
                self.c.alpha *= if karaoke { 0.48 } else { 0.4 };
                if a.cfg.on(Flag::LyricEffects) {
                    size *= 0.94;
                }
            }
            for (j, (s, span)) in row.parts.iter().enumerate() {
                let yy = y + if karaoke { 19. } else { 11. } + j as f32 * step;
                if yy >= top - 6. && yy <= bottom + 6. {
                    let value = if !current {
                        -1.
                    } else if s == "• • •" || !karaoke && !s.chars().any(char::is_alphanumeric)
                    {
                        progress / row.span
                    } else {
                        progress.max(0.)
                    };
                    if karaoke {
                        let before = if offset > 0. {
                            (yy - top) / offset.min(44.)
                        } else {
                            1.
                        };
                        let after = if offset < limit {
                            (bottom - yy) / (limit - offset).min(44.)
                        } else {
                            1.
                        };
                        self.c.alpha = alpha
                            * before.min(after).clamp(0., 1.)
                            * if current { 1. } else { 0.48 };
                    }
                    self.sung(x, yy, s, size, value, karaoke);
                }
                progress -= span;
            }
        }
        self.c.alpha = alpha;
        self.c.clip = None;
        self.c.fade = (0., 0.);
    }
}

#[cfg(test)]
mod tests {
    use super::Seek;
    #[cfg(windows)]
    #[test]
    fn player_trims_the_second_line_without_leaving_a_space_before_the_ellipsis() {
        use super::*;
        let mut fonts = Fonts::system().unwrap();
        let mut c = Canvas::new(&mut fonts, 320., 180., 1.25);
        let width = c.measure("музыка и", 14., Face::Bold) + 0.1;
        let source = [lyrics::Line {
            at: 0.,
            text: "песня\nмузыка и\nснова".into(),
        }];
        let layout = Layout::new(&mut c, &source, width, false);
        let parts = &layout.rows[0].parts;
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].0, "песня");
        let second = &parts[1].0;
        assert!(second.ends_with('…') && !second.ends_with(" …"));
        assert!(c.measure(second, 14., Face::Bold) <= width);
    }
    #[test]
    fn seek_stays_put_while_player_catches_up_but_not_after_timeout() {
        let mut seek = Seek::default();
        seek.hold(0.8, 5.);
        assert_eq!(seek.fraction(0.2, 5.2, None), 0.8);
        assert_eq!(seek.fraction(0.79, 5.5, None), 0.79);
        assert_eq!(seek.fraction(0.4, 5.6, None), 0.4);
        seek.hold(0.15, 6.);
        assert_eq!(seek.fraction(0.68, 7., None), 0.68);
        seek.hold(0.5, 8.);
        assert_eq!(seek.fraction(0.3, 8.1, Some(0.9)), 0.9);
        assert_eq!(seek.fraction(0.31, 8.2, None), 0.31);
    }
}
