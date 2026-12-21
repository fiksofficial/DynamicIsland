//! One-shot row animations. Transforms are composed in the original 24 × 24
//! drawing space; only the outer transform knows about the canvas or DPI.
use super::{
    icons::*,
    paint::{Canvas, ORANGE, WHITE},
};
use crate::weather::{Hour, Sky};
use std::{f32::consts::TAU, mem};
use tiny_skia::{FillRule, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Transform};

pub(super) const DURATION: f32 = 1.6;

const SUN: char = '\u{e9bd}';
const NIGHT: char = '\u{e708}';
const PARTLY_SUNNY: char = '\u{e91b}';
const PARTLY_MOONLIT: char = '\u{e9be}';
const OVERCAST: char = '\u{e753}';
const FOG: char = '\u{e9c3}';
const RAIN: char = '\u{e9c4}';
const SNOW: char = '\u{e9c8}';
const STORM: char = '\u{e9c6}';

pub(super) fn weather_code(hour: Hour) -> char {
    match hour.sky {
        Sky::Clear if hour.night => NIGHT,
        Sky::Clear => SUN,
        Sky::Cloudy if hour.night => PARTLY_MOONLIT,
        Sky::Cloudy => PARTLY_SUNNY,
        Sky::Overcast => OVERCAST,
        Sky::Fog => FOG,
        Sky::Storm => STORM,
        Sky::Snow => SNOW,
        Sky::Rain => RAIN,
    }
}

impl Canvas<'_> {
    pub(super) fn weather_icon(&mut self, x: f32, y: f32, hour: Hour, size: f32, elapsed: f32) {
        let code = weather_code(hour);
        let color = match code {
            SUN => ORANGE,
            NIGHT => 0x7d7aff,
            _ => WHITE,
        };
        self.menu_icon(x, y, code, size, color, elapsed);
    }

    pub(super) fn menu_icon(
        &mut self,
        x: f32,
        y: f32,
        code: char,
        size: f32,
        color: u32,
        elapsed: f32,
    ) {
        if size <= 0. || self.alpha <= 0. {
            return;
        }
        let k = self.scale * size / 24.;
        let m = Transform::from_row(
            k,
            0.,
            0.,
            k,
            (self.x + x) * self.scale - 12. * k,
            (self.y + y) * self.scale - 12. * k,
        );
        let mut ink = Paint::default();
        ink.set_color_rgba8(
            (color >> 16) as u8,
            (color >> 8) as u8,
            color as u8,
            (255. * self.alpha.clamp(0., 1.)).round() as u8,
        );
        if !Art::new(&mut self.pix, ink).draw(m, code, elapsed) {
            self.icon(x, y, code, size, color);
        }
    }
}

fn turn(m: Transform, degrees: f32) -> Transform {
    m.pre_rotate_at(degrees, 12., 12.)
}

fn scale(m: Transform, sx: f32, sy: f32, x: f32, y: f32) -> Transform {
    m.pre_translate(x, y)
        .pre_scale(sx, sy)
        .pre_translate(-x, -y)
}

fn spark(p: &mut PathBuilder, x: f32, y: f32, r: f32) {
    let t = r * 0.12;
    p.move_to(x, y - r);
    p.quad_to(x + t, y - t, x + r, y);
    p.quad_to(x + t, y + t, x, y + r);
    p.quad_to(x - t, y + t, x - r, y);
    p.quad_to(x - t, y - t, x, y - r);
    p.close();
}

struct Art<'a> {
    pix: &'a mut Pixmap,
    ink: Paint<'static>,
    path: PathBuilder,
}

impl<'a> Art<'a> {
    fn new(pix: &'a mut Pixmap, ink: Paint<'static>) -> Self {
        Self {
            pix,
            ink,
            path: PathBuilder::new(),
        }
    }

    fn fill(&mut self, m: Transform, shape: &Path) {
        self.pix
            .fill_path(shape, &self.ink, FillRule::EvenOdd, m, None);
    }

