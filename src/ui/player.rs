use super::*;
use crate::{
    app::{Action::*, Slider, Transport, time, timer_time},
    lyrics, obs,
};
use tiny_skia::PathBuilder;
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn bubble(c: &mut Canvas<'_>, a: &App, b: Rect, v: View) {
    match v {
        View::TimerBig => {
            c.arc(b.x + 18., 17., 7.5, a.timer.share(a.now), 2.4, ORANGE);
            c.center(
                b.x + 49.,
                16.5,
                &timer_time(a.timer.left(a.now)),
                13.2,
                ORANGE,
                49.,
            );
        }
        View::RecordBig => {
            let color = if a.obs.paused { ORANGE } else { RED };
            c.dot(b.x + 16., 17., 4., color, 1.);
            c.center(b.x + 47., 16.5, &time(a.recording_time()), 12.2, color, 56.);
        }
        _ => {
            c.icon(b.x + 16., 17., '\u{e8b7}', 13., WHITE);
            c.center(
                b.x + 36.,
                16.5,
                &a.cfg.shelf.len().to_string(),
                13.,
                WHITE,
                28.,
            );
        }
    }
}

pub(super) fn ears(c: &mut Canvas<'_>, a: &App, w: f32, m: &Motion) {
    let music = a.view() == View::Media;
    let x = if music { w - 26. } else { w * 0.5 };
    let t = if a.reduced_motion { 0. } else { a.now as f32 };
    for side in [-1., 1.] {
        let wiggle = if (t / 4.7).fract() < 0.09 {
            (t * 27.).sin() * 2.5
        } else {
            0.
        };
        let center = x + side * if music { 13. } else { 24. };
        let left = center - side * 9.;
        let top = -(a.cfg.gap.min(15) as f32) + 0.8 + 2.5 * m.nod;
        let mut p = PathBuilder::new();
        p.move_to(left, 5.);
        p.cubic_to(
            left,
            0.,
            center + side * 5. + wiggle,
            top - 3.,
            center + side * 6. + wiggle,
            top,
        );
        p.cubic_to(
            center + side * 8.,
            top + 2.,
            center + side * 8.,
            9.,
            center + side * 6.,
            12.,
        );
        p.line_to(left, 11.);
        p.close();
        c.path(p, 0, 1., 0.);
        c.line(
            center - side * 1.5,
            2.,
            center + side * 3.,
            top + 3.,
            1.6,
            0xe395a2,
            0.67,
        );
    }
}
fn cat(c: &mut Canvas<'_>, a: &App, m: &Motion, x: f32, y: f32, gaze: f32, small: bool) {
    let t = if a.reduced_motion { 0. } else { a.now as f32 };
    let paused = !a.media.playing && a.media.available();
    let sleep = paused && a.now - a.last_played >= 25.;
    let blink = (t % 4.95) > 4.78;
    let y = y + m.nod * 3. + (t * 1.65).sin() * 0.45;
    let x = x + m.sway * 1.85;
    let k = if small { 0.72 } else { 1. };
    for side in [-1., 1.] {
        let eye = x + side * 9. * k;
        if sleep || blink {
            c.line(
                eye - 2.7 * k,
                y - 1.,
                eye + 2.7 * k,
                y - 1.,
                1.5,
                WHITE,
                0.94,
            );
        } else {
            let h =
                (6.5 + if a.media.playing {
                    a.levels[if side < 0. { 1 } else { 3 }] * 6.
                } else {
                    0.
                }) * k;
            c.rounded(
                rect(eye - 2. * k + gaze * 2., y - h / 2. - 1., 4. * k, h),
                2. * k,
                if a.media.playing { a.accent() } else { WHITE },
                1.,
            );
        }
        let mut mouth = PathBuilder::new();
        mouth.move_to(x, y + 2.);
        mouth.quad_to(x + side * 2. * k, y + 6. * k, x + side * 4. * k, y + 2.);
        c.path(mouth, WHITE, 0.9, 1.35 * k);
        for i in [-1., 1.] {
            c.line(
                x + side * 14. * k,
                y + 2. * k + i * 1.6 * k,
                x + side * 19. * k,
                y + 2. * k + i * 3. * k,
                1.,
                SECOND,
                0.6,
            );
        }
    }
    c.dot(x, y + 1., 1.4 * k, 0xffa8ab, 1.);
    if !small && paused && (23.65..25.).contains(&(a.now - a.last_played)) {
        c.dot(x, y + 5., 3., 0xe1969e, 1.);
    }
}
fn volume_icon(level: f32, muted: bool) -> char {
    if muted || level <= 0.001 {
        '\u{e74f}'
    } else if level < 0.34 {
        '\u{e993}'
    } else if level < 0.67 {
        '\u{e994}'
    } else {
        '\u{e995}'
    }
}
fn battery(c: &mut Canvas<'_>, x: f32, y: f32, q: u8, plugged: bool) {
    let color = if q <= 15 && !plugged { RED } else { GREEN };
    c.rounded(rect(x, y - 6., 25., 12.), 3., color, 0.3);
    c.rounded(
        rect(x + 1., y - 5., 23. * q as f32 / 100., 10.),
        2.,
        color,
        1.,
    );
    c.line(x + 27., y - 1.8, x + 27., y + 1.8, 1.7, color, 0.8);
    if plugged {
        c.icon(x + 12., y, '\u{e945}', 10., 0);
    }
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
    rows: Vec<(f32, f32, Vec<String>)>,
    height: f32,
}
impl Layout {
    fn new(c: &mut Canvas<'_>, source: &[lyrics::Line], width: f32) -> Self {
        let mut height = 0.;
        let mut rows = Vec::with_capacity(source.len());
        for line in source {
            let lines = wrapped(c, &line.text, 17.5, width);
            let h = lines.len() as f32 * 24. + 12.;
            rows.push((height, h, lines));
            height += h;
        }
        Self {
            scale: c.scale,
            width,
            source: source.to_vec(),
            rows,
            height,
        }
    }
}

