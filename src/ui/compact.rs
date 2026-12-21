//! Two lines overlap on a change. Layout and per-grapheme springs survive frames.
use super::*;
use unicode_segmentation::UnicodeSegmentation;

const SIZE: f32 = 12.;
const EDGE: f32 = 8.;
const LEFT: f32 = 36.;

pub(super) fn parting(dx: f32, dy: f32) -> (f32, f32) {
    let near = (-(dy / 13.).powi(2)).exp();
    (
        near * 9. * (dx / 3.).tanh() * (-(dx / 38.).powi(2)).exp(),
        near * 3. * (dy / 4.).tanh() * (-(dx / 22.).powi(2)).exp(),
    )
}

#[derive(Default)]
struct Piece {
    offset: f32,
    width: f32,
    bytes: std::ops::Range<usize>,
    dx: Spring,
    dy: Spring,
}
#[derive(Default)]
struct Line {
    text: String,
    title: bool,
    style: u32,
    width: f32,
    pieces: Vec<Piece>,
    at: f64,
    duration: f64,
}
impl Line {
    fn build(
        &mut self,
        fonts: &mut Fonts,
        text: &str,
        title: bool,
        style: u32,
        at: f64,
        duration: f64,
    ) {
        self.at = at;
        self.duration = duration;
        self.title = title;
        self.style = if text.chars().any(|ch| ('\u{590}'..='\u{8ff}').contains(&ch)) {
            0
        } else {
            style
        };
        self.text.clear();
        self.text.push_str(text);
        self.pieces.clear();
        let mut width = 0.;
        let mut new_word = true;
        for (i, letter) in text.grapheme_indices(true) {
            let advance = letter
                .chars()
                .map(|ch| fonts.glyph_width(ch, SIZE))
                .sum::<f32>();
            if !letter.trim().is_empty() {
                if self.pieces.is_empty() || self.style == 1 || self.style == 2 && new_word {
                    self.pieces.push(Piece {
                        offset: width,
                        width: advance,
                        bytes: i..i + letter.len(),
                        ..Default::default()
                    });
                } else if let Some(piece) = self.pieces.last_mut() {
                    piece.width = width + advance - piece.offset;
                    piece.bytes.end = i + letter.len();
                }
                new_word = false;
            } else {
                new_word = true;
            }
            width += advance;
        }
        self.width = width;
    }
    fn draw(
        &mut self,
        c: &mut Canvas<'_>,
        area: Rect,
        t: f32,
        entering: bool,
        now: f64,
        input: Input,
    ) -> bool {
        let color = if self.title { SECOND } else { WHITE };
        let room = area.w - 2. * EDGE;
        let overflow = self.width - room;
        let mut x = area.cx() - self.width * 0.5;
        if overflow > 0. {
            x = area.x + EDGE;
            if !self.title {
                let hold = (self.duration * 0.2).clamp(0., 0.6);
                let run = (overflow as f64 / 36.).min((self.duration - hold - 0.5).max(0.6));
                let u = ((now - self.at - hold) / run).clamp(0., 1.);
                x -= overflow * (0.5 - 0.5 * (u * std::f64::consts::PI).cos() as f32);
            }
        }
        let alpha = c.alpha;
        let n = self.pieces.len().max(1) as f32;
        let mut moving = false;
        let cut_title = self.title && overflow > 0.;
        for (i, piece) in self.pieces.iter_mut().enumerate() {
            let at = x + piece.offset;
            if at > area.x + area.w || cut_title && at > area.x + room {
                break;
            }
            if at + piece.width < area.x {
                continue;
            }
            let (fade, lift, scale) = motion(self.style, t, i as f32, n, entering);
            if fade <= 0. {
                continue;
            }
            let (tx, ty) = if self.style == 1
                && entering
                && let Some((mx, my)) = input.pointer
            {
                parting(at + piece.width * 0.5 - mx, area.cy() - my)
            } else {
                (0., 0.)
            };
            if let Some(dt) = input.dt {
                moving |= piece.dx.step(tx, dt, 380., 25.) | piece.dy.step(ty, dt, 380., 25.);
            } else {
                piece.dx = Spring::at(tx);
                piece.dy = Spring::at(ty);
            }
            let mut px = at + piece.dx.value;
            let py = area.cy() + lift + piece.dy.value;
            let size = (SIZE * scale).max(1.);
            px += piece.width * (1. - scale) * 0.5;
            c.alpha = alpha * fade;
            let max = if cut_title {
                area.x + EDGE + room - px
            } else {
                piece.width + 4.
            };
            if cut_title && piece.width > max - 12. && self.style != 0 {
                c.text(px, py, "…", size, color, 14.);
                break;
            }
            c.text(px, py, &self.text[piece.bytes.clone()], size, color, max);
        }
        c.alpha = alpha;
        moving
    }
}
fn motion(style: u32, t: f32, i: f32, n: f32, entering: bool) -> (f32, f32, f32) {
    match (style, entering) {
        (1, true) => {
            let u = ((t - 0.13 - i * 0.014_f32.min(0.22 / n)) / 0.34).clamp(0., 1.);
            let d = (1. - u).powi(5);
            (1. - (1. - u).powi(3), 9. * d, 1. - 0.1 * d)
        }
        (1, false) => {
            let u = ((t - i * 0.008_f32.min(0.1 / n)) / 0.15)
                .clamp(0., 1.)
                .powi(2);
            (1. - u, -8. * u, 1. - 0.1 * u)
        }
        (2, _) => {
            let u = ((t - i * 0.035) / 0.3).clamp(0., 1.);
            let (s, c) = (u * u * (3. - 2. * u) * std::f32::consts::FRAC_PI_2).sin_cos();
            if entering {
                (s, 7. * c, s)
            } else {
                (c, -7. * s, c)
            }
        }
        (_, true) => (
            (t / 0.3).clamp(0., 1.),
            10. * (1. - t / 0.38).clamp(0., 1.).powi(3),
            1.,
        ),
        (_, false) => (
            (1. - t / 0.2).clamp(0., 1.),
            -10. * (t / 0.26).clamp(0., 1.).powi(3),
            1.,
        ),
    }
}
#[derive(Default)]
pub(super) struct Compact {
    line: Line,
    old: Line,
    changed: f64,
    index: Option<usize>,
    style: u32,
}
impl Compact {
    pub fn prepare(&mut self, a: &App, fonts: &mut Fonts, snap: bool) -> f32 {
        let index = a.line().filter(|_| a.cfg.on(Flag::Lyrics));
        let (text, title, start, duration) = if let Some(i) = index {
            let line = &a.lines[i];
            let end = a.lines.get(i + 1).map_or(a.media.duration, |next| next.at);
            let duration = end - line.at;
            let title = line.text.is_empty() && duration >= 4.;
            (
                if title {
                    a.media.name()
                } else {
                    line.text.as_str()
                },
                title,
                line.at,
                duration,
            )
        } else {
            (a.media.name(), true, 0., 0.)
        };
        let style = a.cfg.lyric_change;
        self.line.duration = duration;
        if self.line.text != text
            || self.line.title != title
            || self.index != index
            || self.style != style
            || self.line.at != start
        {
            std::mem::swap(&mut self.old, &mut self.line);
            self.line.build(fonts, text, title, style, start, duration);
            self.changed = a.now;
            self.index = index;
            self.style = style;
        }
        if snap {
            self.changed = f64::NEG_INFINITY;
        }
        let inset = LEFT + if a.bass_enabled() { 65. } else { 41. };
        (self.line.width + inset + 2. * EDGE).clamp(210., if title { 300. } else { 440. })
    }
    pub fn draw(&mut self, c: &mut Canvas<'_>, a: &App, w: f32, mut input: Input) -> bool {
        let area = rect(
            LEFT,
            0.,
            w - LEFT - if a.bass_enabled() { 65. } else { 41. },
            34.,
        );
        if area.w <= 2. * EDGE {
            return false;
        }
        if a.reduced_motion
            || a.cfg.mode == Mode::Game
            || !a.cfg.on(Flag::LyricParting)
            || self.line.title
        {
            input.pointer = None;
        } else {
            input.pointer = input.pointer.filter(|&(x, y)| area.contains(x, y));
        }
        let t = (a.now - self.changed) as f32;
        c.clip = Some(area);
        c.fade = (EDGE, 0.);
        let mut moving = false;
        if t < if self.old.style == 2 {
            0.3 + 0.035 * self.old.pieces.len() as f32
        } else {
            0.26
        } {
            self.old.draw(c, area, t, false, a.lyric_time(), input);
        }
        if !self.line.text.is_empty() {
            moving = self.line.draw(c, area, t, true, a.lyric_time(), input);
        }
        c.clip = None;
        c.fade = (0., 0.);
        moving || t < 0.7 || (self.style == 2 && t < 0.3 + 0.035 * self.line.pieces.len() as f32)
    }
}

pub(super) fn preview(c: &mut Canvas<'_>, b: Rect, style: u32, elapsed: f32) {
    let lines = ["Одна строка", "за другой", "и ещё одна"];
    let index = (elapsed / 1.7) as usize % lines.len();
    let t = elapsed % 1.7;
    let alpha = c.alpha;
    for (s, enter) in [(lines[(index + 2) % 3], false), (lines[index], true)] {
        if !enter && t > 0.45 {
            continue;
        }
        let n = if style == 2 {
            s.split_whitespace().count()
        } else {
            s.chars().count()
        };
        let mut x = b.cx() - c.measure(s, 11., Face::Bold) * 0.5;
        let mut word = 0;
        for (i, ch) in s.graphemes(true).enumerate() {
            let width = c.measure(ch, 11., Face::Bold);
            let (fade, lift, scale) = motion(
                style,
                t,
                if style == 2 { word } else { i } as f32,
                n as f32,
                enter,
            );
            c.alpha = fade * alpha;
            if ch == " " {
                word += 1;
            } else if fade > 0.01 {
                c.center(x + width / 2., b.cy() + lift, ch, 11. * scale, WHITE, 16.);
            }
            x += width;
        }
    }
    c.alpha = alpha;
}