    fn fade(&mut self, m: Transform, shape: &Path, opacity: f32) {
        let mut ink = self.ink.clone();
        ink.shader.apply_opacity(opacity);
        self.pix.fill_path(shape, &ink, FillRule::EvenOdd, m, None);
    }

    // Dynamic contours reuse the same storage between parts of a glyph.
    fn flush(&mut self, m: Transform) {
        if let Some(shape) = mem::take(&mut self.path)
            .finish()
            .and_then(|p| p.transform(m))
        {
            self.fill(Transform::identity(), &shape);
            self.path = shape.clear();
        }
    }

    fn rounded(&mut self, m: Transform, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let r = r.min(w * 0.5).min(h * 0.5);
        let inset = r * 0.447_715_25;
        let (right, bottom) = (x + w, y + h);
        let p = &mut self.path;
        p.move_to(x + r, y);
        p.line_to(right - r, y);
        p.cubic_to(right - inset, y, right, y + inset, right, y + r);
        p.line_to(right, bottom - r);
        p.cubic_to(
            right,
            bottom - inset,
            right - inset,
            bottom,
            right - r,
            bottom,
        );
        p.line_to(x + r, bottom);
        p.cubic_to(x + inset, bottom, x, bottom - inset, x, bottom - r);
        p.line_to(x, y + r);
        p.cubic_to(x, y + inset, x + inset, y, x + r, y);
        p.close();
        self.flush(m);
    }

    fn bar(&mut self, m: Transform, x: f32, y: f32, w: f32, h: f32) {
        self.rounded(m, x, y, w, h, 0.55);
    }

    fn dot(&mut self, m: Transform, x: f32, y: f32, r: f32) {
        self.fill(m.pre_translate(x, y).pre_scale(r, r), &DOT);
    }

    fn glint(&mut self, m: Transform, x: f32, y: f32, r: f32) {
        if r > 0. {
            spark(&mut self.path, x, y, r);
            self.flush(m);
        }
    }