fn wrapped(c: &mut Canvas<'_>, s: &str, size: f32, width: f32) -> Vec<String> {
    if s.is_empty() {
        return vec!["• • •".into()];
    }
    let mut rows = vec![];
    let mut row = String::new();
    let mut used = 0.;
    for word in s.split_word_bounds() {
        let w = c.measure(word, size, Face::Bold);
        if used + w > width && !row.is_empty() {
            rows.push(row.trim().to_owned());
            row.clear();
            used = 0.;
        }
        if word.trim().is_empty() && row.is_empty() {
            continue;
        }
        if w > width {
            for ch in word.graphemes(true) {
                let advance = c.measure(ch, size, Face::Bold);
                if used + advance > width && !row.is_empty() {
                    rows.push(std::mem::take(&mut row));
                    used = 0.;
                }
                used += advance;
                row.push_str(ch);
            }
        } else {
            row.push_str(word);
            used += w;
        }
    }
    if !row.is_empty() {
        rows.push(row.trim().to_owned());
    }
    rows
}

impl Ui<'_, '_> {
    pub(super) fn player(&mut self, v: View) {
        let a = self.a;
        let (cx, cy) = (self.w * 0.5, self.h * 0.5);
        let audio = &a.audio.master;
        let bass = a.cfg.on(Flag::Bass) && a.cfg.mode != Mode::Game;
        let gaze = self
            .input
            .pointer
            .map_or(0., |p| (p.0 / cx - 1.).clamp(-1., 1.));
        match v {
            View::Idle => {
                let hovered = self.input.pointer.is_some() || self.input.pull > 0.;
                if !bass || hovered {
                    self.c.center(
                        if bass { cx - 19. } else { cx },
                        cy - 0.5,
                        &a.clock,
                        13.5,
                        WHITE,
                        72.,
                    );
                }
                if bass {
                    cat(
                        self.c,
                        a,
                        self.m,
                        if hovered { cx + 28. } else { cx },
                        cy,
                        gaze,
                        hovered,
                    );
                }
            }
            View::Media => {
                self.cover(rect(7., 6., 22., 22.), 6.);
                let label = compact_text(a);
                let max = self.w - 79.;
                let width = self.c.measure(label, 12.5, Face::Bold);
                if width > max && !a.reduced_motion {
                    let elapsed = a.line().map_or(a.now, |i| a.position() - a.lines[i].at);
                    let off = ((elapsed as f32 - 0.6) * 36.).clamp(0., width - max);
                    self.c.clip = Some(rect(35., 1., max, 32.));
                    self.c.text(35. - off, 16., label, 12.5, WHITE, width + 1.);
                    self.c.clip = None;
                } else {
                    self.c.center(cx - 2., 16., label, 12.5, WHITE, max);
                }
                if a.show_activities() && !a.activities.is_empty() {
                    let t = &a.activities[0];
                    self.c.arc(
                        self.w - 24.,
                        17.,
                        8.,
                        t.percent.map_or(0.3, |p| p as f32 / 100.),
                        2.2,
                        BLUE,
                    );
                    self.hit(rect(self.w - 40., 0., 40., 34.), Open(View::Activities));
                } else if bass {
                    cat(self.c, a, self.m, self.w - 25., 17., gaze, true);
                } else {
                    self.equalizer(self.w - 24., 17., 22., 16.);
                }
            }
            View::Activity => {
                if let Some(t) = a.activities.first() {
                    if let Some(progress) = t.percent {
                        self.c.arc(19., 17., 8., progress as f32 / 100., 2.3, BLUE);
                    } else {
                        self.c.ring(
                            19.,
                            17.,
                            8.,
                            if t.waiting { 0. } else { a.now as f32 * 0.4 },
                            0.68,
                            2.,
                            BLUE,
                            1.,
                        );
                    }
                    self.c.text(36., 16.5, &t.name, 13., WHITE, 123.);
                    self.c.right(self.w - 15., 16.5, &t.amount, 12.5, BLUE, 71.);
                }
            }
            View::Timer | View::Record => {
                let timer = v == View::Timer;
                let paused = if timer {
                    !a.timer.running()
                } else {
                    a.obs.paused
                };
                let col = if timer || paused { ORANGE } else { RED };
                if timer {
                    self.c.arc(23., 17., 8., a.timer.share(a.now), 2.4, col);
                } else {
                    self.c
                        .dot(24., 17., 5., col, 0.8 + 0.2 * (a.now as f32 * 5.).cos());
                }
                if paused {
                    play_icon(self.c, 23., 17., true, col, 8.);
                }
                let s = if timer {
                    timer_time(a.timer.left(a.now))
                } else {
                    time(a.recording_time())
                };
                self.c.center(
                    78.,
                    16.5,
                    &s,
                    14.,
                    if paused { mix(col, 0, 0.3) } else { col },
                    89.,
                );
            }
            View::Volume => {
                self.c
                    .icon(22., 17., volume_icon(audio.level, audio.muted), 15., WHITE);
                self.c.rounded(rect(42., 14.5, 162., 5.), 2.5, 0x343438, 1.);
                self.c
                    .rounded(rect(42., 14.5, 162. * audio.level, 5.), 2.5, WHITE, 1.);
                let label = if audio.muted {
                    "выкл".into()
                } else {
                    format!("{}", (audio.level * 100.).round())
                };
                self.c.center(226., 16.5, &label, 12.5, WHITE, 40.);
            }
            View::Charge => {
                let (q, plug) = a.battery.unwrap_or((0, false));
                battery(self.c, 14., 17., q, plug);
                self.c.text(
                    53.,
                    16.5,
                    if plug {
                        "Зарядка"
                    } else {
                        "От батареи"
                    },
                    13.,
                    WHITE,
                    110.,
                );
                self.c
                    .right(self.w - 16., 16.5, &format!("{q}%"), 14., GREEN, 57.);
            }
            View::Focus => {
                self.c.icon(22., 17., '\u{e708}', 15., VIOLET);
                self.c.text(42., 16.5, "Не беспокоить", 13., WHITE, 128.);
                self.c.right(
                    self.w - 16.,
                    16.5,
                    if a.focus { "Вкл." } else { "Выкл." },
                    13.,
                    VIOLET,
                    60.,
                );
            }
            View::Headset => {
                if let Some(device) = &a.headset {
                    let t = self.m.age;
                    let phase = if a.reduced_motion {
                        71.
                    } else if t < 0.9 {
                        1. + 70. * (1. - (1. - t / 0.9).powi(3))
                    } else {
                        71. + 5.5 * ((t - 0.9) * 2.5).sin()
                    };
                    if let Some(sheet) = self.assets.sheet(device.kind) {
                        let b = rect(12., 6. + (t * 3.).sin(), 52., 52.);
                        self.c.picture(sheet, b, 0., Some(phase as usize), 1.);
                        self.c
                            .picture(sheet, b, 0., Some(phase as usize + 1), phase.fract());
                    }
                    self.c.text(74., 21., &device.name, 14., WHITE, 224.);
                    let q = device.charge;
                    battery(self.c, 75., 43., q, false);
                    self.c.text(
                        111.,
                        42.,
                        &format!("{q}%"),
                        13.,
                        if q > 20 { GREEN } else { RED },
                        60.,
                    );
                    self.c.sub(
                        166.,
                        42.,
                        if q <= 20 {
                            "Низкий заряд"
                        } else {
                            "Подключено"
                        },
                        12.,
                        DIM,
                        132.,
                    );
                }
            }
            View::Toast => {
                self.cover(rect(12., 12., 44., 44.), 10.);
                self.c.text(68., 23., &a.media.title, 14., WHITE, 207.);
                self.c.sub(68., 43., &a.media.artist, 13., SECOND, 207.);
                self.equalizer(304., 34., 28., 21.);
            }
            View::Notice => {
                let flash = if a.ringing() && !a.reduced_motion {
                    (a.now as f32 * 24.).sin() * 2.
                } else {
                    0.
                };
                self.c.icon(
                    35. + flash,
                    32.,
                    a.notice.icon,
                    24.,
                    if a.ringing() { ORANGE } else { BLUE },
                );
                self.c.text(61., 21., &a.notice.title, 14., WHITE, 238.);
                self.c.sub(61., 42., &a.notice.detail, 12.5, SECOND, 238.);
                self.hit(rect(0., 0., self.w, self.h), Notice);
            }
            View::Loading => {
                let (done, total) = match a.update {
                    crate::update::Stage::Downloading(n, t) => (n, t.max(1)),
                    _ => (0, 1),
                };
                self.c
                    .arc(20., 17., 8., done as f32 / total as f32, 2.2, BLUE);
                self.c.center(
                    70.,
                    16.,
                    &format!("{}%", done.saturating_mul(100) / total),
                    13.,
                    WHITE,
                    65.,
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
        self.c.text(25., 48., &a.clock, 45., WHITE, 181.);
        self.c.sub(27., 89., &a.date, 13.7, SECOND, 184.);
        let mut info = Vec::new();
        if let Some(weather) = &a.forecast
            && a.cfg.on(Flag::Weather)
        {
            info.push((
                None,
                format!("{}°", weather.now.degrees),
                Open(View::Weather),
            ));
        }
        info.push((
            Some(volume_icon(a.audio.master.level, a.audio.master.muted)),
            format!("{}%", (a.audio.master.level * 100.).round()),
            Open(View::Mixer),
        ));
        if let Some(d) = &a.headset {
            info.push((
                Some('\u{e7f6}'),
                format!("{}%", d.charge),
                Open(View::Mixer),
            ));
        } else if let Some((p, _)) = a.battery {
            info.push((Some('\u{e850}'), format!("{p}%"), Open(View::Menu)));
        }
        let n = info.len() as f32;
        for (i, (icon, value, action)) in info.into_iter().enumerate() {
            let y = 62. + (i as f32 - 0.5 * (n - 1.)) * 27.;
            let b = rect(223., y - 13., 82., 26.);
            if self.hit(b, action) {
                self.c.rounded(b, 9., CHIP, 1.);
            }
            if let Some(ch) = icon {
                self.c.icon(242., y, ch, 14., DIM);
            } else if let Some(f) = &a.forecast {
                panels::sky(self.c, 242., y, f.now, 15.);
            }
            self.c.right(296., y - 0.4, &value, 13.5, WHITE, 44.);
        }
        if a.focus {
            self.c.icon(195., 89., '\u{e708}', 12., VIOLET);
        }
    }
    fn controls(&mut self, timer: bool) {
        let a = self.a;
        let paused = if timer {
            !a.timer.running()
        } else {
            a.obs.paused
        };
        let color = if timer || paused { ORANGE } else { RED };
        let label = if timer {
            "Таймер"
        } else if paused {
            "OBS · Пауза"
        } else {
            "OBS · Запись"
        };
        let txt = if timer {
            timer_time(a.timer.left(a.now))
        } else {
            time(a.recording_time())
        };
        let x = if timer { 27. } else { 21. };
        self.c
            .text(x, if timer { 22. } else { 19. }, label, 12., color, 175.);
        self.c.text(
            x,
            if timer { 53. } else { 43. },
            &txt,
            if timer { 38. } else { 28. },
            WHITE,
            170.,
        );
        if !timer {
            let size = if a.obs.bytes > 0 {
                crate::activity::bytes(a.obs.bytes)
            } else {
                String::new()
            };
            self.c
                .sub(x, 69., &format!("{}  {size}", a.obs.scene), 11.5, DIM, 173.);
        }
        let (p, s) = if timer {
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
        let pause = self.w - 104.;
        if timer {
            self.c.arc(pause, 46., 24., a.timer.share(a.now), 3., color);
        }
        for (i, cmd) in [p, s].into_iter().enumerate() {
            let cx = pause + i as f32 * 55.;
            let hot = self.hit(rect(cx - 25., 21., 50., 50.), cmd);
            let bg = if i == 0 {
                if paused || timer { color } else { WHITE }
            } else {
                0x303033
            };
            self.c.dot(
                cx,
                46.,
                if i == 0 && timer { 19. } else { 22. },
                bg,
                if hot { 0.8 } else { 1. },
            );
            if i == 0 {
                play_icon(self.c, cx, 46., !paused, 0, 16.);
            } else if timer {
                self.c.icon(cx, 46., '\u{e711}', 16., WHITE);
            } else {
                self.c.rounded(rect(cx - 7., 39., 14., 14.), 3., RED, 1.);
            }
        }
    }
    fn record_setup(&mut self) {
        let status = &self.a.obs;
        let (title, caption) = match status.link {
            obs::Link::Ready => (
                if status.busy {
                    "Запускается…"
                } else {
                    "Не пишет"
                },
                format!("OBS · Сцена «{}»", status.scene),
            ),
            obs::Link::Disabled => (
                "Включите сервер в OBS",
                "Инструменты → Настройки сервера WebSocket".into(),
            ),
            obs::Link::Refused => (
                "OBS отклонил подключение",
                "Проверьте пароль сервера WebSocket".into(),
            ),
            obs::Link::Closed => ("OBS не запущен", "Остров подключится автоматически".into()),
        };
        if status.link == obs::Link::Ready {
            self.c.sub(23., 32., &caption, 12.5, SECOND, 145.);
            self.c.text(23., 55., title, 20., WHITE, 146.);
            if !status.busy {
                self.button(
                    rect(174., 25., 125., 42.),
                    "●  Записать",
                    RED,
                    0,
                    14.,
                    Obs(obs::Command::Start),
                );
            }
        } else {
            self.c.center(160., 32., title, 18., WHITE, 280.);
            self.c.center(160., 57., &caption, 12., SECOND, 286.);
        }
    }
    fn cover(&mut self, b: Rect, r: f32) {
        let a = self.a;
        let t = if a.reduced_motion {
            1.
        } else {
            ((a.now - a.cover_switch) / 0.35).clamp(0., 1.) as f32
        };
        let dx = (1. - t).powi(3) * a.direction as f32 * b.w * 0.2;
        let b = rect(b.x + dx, b.y, b.w, b.h);
        if let Some(img) = &a.media.cover {
            self.c.picture(img, b, r, None, 0.25 + t * 0.75);
        } else {
            self.c.rounded(b, r, mix(0x202027, a.accent(), 0.28), 1.);
            self.c.icon(b.cx(), b.cy(), '\u{e8d6}', b.w * 0.52, WHITE);
        }
    }
    fn equalizer(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let a = self.a;
        let dots = a.cfg.on(Flag::Dots);
        let n = if dots { 8 } else { 6 };
        let d = w / n as f32;
        for i in 0..n {
            let level = if a.media.playing {
                a.levels[i].clamp(0., 1.)
            } else {
                0.
            };
            let x = x - w * 0.5 + (i as f32 + 0.5) * d;
            if dots {
                let rows = 6;
                for j in 0..rows {
                    let yy = y + h * 0.5 - (j as f32 + 0.5) * h / rows as f32;
                    self.c.dot(
                        x,
                        yy,
                        (h / rows as f32).min(d) * 0.34,
                        a.accent(),
                        if j as f32 <= level * 5. { 1. } else { 0.18 },
                    );
                }
            } else {
                let bh = (h * level).max(d * 0.55);
                self.c.rounded(
                    rect(x - d * 0.29, y - bh * 0.5, d * 0.58, bh),
                    d * 0.29,
                    a.accent(),
                    1.,
                );
            }
        }
    }
    fn backdrop(&mut self) {
        let a = self.a;
        let style = a.cfg.backdrop;
        let t = if a.reduced_motion || a.cfg.mode != Mode::Normal {
            0.
        } else {
            a.now as f32
        };
        if style == 0 {
            for i in (1..=16).rev() {
                let size = i as f32 * 4.2;
                let x = 51. + (t * 0.65).sin() * 6.;
                self.c.rounded(
                    rect(
                        (x - size).max(6.),
                        (51. - size).max(5.),
                        size * 2.,
                        size * 2.,
                    ),
                    size * 0.85,
                    a.accent(),
                    0.012,
                );
            }
        }
        if style & 1 != 0 {
            for i in 0..45 {
                let level = a.levels[i % 8];
                let h = (level * 9. + (i as f32 * 0.2 + t).sin() * 2. + 5.) as usize;
                for j in 0..h {
                    self.c.dot(
                        16. + i as f32 * 7.9,
                        self.h - 28. - j as f32 * 7.,
                        1.35,
                        a.accent(),
                        0.12 * ((j + 1) as f32 / h as f32),
                    );
                }
            }
        }
        if style & 2 != 0 {
            for i in 0..94 {
                let z = (i * 7919 % 457) as f32 / 457.;
                let x = 18. + (i as f32 * 33.27 + t * (z * 5. + 1.)).rem_euclid(self.w - 38.);
                let y = 21. + (i as f32 * 47.9 + t * (z * 3. + 0.5)).rem_euclid(self.h - 44.);
                self.c.dot(
                    x,
                    y,
                    z * 0.86 + 0.2,
                    WHITE,
                    0.16 + 0.14 * (i as f32 + t * 1.5).sin(),
                );
            }
        }
    }
    fn expanded(&mut self) {
        self.backdrop();
        let a = self.a;
        let b = if a.media.playing {
            rect(20., 20., 64., 64.)
        } else {
            rect(25., 25., 54., 54.)
        };
        self.cover(b, 15.);
        self.hit(rect(16., 16., 73., 73.), Player(Transport::Open));
        self.c.text(98., 40., &a.media.title, 16.5, WHITE, 207.);
        self.c.sub(
            98.,
            62.,
            if a.media.artist.is_empty() {
                "Неизвестный исполнитель"
            } else {
                &a.media.artist
            },
            14.,
            SECOND,
            207.,
        );
        self.equalizer(self.w - 42., 52., 38., 26.);
        if !a.lines.is_empty() {
            self.hit(rect(14., 87., self.w - 28., 74.), Open(View::Karaoke));
            let focus = self.m.line.value;
            let base = focus.floor().max(0.) as usize;
            self.c.clip = Some(rect(16., 89., self.w - 32., 72.));
            for i in base.saturating_sub(2)..(base + 4).min(a.lines.len()) {
                let distance = i as f32 - focus;
                let yy = 125. + distance * 22.;
                let active = Some(i) == a.line();
                let text = if a.lines[i].text.is_empty() {
                    "• • •"
                } else {
                    &a.lines[i].text
                };
                let alpha = (1.6 - distance.abs()).clamp(0., 1.);
                if alpha <= 0. {
                    continue;
                }
                let size = if active { 14.5 } else { 13. };
                self.c.alpha *= alpha;
                let w = self.c.measure(text, size, Face::Bold);
                let progress = lyrics::fill(&a.lines, i, a.lyric_time(), a.media.duration);
                let x = 20.
                    - if active {
                        (w - self.w + 42.).max(0.) * progress
                    } else {
                        0.
                    };
                self.sung(x, yy, text, size, if active { progress } else { -1. });
                self.c.alpha /= alpha;
            }
            self.c.clip = None;
        }
        self.seek(self.h - 68.);
        let y = self.h - 31.;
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
                play_icon(self.c, x, y, a.media.playing, WHITE, 20.);
            } else {
                for offset in [-5., 5.] {
                    triangle(self.c, x + offset, y, 14. * step as f32, WHITE);
                }
            }
        }
        if a.volume_until > a.now {
            let ch = a.audio.channel(a.volume_id).unwrap_or(&a.audio.master);
            self.c
                .icon(31., y, volume_icon(ch.level, ch.muted), 12., SECOND);
            self.c.text(
                43.,
                y,
                &format!("{}%", (ch.level * 100.).round()),
                11.5,
                WHITE,
                51.,
            );
        } else if !a.media.source_name.is_empty() {
            let b = rect(16., y - 15., 72., 30.);
            self.hit(b, Player(Transport::Open));
            self.c
                .center(b.cx(), y, &a.media.source_name, 10.5, DIM, b.w);
        }
        if let Some(device) = &a.headset {
            self.c.icon(self.w - 58., y, '\u{e7f6}', 12., DIM);
            self.c.right(
                self.w - 20.,
                y,
                &format!("{}%", device.charge),
                11.5,
                SECOND,
                32.,
            );
        }
    }
    fn seek(&mut self, y: f32) {
        let a = self.a;
        let bar = rect(60., y - 12., self.w - 120., 24.);
        let hover = if a.media.seekable && a.media.duration > 0. {
            self.hit(bar, Slide(Slider::Seek))
        } else {
            false
        };
        let fraction = self
            .input
            .drag_seek
            .unwrap_or_else(|| (a.position() / a.media.duration.max(1.)) as f32)
            .clamp(0., 1.);
        let elapsed = a.media.duration * fraction as f64;
        let stamp = |s| {
            if a.media.duration > 0. {
                time(s)
            } else {
                "–:––".into()
            }
        };
        self.c
            .text(18., y - 0.5, &stamp(elapsed), 11.5, SECOND, 40.);
        self.c.right(
            self.w - 17.,
            y - 0.5,
            &format!("-{}", stamp(a.media.duration - elapsed)),
            11.5,
            SECOND,
            42.,
        );
        let pos = bar.x + bar.w * fraction;
        let h = if self.input.drag_seek.is_some() {
            11.
        } else if hover {
            7.
        } else {
            5.5
        };
        if !a.cfg.on(Flag::LineBar) || a.lines.is_empty() || a.media.duration < 1. {
            self.c
                .rounded(rect(bar.x, y - h / 2., bar.w, h), h / 2., 0x363639, 1.);
            self.c.rounded(
                rect(bar.x, y - h / 2., bar.w * fraction, h),
                h / 2.,
                WHITE,
                1.,
            );
        } else {
            let mut x = bar.x;
            for t in a.lines.iter().map(|l| l.at).chain([a.media.duration]) {
                let next = bar.x + bar.w * (t / a.media.duration).clamp(0., 1.) as f32;
                if next - x < 3. && next < bar.x + bar.w {
                    continue;
                }
                let mid = (x + next) * 0.5;
                let distance = if hover {
                    (mid - self.input.pointer.unwrap_or_default().0).abs()
                } else {
                    999.
                };
                let k = (1. - distance / 30.).max(0.);
                let (shift, grow) = match a.cfg.seek_hover {
                    1 => (-4. * k, 0.),
                    2 => (-5. * k * (distance * 0.23).cos(), 0.8 * k),
                    _ => (0., 4. * k),
                };
                let height = h + grow;
                let block = rect(
                    x,
                    y - height / 2. + shift,
                    (next - x - 1.5).max(1.5),
                    height,
                );
                self.c.rounded(
                    block,
                    height / 2.,
                    if pos >= next { WHITE } else { 0x343438 },
                    1.,
                );
                if pos >= x && pos < next {
                    self.c.rounded(
                        rect(x, block.y, (pos - x).max(2.), height),
                        height / 2.,
                        a.accent(),
                        1.,
                    );
                }
                x = next;
            }
        }
        if hover || self.input.drag_seek.is_some() {
            let px = self
                .input
                .pointer
                .map_or(pos, |p| p.0)
                .clamp(bar.x, bar.x + bar.w);
            let at = a.media.duration * ((px - bar.x) / bar.w) as f64;
            self.c
                .rounded(rect(px - 23., y - 29., 46., 20.), 7., 0x333339, 1.);
            self.c.center(px, y - 19., &time(at), 11., WHITE, 44.);
            self.c.dot(pos, y, h * 0.68, WHITE, 1.);
        }
    }
    fn sung(&mut self, x: f32, y: f32, text: &str, size: f32, progress: f32) {
        let a = self.a;
        if progress < 0. {
            self.c.text(x, y, text, size, DIM, 4096.);
            return;
        }
        let width = self.c.measure(text, size, Face::Bold).max(1.);
        let mut dx = 0.;
        let effects = a.cfg.on(Flag::LyricEffects) && !a.reduced_motion;
        for letter in text.graphemes(true) {
            let w = self.c.measure(letter, size, Face::Bold);
            let distance = (width * progress - dx - w * 0.5) / size;
            let glow = (1. - distance.abs()).max(0.);
            let mut shift = 0.;
            let mut lift = 0.;
            if effects {
                match a.cfg.lyric_change {
                    1 => lift = glow * 1.8,
                    2 => lift = (distance * 3.).sin() * glow * 3.,
                    _ => {}
                }
                if a.cfg.on(Flag::LyricParting)
                    && let Some((mx, my)) = self.input.pointer
                {
                    let range = (x + dx + w * 0.5 - mx).hypot(y - my);
                    let away = (1. - range / 31.).max(0.);
                    shift = (x + dx - mx).signum() * away * 8.;
                    lift += away * 4.;
                }
            }
            let color = if effects {
                mix(0x96969c, WHITE, (distance + 0.5).clamp(0., 1.))
            } else {
                WHITE
            };
            self.c
                .text(x + dx + shift, y - lift, letter, size, color, w + 2.);
            dx += w;
        }
    }
    fn karaoke(&mut self) {
        self.header("КАРАОКЕ");
        let a = self.a;
        let top = 52.;
        let bottom = self.h - 20.;
        let room = bottom - top;
        let width = self.w - 48.;
        if a.lines.is_empty() {
            self.c.center(
                self.w / 2.,
                self.h / 2.,
                "Нет синхронного текста",
                15.,
                DIM,
                width,
            );
            return;
        }
        let active = a.line().unwrap_or(0);
        let layout = if let Some(l) = &self.assets.karaoke
            && l.source == a.lines
            && l.width == width
            && l.scale == self.c.scale
        {
            l.clone()
        } else {
            let new = Arc::new(Layout::new(self.c, &a.lines, width));
            self.assets.karaoke = Some(new.clone());
            new
        };
        let rows = &layout.rows;
        let center = rows[active].0 + rows[active].1 * 0.5;
        let limit = (layout.height - room).max(0.);
        let anchor = (center - room / 2.).clamp(0., limit);
        self.assets.scroll_range = (-anchor, limit - anchor);
        let target = (anchor + a.karaoke_offset).clamp(0., limit);
        if self.input.dt.is_none() || a.karaoke_resume > a.now || !a.cfg.on(Flag::LyricEffects) {
            self.m.scroll = Spring::at(target);
        }
        self.m.active |= self
            .m
            .scroll
            .step(target, self.input.dt.unwrap_or_default(), 165., 24.);
        let offset = self.m.scroll.value.clamp(0., limit);
        self.c.clip = Some(rect(16., top, self.w - 32., room));
        for (i, (start, h, lines)) in rows.iter().enumerate() {
            let mut y = top + start - offset;
            if y + *h < top || y > bottom {
                continue;
            }
            if a.cfg.lyric_change == 1 && a.karaoke_resume <= a.now {
                let delay = (i as i32 - active as i32).clamp(-4, 4) as f32;
                y += delay * self.m.scroll.speed.abs().min(420.) * 0.007;
            }
            if a.media.seekable {
                let b = rect(
                    15.,
                    y.max(top),
                    self.w - 30.,
                    (y + h).min(bottom) - y.max(top),
                );
                if b.h > 0. && self.hit(b, Player(Transport::Seek(a.lines[i].at))) {
                    self.c.rounded(b, 9., WHITE, 0.075);
                }
            }
            let fill =
                lyrics::fill(&a.lines, i, a.lyric_time(), a.media.duration) * lines.len() as f32;
            for (j, s) in lines.iter().enumerate() {
                let yy = y + 18. + j as f32 * 24.;
                let before = if offset > 1. { (yy - top) / 24. } else { 1. };
                let after = if offset < limit - 1. {
                    (bottom - yy) / 24.
                } else {
                    1.
                };
                let alpha = before.min(after).clamp(0., 1.);
                if alpha <= 0. {
                    continue;
                }
                self.c.alpha *= alpha;
                self.sung(
                    24.,
                    yy,
                    s,
                    17.5,
                    if active == i {
                        (fill - j as f32).clamp(0., 1.)
                    } else {
                        -1.
                    },
                );
                self.c.alpha /= alpha;
            }
        }
        self.c.clip = None;
    }
}

impl Renderer {
    /// Click-through companion window. Its bitmap stays small and is discarded on hide.
    pub fn pointer_lyric(&mut self, a: &App, scale: f32, velocity: f32) -> Option<Pixmap> {
        if !a.cfg.on(Flag::PointerLyric)
            || !a.cfg.on(Flag::Lyrics)
            || !a.media.playing
            || a.cfg.mode != Mode::Normal
        {
            return None;
        }
        let i = a.line()?;
        let text = &a.lines[i].text;
        if text.is_empty() {
            return None;
        }
        let column = a.cfg.pointer_shape == 0;
        let width = if column { 142. } else { 420. };
        let max_height = if column { 188. } else { 46. };
        let mut c = Canvas::new(&mut self.fonts, width + 20., max_height, scale);
        let lines = wrapped(&mut c, text, 14.5, width);
        let progress = lyrics::fill(&a.lines, i, a.lyric_time(), a.media.duration);
        let total = text.graphemes(true).count().max(1) as f32;
        let mut index = 0.;
        let bend = if a.reduced_motion {
            0.
        } else {
            velocity.clamp(-1., 1.)
        };
        for (j, line) in lines.iter().take(if column { 8 } else { 1 }).enumerate() {
            let mut x = 8.;
            for ch in line.graphemes(true) {
                let phase = index / total;
                let y = 17. + j as f32 * 20. + bend * phase * 10.;
                let size = 14.5 - bend.abs() * phase * 1.5;
                let color = if phase <= progress { a.accent() } else { WHITE };
                for (dx, dy) in [(-1., 0.), (1., 0.), (0., -1.), (0., 1.), (0., 2.)] {
                    c.text(x + dx, y + dy, ch, size, 0, 32.);
                }
                c.text(x, y, ch, size, color, 32.);
                x += c.measure(ch, size, Face::Bold);
                index += 1.;
            }
        }
        Some(c.pix)
    }
}