    fn draw(&mut self, m: Transform, code: char, elapsed: f32) -> bool {
        let t = if (0.0..DURATION).contains(&elapsed) {
            elapsed
        } else {
            0.
        };
        let step = |a: f32, b: f32| {
            let f = ((t - a) / (b - a)).clamp(0., 1.);
            f * f * (3. - 2. * f)
        };
        let pulse = |a, b, c| step(a, b) - step(b, c);
        match code {
            '\u{ed15}' => {
                let cat = turn(m, -9. * pulse(0., 0.35, 0.85) + 5. * pulse(0.65, 1., 1.5));
                self.fill(cat, &CAT);
                let eye = 4. - 2.6 * pulse(0.2, 0.36, 0.51);
                for x in [7.5, 14.5] {
                    self.rounded(cat, x, 12. - eye * 0.5, 2., eye, 1.);
                }
                self.fill(cat, &NOSE);
            }
            '\u{e916}' => {
                self.bar(m, 8.5, 1., 7., 2.5);
                self.bar(m.pre_rotate_at(-45., 19.5, 5.5), 17.5, 4.3, 4., 2.4);
                let sweep = -25. * pulse(0., 0.22, 0.45)
                    + 360. * step(0.22, 1.)
                    + 18. * pulse(0.8, 1., 1.32);
                self.fill(m.pre_rotate_at(sweep, 12., 13.5), &TIMER);
            }
            '\u{e7c8}' => {
                self.fill(m, &RECORD);
                let r = 5.6 - 2.8 * (pulse(0., 0.23, 0.47) + pulse(0.5, 0.76, 1.06))
                    + 0.7 * pulse(0.76, 1.06, 1.3);
                self.dot(m, 12., 12., r);
            }
            '\u{e8b7}' => {
                let land = pulse(0.34, 0.54, 0.82) - 0.3 * pulse(0.54, 0.82, 1.1);
                self.fill(m.pre_translate(0., 1.6 * land), &TRAY);
                self.bar(
                    m,
                    8.5,
                    8.5 - 6. * pulse(0., 0.25, 0.55) + 1.5 * land,
                    7.,
                    2.4,
                );
            }
            '\u{ed14}' => {
                for (x, y, delay) in [(2., 2., 0.), (14., 2., 0.12), (2., 14., 0.24)] {
                    let f = pulse(delay, 0.31 + delay, 0.7 + delay);
                    let cell = m.pre_translate(x, y).pre_rotate_at(90. * f, 4., 4.);
                    self.fill(scale(cell, 1. - 0.4 * f, 1. - 0.4 * f, 4., 4.), &QR_CELL);
                }
                self.fill(
                    m.pre_rotate_at(90. * pulse(0.36, 0.72, 1.15), 18., 18.),
                    &QR_END,
                );
            }
            '\u{e8ea}' => {
                for i in 0..3 {
                    let x = 5. + 7. * i as f32;
                    let delay = 0.12 * i as f32;
                    let dy = 9. * pulse(delay, 0.45 + delay, 1.1 + delay);
                    let y = if i == 1 { 16. - dy } else { 7. + dy };
                    self.bar(m, x - 1.15, 2., 2.3, y - 4.7);
                    self.bar(m, x - 2.8, y - 1.6, 5.6, 3.2);
                    self.bar(m, x - 1.15, y + 2.7, 2.3, 19.3 - y);
                }
            }
            '\u{e713}' => {
                let spin = -16. * pulse(0., 0.22, 0.44)
                    + 90. * step(0.22, 0.82)
                    + 12. * pulse(0.6, 0.82, 1.1)
                    - 3. * pulse(0.82, 1.1, 1.35);
                self.fill(turn(m, spin), &GEAR);
            }
            '\u{e790}' => {
                let pull = pulse(0., 0.26, 0.55);
                let flick = pulse(0.24, 0.54, 1.22);
                let wand = m
                    .pre_translate(-2. * pull + 1.6 * flick, 2.6 * pull - 1.5 * flick)
                    .pre_rotate_at(-14. * pull + 12. * flick, 10., 10.);
                self.fill(wand, &WAND);
                self.glint(m, 3.5, 7., 2.5 * pulse(0.36, 0.6, 0.89));
                self.glint(m, 19.8, 3.7, 2.2 * pulse(0.5, 0.78, 1.1));
            }
            '\u{e7e8}' => {
                let push = 3. * pulse(0., 0.35, 0.59) - pulse(0.35, 0.59, 0.97);
                self.rounded(m, 10.5, 1. + push, 3., 11., 1.);
                let dip = pulse(0.23, 0.44, 0.75);
                self.fill(scale(m, 1. + 0.08 * dip, 1. - 0.2 * dip, 12., 22.), &POWER);
            }
            '\u{e7f4}' => {
                let rise = 2.4 * pulse(0.2, 0.53, 0.88) - pulse(0., 0.2, 0.48);
                self.fill(m.pre_translate(0., -rise), &MONITOR);
                self.bar(m, 10., 17. - rise, 4., 2.5 + rise);
                self.bar(m, 6., 19., 12., 2.5);
            }
            '\u{e782}' => {
                for (i, (x, y)) in [(6.5, 6.5), (17.5, 6.5), (17.5, 17.5), (6.5, 17.5)]
                    .into_iter()
                    .enumerate()
                {
                    let delay = i as f32 * 0.12;
                    let r = 4.5 - 2.3 * pulse(delay, 0.32 + delay, 0.75 + delay);
                    self.bar(
                        m.pre_rotate_at(90. * step(delay, 0.75 + delay), x, y),
                        x - r,
                        y - r,
                        2. * r,
                        2. * r,
                    );
                }
            }
            '\u{e8fd}' => {
                let shake = -9. * pulse(0., 0.24, 0.52) + 7. * pulse(0.24, 0.52, 0.82)
                    - 3. * pulse(0.52, 0.82, 1.18);
                self.fill(turn(m, shake), &QUOTE);
            }
            '\u{e9d9}' => {
                self.fill(m, &FOLDER);
                let open = pulse(0.1, 0.52, 1.12);
                self.rounded(
                    scale(m, 1. + 0.08 * open, 1. - 0.42 * open, 12., 21.),
                    2.,
                    9.,
                    20.,
                    12.,
                    1.5,
                );
                if open > 0. {
                    self.bar(m, 5., 9., 14., 3. * open);
                }
            }
            '\u{e7eb}' => {
                let stretch = pulse(0., 0.25, 0.6) - 0.55 * pulse(0.25, 0.6, 1.03);
                let rim = scale(m, 1. - 0.24 * stretch, 1. + 0.25 * stretch, 12., 12.);
                self.fill(rim, &RIM);
                self.dot(rim, 8. + 8. * pulse(0., 0.52, 1.12), 12., 2.);
            }
            '\u{e995}' => {
                self.fill(m, &VOLUME);
                for (wave, d) in [(&INNER_WAVE, 0.), (&OUTER_WAVE, 0.18)] {
                    let f = pulse(d, d + 0.23, d + 0.59) + pulse(d + 0.59, d + 0.82, d + 1.23);
                    self.fade(m.pre_translate(-1.5 * f, 0.), wave, 1. - 0.83 * f);
                }
            }
            '\u{e701}' => {
                let swing = -6. * pulse(0., 0.12, 0.22) + 14. * pulse(0.12, 0.31, 0.45)
                    - 13. * pulse(0.31, 0.52, 0.66)
                    + 10. * pulse(0.52, 0.73, 0.89)
                    - 8. * pulse(0.73, 0.96, 1.12)
                    + 4. * pulse(0.96, 1.18, 1.42);
                self.fill(m.pre_rotate_at(swing, 12., 8.), &BELL);
                self.fill(m.pre_translate(-0.22 * swing, 0.), &CLAPPER);
                let ring = swing.abs() / 14.;
                if ring > 0.35 {
                    self.fade(scale(m, swing.signum(), 1., 12., 12.), &RING, ring);
                }
            }
            '\u{e740}' => {
                let inset = 2.85 * pulse(0., 0.33, 0.71) - 1.1 * pulse(0.33, 0.71, 1.08);
                for i in 0..4 {
                    self.fill(turn(m, i as f32 * 90.).pre_translate(inset, inset), &CORNER);
                }
            }
            '\u{e896}' => {
                let impact = pulse(0.35, 0.49, 0.72) - 0.4 * pulse(0.49, 0.72, 1.07);
                let dy = 3.2 * pulse(0.23, 0.47, 0.77)
                    - 1.8 * pulse(0., 0.23, 0.45)
                    - pulse(0.47, 0.77, 1.1);
                self.fill(m.pre_translate(0., dy), &UPDATE);
                self.bar(m, 3., 18.5 + 2. * impact, 18., 2.8);
            }
            '\u{e74a}' => {
                self.bar(m, 2., 2., 20., 2.8);
                let dy = 2. * pulse(0., 0.22, 0.45) - 2.5 * pulse(0.22, 0.45, 0.73)
                    + pulse(0.45, 0.73, 1.04);
                self.fill(m.pre_translate(0., dy), &GAP);
            }
            '\u{e850}' => {
                self.fill(m, &BATTERY);
                self.bar(m, 21., 9., 2., 6.);
                self.bar(m, 5., 9., 11. - 9. * pulse(0., 0.36, 1.1), 6.);
            }
            '\u{e799}' => {
                let shift = 1.65 * pulse(0., 0.28, 0.58) - 1.6 * pulse(0.28, 0.58, 1.08);
                for a in [0., 180.] {
                    self.fill(turn(m, a).pre_translate(shift, shift), &SIZE);
                }
            }
            '\u{e9e9}' => {
                for i in 0..5 {
                    let i = i as f32;
                    let d = i * 0.105;
                    let h = 10. + 5.7 * ((i - 2.) * 1.36 - 2. * TAU * step(d, d + 1.18)).cos();
                    self.rounded(m, 1. + i * 4.8, 12. - h * 0.63, 2.8, h * 1.26, 0.2);
                }
            }
            '\u{e8a5}' => {
                for i in 0..4 {
                    let d = i as f32 * 0.105;
                    let offset = pulse(d, d + 0.3, d + 0.65) - pulse(d + 0.3, d + 0.65, d + 1.12);
                    let dx = if i % 2 == 0 { offset } else { -offset };
                    let i = i as f32;
                    self.rounded(
                        m,
                        2. + i * 1.8 * (1. + dx),
                        3. + i * 5.,
                        20. - i * 3.6,
                        2.5,
                        0.25,
                    );
                }
            }
            '\u{e945}' | '\u{e734}' => {
                let (x, r, top, bottom) = if code == '\u{e734}' {
                    (9., 8.5, 4., 3.4)
                } else {
                    (12., 11., 0., 0.)
                };
                let flash = pulse(0.18, 0.51, 0.96);
                self.glint(
                    m.pre_rotate_at(90. * step(0.1, 0.84), x, 12.),
                    x,
                    12.,
                    r - 4. * pulse(0., 0.26, 0.55) + flash,
                );
                self.glint(m, 19., 5., top + 2.7 * flash);
                self.glint(m, 18., 19., bottom + 2.5 * pulse(0.39, 0.7, 1.16));
            }
            '\u{e8ab}' => {
                let part = 3.5 * pulse(0.1, 0.53, 1.16);
                for a in [0., 180.] {
                    self.bar(turn(m, a), 5. - part, 6., 3., 12.);
                    self.bar(turn(m, a), 9., 2., 6., 2.5);
                }
                self.bar(m, 10.8, 4., 2.4, 16.);
            }
            '\u{e7c9}' | '\u{e962}' => {
                let click = pulse(0.25, 0.48, 0.79);
                let pointer = if code == '\u{e7c9}' {
                    self.bar(m, 2., 3., 18. - 6. * click, 2.7);
                    self.bar(m, 2., 8., 8. - 3. * click, 2.7);
                    m.pre_translate(9. - click * 2., 5.).pre_scale(0.74, 0.74)
                } else {
                    for i in 0..4 {
                        let d = i as f32 * 0.14;
                        let h = 3. + 4. * pulse(d, 0.3 + d, 0.68 + d);
                        self.bar(m, 2. + 5.4 * i as f32, 22. - h, 3.7, h);
                    }
                    m.pre_translate(2. + 3. * pulse(0., 0.46, 1.1), -1.)
                        .pre_scale(0.76, 0.76)
                };
                let tilt = 11. * pulse(0., 0.28, 0.58) - 6. * pulse(0.28, 0.58, 0.98);
                let shrink = 1. - 0.24 * click;
                self.fill(
                    scale(turn(pointer, tilt), shrink, shrink, 18., 21.),
                    &POINTER,
                );
            }
            '\u{e8ec}' => {
                let play = 8. + 7. * pulse(0., 0.63, 1.29);
                self.bar(m, 1., 10.5, play - 6., 3.);
                self.dot(m, play, 12., 4.);
                self.bar(m, play + 5., 10.5, 18. - play, 3.);
            }
            '\u{e2b1}' => {
                let splash = pulse(0.2, 0.5, 0.78) - 0.42 * pulse(0.5, 0.78, 1.17);
                self.fill(
                    scale(m, 1. + 0.21 * splash, 1. - 0.27 * splash, 12., 22.),
                    &DROP,
                );
            }
            '\u{e718}' => {
                let jump = 4. * pulse(0.08, 0.39, 0.69) + 1.3 * pulse(0.69, 0.88, 1.12);
                self.fill(
                    scale(
                        m.pre_translate(0., -jump * 0.5),
                        1.,
                        1. - jump / 17.,
                        12.,
                        12.,
                    ),
                    &PIN,
                );
            }
            '\u{e707}' => {
                let angle = -35. * pulse(0., 0.27, 0.57) + 19. * pulse(0.27, 0.57, 0.81)
                    - 7. * pulse(0.57, 0.81, 1.24);
                self.fill(turn(m, angle), &LOCATION);
            }
            '\u{e721}' => {
                let sweep = pulse(0.3, 0.76, 1.4);
                let lens = m
                    .pre_translate(-2. * pulse(0., 0.29, 0.55) + 1.4 * sweep, -1.5 * sweep)
                    .pre_rotate_at(-17. * pulse(0., 0.29, 0.6) + 14. * sweep, 10., 10.);
                let gleam = 3.4 * pulse(0.65, 0.94, 1.23);
                if gleam > 0. {
                    self.path.push_path(&LENS);
                    spark(&mut self.path, 7.5, 7.8, gleam);
                    self.flush(lens);
                } else {
                    self.fill(lens, &LENS);
                }
            }
            SUN | NIGHT | PARTLY_SUNNY | PARTLY_MOONLIT | '\u{e706}' | OVERCAST | STORM | FOG
            | SNOW | RAIN => {
                let rise = pulse(0., 0.55, 1.21);
                let low = matches!(code, PARTLY_SUNNY | PARTLY_MOONLIT | '\u{e706}');
                if low || matches!(code, SUN | NIGHT) {
                    let day = !matches!(code, NIGHT | PARTLY_MOONLIT);
                    let angle = if day {
                        90. * step(0., 1.12)
                    } else {
                        -18. * rise + 7. * pulse(0.55, 1., 1.37)
                    };
                    if !low {
                        self.celestial(m, day, angle, rise);
                        return true;
                    }
                    let behind = m
                        .pre_translate(8.5 + rise, 0.8 - 1.2 * rise)
                        .pre_scale(0.63, 0.63);
                    self.behind_cloud(behind, day, angle, rise);
                }
                let offset = if low {
                    3.
                } else if code == OVERCAST {
                    0.
                } else {
                    -4.
                };
                self.fill(m.pre_translate(-rise, offset - rise), &CLOUD);
                match code {
                    STORM => {
                        let bolt = pulse(0., 0.28, 0.6) + pulse(0.6, 0.81, 1.16);
                        self.fill(scale(m, 1. + 0.6 * bolt, 1. + 0.24 * bolt, 12., 17.), &BOLT);
                    }
                    FOG => {
                        self.bar(m, 4. + 2. * rise, 16.5, 16., 2.);
                        self.bar(m, 6. - 3. * rise, 20., 12., 2.);
                    }
                    RAIN | SNOW => {
                        for i in 0..3 {
                            let d = i as f32 * 0.13;
                            let fall = pulse(d, 0.37 + d, 0.83 + d);
                            let (x, y) = (6. + 6. * i as f32, 18.5 + 2.7 * fall);
                            if code == SNOW {
                                self.dot(m, x - fall, y, 1.65);
                            } else {
                                self.rounded(
                                    m.pre_rotate_at(18., x, y),
                                    x - 1.2,
                                    y - 2.,
                                    2.4,
                                    4.,
                                    1.,
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => return false,
        }
        true
    }

    fn celestial(&mut self, m: Transform, day: bool, angle: f32, rise: f32) {
        if day {
            self.dot(m, 12., 12., 5.9);
            for i in 0..8 {
                self.bar(turn(m, angle + 45. * i as f32), 10.85, 1., 2.3, 3.5);
            }
        } else {
            self.fill(turn(m, angle), &MOON);
            self.glint(m, 17., 7., 4. * rise);
        }
    }

    fn behind_cloud(&mut self, m: Transform, day: bool, angle: f32, rise: f32) {
        // Isolate just the sun/moon tile. Masking the destination would cut a
        // hole through the menu background, or require a full-canvas mask.
        let (x, y) = (m.tx.floor(), m.ty.floor());
        let local = m.post_translate(-x, -y);
        let w = (local.tx + 24. * local.sx).ceil() as u32;
        let h = (local.ty + 24. * local.sy).ceil() as u32;
        let mut tile = Pixmap::new(w, h).unwrap();
        Art::new(&mut tile, self.ink.clone()).celestial(local, day, angle, rise);
        let mut mask = Mask::new(w, h).unwrap();
        mask.fill_path(&SKY_CLIP, FillRule::EvenOdd, true, local);
        tile.apply_mask(&mask);
        self.pix.draw_pixmap(
            x as i32,
            y as i32,
            tile.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(code: char, time: f32) -> Pixmap {
        let mut pix = Pixmap::new(48, 48).unwrap();
        let mut ink = Paint::default();
        ink.set_color_rgba8(255, 255, 255, 255);
        assert!(Art::new(&mut pix, ink).draw(Transform::from_scale(2., 2.), code, time));
        pix
    }

    #[test]
    fn menu_glyphs_move_then_settle_without_looping() {
        let rows = concat!(
            "\u{ed15}\u{e916}\u{e7c8}\u{e8b7}\u{ed14}\u{e8ea}\u{e713}\u{e790}\u{e7e8}",
            "\u{e7f4}\u{e782}\u{e8fd}\u{e9d9}\u{e7eb}\u{e995}\u{e701}\u{e740}\u{e896}\u{e74a}\u{e850}\u{e799}",
            "\u{e9e9}\u{e8a5}\u{e945}\u{e734}\u{e8ab}\u{e7c9}\u{e962}\u{e8ec}\u{e2b1}\u{e718}\u{e707}\u{e721}",
        );
        for code in rows.chars().chain([
            SUN,
            NIGHT,
            PARTLY_SUNNY,
            PARTLY_MOONLIT,
            OVERCAST,
            STORM,
            FOG,
            SNOW,
            RAIN,
        ]) {
            let rest = frame(code, 0.);
            assert!(
                rest.pixels().iter().any(|p| p.alpha() > 0),
                "{code:?} has no ink"
            );
            assert_ne!(rest, frame(code, 0.36), "{code:?} is static");
            for time in [-1., DURATION, DURATION + 0.36] {
                assert_eq!(rest, frame(code, time), "{code:?} still moving at {time}");
            }
        }
    }

    #[test]
    fn record_pulses_inside_a_stationary_ring() {
        let rest = frame('\u{e7c8}', -1.);
        let pulse = frame('\u{e7c8}', 0.23);
        for image in [&rest, &pulse] {
            assert_eq!(image.pixel(24, 5).unwrap().alpha(), 255);
            assert_eq!(image.pixel(24, 10).unwrap().alpha(), 0);
            assert_eq!(image.pixel(24, 24).unwrap().alpha(), 255);
        }
        assert_eq!(rest.pixel(24, 15).unwrap().alpha(), 255);
        assert_eq!(pulse.pixel(24, 15).unwrap().alpha(), 0);
    }

    #[test]
    fn partly_cloudy_distinguishes_day_and_night_from_overcast() {
        let hour = Hour {
            at: 9,
            degrees: 3,
            sky: Sky::Cloudy,
            night: false,
        };
        let day = frame(weather_code(hour), -1.);
        let night = frame(
            weather_code(Hour {
                night: true,
                ..hour
            }),
            -1.,
        );
        let cloud = frame(
            weather_code(Hour {
                sky: Sky::Overcast,
                ..hour
            }),
            -1.,
        );
        assert_ne!(day, night);
        assert_ne!(night, cloud);
        assert_ne!(day, cloud);
        // The low cloud is identical; the shape behind it is clipped out.
        assert_eq!(&day.pixels()[30 * 48..], &night.pixels()[30 * 48..]);
    }
}
