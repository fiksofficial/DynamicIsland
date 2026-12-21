use super::*;
use crate::lyrics;
use std::{borrow::Cow, f32::consts::TAU};
use tiny_skia::{FilterQuality, Paint, Pattern, PixmapPaint, SpreadMode, Transform};
use unicode_segmentation::UnicodeSegmentation;

const TEXT: f32 = 17.;
const COLUMN_TEXT: f32 = 19.;
const MARGIN: f32 = 14.;
const MAX_TRAIL: f32 = 60.;
const LEAVE: f32 = 0.44;

type Point = (f32, f32);
type Screen = (i32, i32, i32, i32);

#[derive(Default)]
pub(super) struct Pointer {
    current: Option<Line>,
    leaving: Option<(Line, f64)>,
    x: Spring,
    y: Spring,
    side: Spring,
    target: f32,
    shown: Spring,
    hovered: bool,
    last: f64,
    origin: f64,
    surface: Option<Pixmap>,
}

impl Pointer {
    pub(super) fn set_hovered(&mut self, hovered: bool) {
        self.hovered = hovered;
    }

    pub(super) fn hide(&mut self) {
        *self = Self::default();
    }

    pub(super) fn draw(
        &mut self,
        fonts: &mut Fonts,
        a: &App,
        scale: f32,
        mouse: (i32, i32),
        screen: Screen,
    ) -> Option<(i32, i32, &Pixmap)> {
        let now = a.now;
        let still = a.reduced_motion;
        let empty = self.current.is_none() && self.leaving.is_none();
        if empty && self.hovered {
            return None;
        }
        let cue = cue(a);
        if empty && cue.is_none() {
            return None;
        }
        let dt = (now - self.last).clamp(0., 0.05) as f32;
        self.last = now;
        if empty {
            self.origin = now;
            self.shown = Spring::at(1.);
        } else {
            self.shown
                .step(if self.hovered { 0. } else { 1. }, dt, 110., 21.);
            if self.hovered && (still || self.shown.value < 0.01) {
                self.clear();
                return None;
            }
        }
        if still {
            self.shown = Spring::at(1.);
        }

        let column = a.cfg.pointer_shape == 0;
        let changed = self
            .current
            .as_ref()
            .map(|line| (line.text.as_str(), line.column()))
            != cue.map(|(text, _)| (text, column));
        if changed {
            self.leaving = self.current.take().map(|line| (line, now));
            self.current = cue.map(|(text, _)| Line::build(fonts, text, column, scale, now));
        }
        if still
            || self
                .leaving
                .as_ref()
                .is_some_and(|(_, left)| now - left >= f64::from(LEAVE))
        {
            self.leaving = None;
        }
        if let Some((line, _)) = &mut self.leaving {
            line.scroll(None, dt, false);
        }
        if let Some(line) = &mut self.current {
            line.scroll(cue.map(|(_, progress)| progress), dt, still);
            if still {
                line.built = now - 1.;
            }
        }
        let Some(line) = self
            .current
            .as_ref()
            .or_else(|| self.leaving.as_ref().map(|(line, _)| line))
        else {
            self.surface = None;
            return None;
        };

        // Follow and size in device pixels. The line's print retains its original DPI
        // when the cursor crosses to another monitor during an entrance or exit.
        let (x, y, side) = placement(
            mouse,
            screen,
            scale,
            line.width,
            line.column(),
            (!empty).then_some(self.target),
        );
        if changed
            && let Some(Line {
                content: Content::Strip { letters, .. },
                ..
            }) = &mut self.current
        {
            let step = (0.36 / letters.len().max(1) as f32).min(0.024);
            let count = letters.len();
            for (i, letter) in letters.iter_mut().enumerate() {
                let order = if side > 0. { i } else { count - 1 - i };
                letter.delay = order as f32 * step;
            }
        }
        self.target = side;
        if empty || still {
            self.x = Spring::at(x);
            self.y = Spring::at(y);
            self.side = Spring::at(side);
        } else {
            self.x.step(x, dt, 60., 12.);
            self.y.step(y, dt, 60., 12.);
            self.side.step(side, dt, 45., 12.);
        }

        let mut width: f32 = 0.;
        let mut columns = true;
        for line in self
            .current
            .iter()
            .chain(self.leaving.iter().map(|(line, _)| line))
        {
            width = width.max(line.width);
            columns &= line.column();
        }
        let half_w = ((width * if columns { 0.5 } else { 0.72 } + MAX_TRAIL + 2. * MARGIN) * scale)
            .ceil() as i32;
        let half_h = (((if columns { 132. } else { 120. }) + MAX_TRAIL) * scale).ceil() as i32;
        // Clamp the padded window, not just the text. Preserve the animated anchor
        // as the transparent margins slide past the taskbar or a monitor boundary.
        let (sx, sy, sw, sh) = screen;
        let w = (2 * half_w).min(sw);
        let h = (2 * half_h).min(sh);
        let left = (self.x.value.round() as i32 - half_w).clamp(sx, sx + sw - w);
        let top = (self.y.value.round() as i32 - half_h).clamp(sy, sy + sh - h);
        let anchor = (self.x.value - left as f32, self.y.value - top as f32);
        let pose = Pose::new(self, scale, anchor, still);
        let (w, h) = (w as u32, h as u32);
        if let Some(pix) = &mut self.surface
            && (pix.width(), pix.height()) == (w, h)
        {
            pix.data_mut().fill(0);
        } else {
            self.surface = Pixmap::new(w, h);
        }
        let pix = self.surface.as_mut()?;
        if let Some((line, left_at)) = &mut self.leaving {
            line.paint(pix, fonts, &pose, now, (now - *left_at) as f32 / LEAVE);
        }
        if let Some(line) = &mut self.current {
            line.paint(pix, fonts, &pose, now, 0.);
        }
        Some((left, top, pix))
    }

    fn clear(&mut self) {
        self.current = None;
        self.leaving = None;
        self.surface = None;
    }
}

fn cue(a: &App) -> Option<(&str, f32)> {
    if a.cfg.mode == Mode::Game
        || !a.cfg.on(Flag::PointerLyric)
        || !a.cfg.on(Flag::Lyrics)
        || !a.media.playing
    {
        return None;
    }
    let time = a.lyric_time();
    let i = lyrics::index(&a.lines, time)?;
    let text = a.lines[i].text.trim();
    if !text.chars().any(char::is_alphanumeric) {
        return None;
    }
    Some((text, lyrics::fill(&a.lines, i, time, a.media.duration)))
}

/// The left side stays selected until the right has 160 extra DIPs of room.
fn placement(
    mouse: (i32, i32),
    screen: Screen,
    scale: f32,
    width: f32,
    column: bool,
    previous: Option<f32>,
) -> (f32, f32, f32) {
    let (mx, my) = (mouse.0 as f32, mouse.1 as f32);
    let (x, y, w, h) = (
        screen.0 as f32,
        screen.1 as f32,
        screen.2 as f32,
        screen.3 as f32,
    );
    let (gap, below, height) = if column {
        (26., 14., 60.)
    } else {
        (34., 8., TEXT)
    };
    let (left, right) = (mx - x, x + w - mx);
    let need = (gap + width + 12.) * scale;
    let on_right = match previous {
        Some(side) if side < 0. => right >= need + 160. * scale || (left < need && right > left),
        _ => right >= need || right >= left,
    };
    let side = if on_right { 1. } else { -1. };
    let reach = (width * 0.5 + 12.) * scale;
    let inset = (height + 12.) * scale;
    let px = if w > 2. * reach {
        (mx + side * (gap + width * 0.5) * scale).clamp(x + reach, x + w - reach)
    } else {
        x + w * 0.5
    };
    let py = (my + below * scale).clamp(y + inset, (y + h - inset).max(y + inset));
    (px, py, side)
}

struct Pose {
    anchor: Point,
    scale: f32,
    side: f32,
    shown: f32,
    speed: Point,
    roll: Point,
    yaw: Point,
    pitch: Point,
    depth: f32,
    rise: f32,
    ripple: f32,
    still: bool,
}

impl Pose {
    fn new(p: &Pointer, scale: f32, anchor: Point, still: bool) -> Self {
        if still {
            return Self {
                anchor,
                scale,
                side: p.side.value,
                shown: 1.,
                speed: (0., 0.),
                roll: (0., 1.),
                yaw: (0., 1.),
                pitch: (0., 1.),
                depth: 0.,
                rise: 0.,
                ripple: 0.,
                still,
            };
        }
        let time = (p.last - p.origin) as f32;
        let wave = |period: f32| (TAU * time / period).sin();
        let side = p.side.value;
        let shown = p.shown.value;
        let (vx, vy) = (p.x.speed / scale, p.y.speed / scale);
        let yaw = side * 14. + (vx * 0.014).clamp(-26., 26.) + 4. * wave(6.1);
        let pitch = (-vy * 0.014).clamp(-18., 18.);
        let roll = (-vx * 0.004).clamp(-5., 5.);
        Self {
            anchor,
            scale,
            side,
            shown,
            speed: (vx, vy),
            roll: roll.to_radians().sin_cos(),
            yaw: yaw.to_radians().sin_cos(),
            pitch: pitch.to_radians().sin_cos(),
            depth: (vx.hypot(vy) * 0.06).min(140.)
                + 220. * (1. - side * side)
                + 200. * (1. - shown)
                + 26. * wave(5.3),
            rise: 3.5 * wave(3.7),
            ripple: TAU * time / 2.6,
            still,
        }
    }

    fn trail(&self, fraction: f32) -> Point {
        let (vx, vy) = self.speed;
        let (x, y) = (-vx * 0.045 * fraction, -vy * 0.045 * fraction);
        let length = x.hypot(y);
        if length > MAX_TRAIL {
            (x * MAX_TRAIL / length, y * MAX_TRAIL / length)
        } else {
            (x, y)
        }
    }

    fn placed(&self, pivot: Point, (sx, sy): Point, at: Point) -> Transform {
        let (sin, cos) = self.roll;
        let x = at.0 * self.scale - pivot.0 * sx;
        let y = at.1 * self.scale - pivot.1 * sy;
        Transform::from_row(
            sx * cos,
            sx * sin,
            -sy * sin,
            sy * cos,
            self.anchor.0 + x * cos - y * sin,
            self.anchor.1 + x * sin + y * cos,
        )
    }
}

struct Line {
    text: String,
    width: f32,
    scale: f32,
    built: f64,
    content: Content,
}

enum Content {
    Strip {
        print: Pixmap,
        letters: Vec<Letter>,
    },
    Column {
        words: Vec<Word>,
        scroll: Spring,
        target: f32,
    },
}

struct Letter {
    crop: tiny_skia::Rect,
    x: f32,
    delay: f32,
}

struct Word {
    text: String,
    width: f32,
    start: f32,
    print: Option<Pixmap>,
}

impl Line {
    fn column(&self) -> bool {
        matches!(self.content, Content::Column { .. })
    }

    fn build(fonts: &mut Fonts, text: &str, column: bool, scale: f32, built: f64) -> Self {
        let size = if column { COLUMN_TEXT } else { TEXT };
        let mut measure = |s: &str| {
            s.chars()
                .filter(|c| !c.is_control())
                .map(|c| fonts.glyph_width(c, size * scale))
                .sum::<f32>()
                / scale
        };
        let (width, content) = if column {
            let mut width: f32 = 0.;
            let mut weight = 0.;
            let mut words: Vec<_> = groups(text)
                .map(|mut word| {
                    let (shown, w) = fit(&word, 240., &mut measure);
                    if let Cow::Owned(cut) = shown {
                        word = cut;
                    }
                    width = width.max(w);
                    let start = weight;
                    weight += letters_and_digits(&word) as f32 + 1.;
                    Word {
                        text: word,
                        width: w,
                        start,
                        print: None,
                    }
                })
                .collect();
            for word in &mut words {
                word.start /= weight;
            }
            (
                width,
                Content::Column {
                    words,
                    scroll: Spring::at(-1.),
                    target: 0.,
                },
            )
        } else {
            let (shown, width) = fit(text, 460., &mut measure);
            let boxes = boxes(&shown, width, &mut measure);
            let print = print(fonts, &shown, size, width, scale);
            let mut left = 0.;
            let mut letters = Vec::with_capacity(boxes.len());
            for (i, &(x, end)) in boxes.iter().enumerate() {
                let right = boxes.get(i + 1).map_or(print.width() as f32, |next| {
                    (((end + next.0) * 0.5 + MARGIN) * scale).round()
                });
                if let Some(crop) =
                    tiny_skia::Rect::from_ltrb(left, 0., right, print.height() as f32)
                {
                    letters.push(Letter {
                        crop,
                        x: (x + end - width) * 0.5,
                        delay: 0.,
                    });
                }
                left = right;
            }
            (width, Content::Strip { print, letters })
        };
        Self {
            text: text.to_owned(),
            width,
            scale,
            built,
            content,
        }
    }

    fn scroll(&mut self, progress: Option<f32>, dt: f32, still: bool) {
        if let Content::Column {
            words,
            scroll,
            target,
        } = &mut self.content
        {
            if let Some(progress) = progress {
                *target = words
                    .partition_point(|word| word.start <= progress)
                    .saturating_sub(1) as f32;
            }
            if still {
                *scroll = Spring::at(*target);
            } else {
                scroll.step(*target, dt, 170., 19.);
            }
        }
    }

    fn paint(&mut self, pix: &mut Pixmap, fonts: &mut Fonts, pose: &Pose, now: f64, gone: f32) {
        let age = (now - self.built) as f32;
        let resize = pose.scale / self.scale;
        let opacity = pose.shown * (1. - gone);
        match &mut self.content {
            Content::Column { words, scroll, .. } => {
                let opacity = opacity * enter(age / 0.3);
                let align = (1. - pose.side) * 0.5;
                let edge = -pose.side * self.width * 0.5;
                let first = (scroll.value - 2.).ceil().max(0.) as usize;
                let last = (scroll.value + 3.).floor().max(0.) as usize;
                for (i, word) in words.iter_mut().enumerate().take(last + 1).skip(first) {
                    let row = i as f32 - scroll.value;
                    let (offset, fade) = row_style(row);
                    let alpha = opacity * fade;
                    if alpha <= 0. {
                        continue;
                    }
                    // Long lyrics may have hundreds of rows. Print each only on first sight.
                    let print = word.print.get_or_insert_with(|| {
                        print(fonts, &word.text, COLUMN_TEXT, word.width, self.scale)
                    });
                    let size = 1. - 0.28 * row.abs().min(1.);
                    let trail = pose.trail((row.abs() * 0.5).min(1.));
                    let x = edge - align * word.width * size + trail.0;
                    let y = offset + pose.rise - 25. * gone + trail.1;
                    let pivot = ((MARGIN * self.scale).round(), print.height() as f32 * 0.5);
                    let transform = pose.placed(pivot, (size * resize, size * resize), (x, y));
                    let paint = PixmapPaint {
                        opacity: alpha,
                        quality: FilterQuality::Bilinear,
                        ..Default::default()
                    };
                    pix.draw_pixmap(0, 0, print.as_ref(), &paint, transform, None);
                }
            }
            Content::Strip { print, letters } => {
                if pose.still {
                    let center = (print.width() as f32 * 0.5, print.height() as f32 * 0.5);
                    let transform = pose.placed(center, (resize, resize), (0., 0.));
                    let paint = PixmapPaint {
                        quality: FilterQuality::Bilinear,
                        ..Default::default()
                    };
                    pix.draw_pixmap(0, 0, print.as_ref(), &paint, transform, None);
                    return;
                }
                let (sin_yaw, cos_yaw) = pose.yaw;
                let (sin_pitch, cos_pitch) = pose.pitch;
                for letter in letters {
                    let appeared = enter((age - letter.delay) / 0.62);
                    if appeared <= 0. {
                        continue;
                    }
                    let x = letter.x;
                    let phase = TAU * x / 190. - pose.ripple;
                    let y = pose.rise + 1.2 * (phase * 0.7).sin();
                    let z = x * sin_yaw;
                    let tilted_y =
                        y * cos_pitch - z * sin_pitch + 14. * (1. - appeared) - 18. * gone;
                    let depth = (y * sin_pitch
                        + z * cos_pitch
                        + 6. * phase.sin()
                        + pose.depth
                        + 300. * (1. - appeared)
                        + 260. * gone * gone)
                        .max(-260.);
                    let alpha = opacity * appeared * (1. - depth / 820.).clamp(0., 1.);
                    if alpha <= 0. {
                        continue;
                    }
                    let near = 620. / (620. + depth);
                    let distance =
                        ((pose.side * x + self.width * 0.5) / self.width.max(1.)).clamp(0., 1.);
                    let trail = pose.trail(distance.powf(1.6));
                    let at = (x * cos_yaw * near + trail.0, tilted_y * near + trail.1);
                    let pivot = (
                        ((x + self.width * 0.5 + MARGIN) * self.scale).round(),
                        print.height() as f32 * 0.5,
                    );
                    let size = (near * cos_yaw.max(0.2) * resize, near * cos_pitch * resize);
                    let transform = pose.placed(pivot, size, at);
                    // Crop in print space so every sprite samples the same shadowed bitmap.
                    let paint = Paint {
                        shader: Pattern::new(
                            print.as_ref(),
                            SpreadMode::Pad,
                            FilterQuality::Bilinear,
                            alpha,
                            Transform::identity(),
                        ),
                        anti_alias: false,
                        ..Default::default()
                    };
                    pix.fill_rect(letter.crop, &paint, transform, None);
                }
            }
        }
    }
}

fn enter(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

fn row_style(row: f32) -> (f32, f32) {
    let far = row.abs();
    let (near, rows) = if row < 0. { (0.34, 2.) } else { (0.5, 3.) };
    let opacity = if far <= 1. {
        1. + (near - 1.) * far
    } else {
        (near * (1. - (far - 1.) / (rows - 1.))).max(0.)
    };
    let y = row.signum() * (far.min(1.) * 25. + (far - 1.).max(0.) * 19.);
    (y, opacity)
}

fn letters_and_digits(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

fn groups(text: &str) -> impl Iterator<Item = String> {
    let mut tokens = text.split_whitespace();
    std::iter::from_fn(move || {
        let mut word = tokens.next()?.to_owned();
        let mut count = letters_and_digits(&word);
        while count <= 2 {
            let Some(next) = tokens.next() else {
                break;
            };
            word.push(' ');
            word.push_str(next);
            count += letters_and_digits(next);
        }
        Some(word)
    })
}

fn fit<'a>(text: &'a str, max: f32, measure: &mut impl FnMut(&str) -> f32) -> (Cow<'a, str>, f32) {
    let mut width = 0.;
    for (i, g) in text.grapheme_indices(true) {
        let advance = measure(g);
        if width + advance > max {
            let ellipsis = measure("…");
            let mut end = i;
            for (start, last) in text[..i].grapheme_indices(true).rev() {
                if width + ellipsis <= max && !last.trim().is_empty() {
                    break;
                }
                width -= measure(last);
                end = start;
            }
            return (Cow::Owned(format!("{}…", &text[..end])), width + ellipsis);
        }
        width += advance;
    }
    (Cow::Borrowed(text), width)
}

fn boxes(text: &str, width: f32, measure: &mut impl FnMut(&str) -> f32) -> Vec<Point> {
    if text.chars().any(|c| ('\u{0590}'..='\u{08ff}').contains(&c)) {
        return vec![(0., width)];
    }
    let mut x = 0.;
    text.graphemes(true)
        .filter_map(|g| {
            let start = x;
            x += measure(g);
            (!g.trim().is_empty()).then_some((start, x))
        })
        .collect()
}

fn print(fonts: &mut Fonts, text: &str, size: f32, width: f32, scale: f32) -> Pixmap {
    let mut canvas = Canvas::new(fonts, width + 2. * MARGIN, size * 1.33 + 2. * MARGIN, scale);
    let middle = canvas.pix.height() as f32 * 0.5 / scale;
    canvas.text(MARGIN, middle, text, size, WHITE, f32::INFINITY);
    let mut pix = canvas.pix;
    let mask = image::GrayImage::from_raw(
        pix.width(),
        pix.height(),
        pix.data().as_chunks::<4>().0.iter().map(|p| p[3]).collect(),
    )
    .expect("one alpha per pixel");
    let shadow = image::imageops::fast_blur(&mask, 4. * scale);
    let drop = (2. * scale).round() as usize * pix.width() as usize;
    // Black behind premultiplied white changes only the alpha channel.
    for (p, &shade) in pix
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .skip(drop)
        .zip(shadow.as_raw())
    {
        p[3] += (f32::from(255 - p[3]) * f32::from(shade) * (0.7 / 255.)).round() as u8;
    }
    pix
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_change_keeps_a_dead_band_on_the_return_trip() {
        let place = |x, side| placement((x, 400), (0, 0, 1000, 800), 1., 200., false, side);
        assert_eq!(place(754, None), (888., 408., 1.));
        assert_eq!(place(755, Some(1.)), (621., 408., -1.));
        assert_eq!(place(595, Some(-1.)).2, -1.);
        assert_eq!(place(594, Some(-1.)).2, 1.);
    }

    #[test]
    fn work_area_offsets_and_scale_apply_before_clamping() {
        let screen = (-1920, -100, 1920, 1040);
        assert_eq!(
            placement((-12, 939), screen, 2., 200., true, None),
            (-264., 796., -1.)
        );
        assert_eq!(
            placement((-1919, -100), screen, 2., 200., true, None),
            (-1667., 44., 1.)
        );
        assert_eq!(
            placement((20, 0), (-100, 0, 300, 400), 1., 460., false, None),
            (50., 29., 1.)
        );
    }

    #[test]
    fn short_words_glue_until_three_letters_or_digits_not_three_bytes() {
        let words: Vec<_> = groups("  я\tи   ты   42!  да   look  a ").collect();
        assert_eq!(words, ["я и ты", "42! да", "look", "a"]);
    }

    #[test]
    fn ellipsis_preserves_clusters_and_strips_intervening_spaces() {
        let mut measure = |_: &str| 1.;
        let (cut, width) = fit("e\u{301}  abcd", 4., &mut measure);
        assert_eq!(cut, "e\u{301}…");
        assert_eq!(width, 2.);
        assert_eq!(boxes("e\u{301} x", 3., &mut measure), [(0., 1.), (2., 3.)]);
        assert_eq!(boxes("hello שלום", 10., &mut measure), [(0., 10.)]);
    }

    #[cfg(windows)]
    #[test]
    fn moving_overlay_crossfades_then_sleeps_on_hover_and_resumes() {
        let mut fonts = Fonts::system().unwrap();
        let mut app = App::default();
        app.cfg.set(Flag::PointerLyric, true);
        app.media.playing = true;
        app.media.duration = 30.;
        app.lines.push(lyrics::Line {
            at: 0.,
            text: "Первая строка".into(),
        });
        let mut pointer = Pointer::default();
        let screen = (0, 0, 1920, 1080);
        let mut visible = |pointer: &mut Pointer, app: &App, x| {
            pointer
                .draw(&mut fonts, app, 1., (x, 300), screen)
                .and_then(|(left, _, pix)| {
                    pix.data()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|p| p[3] > 90)
                        .then_some(left)
                })
        };
        assert!(visible(&mut pointer, &app, 200).is_none());
        app.now = 1.;
        let initial = visible(&mut pointer, &app, 200).unwrap();
        app.now += 0.02;
        let following = visible(&mut pointer, &app, 500).unwrap();
        assert!(following > initial && following < initial + 300);
        app.cfg.pointer_shape = 1;
        app.lines[0].text = "Следующая строка".into();
        // The incoming letters are still transparent on the first frame.
        assert!(visible(&mut pointer, &app, 500).is_some());
        for _ in 0..24 {
            app.now += 0.05;
            let _ = visible(&mut pointer, &app, 500);
        }
        assert!(pointer.leaving.is_none());
        assert!(visible(&mut pointer, &app, 500).is_some());
        pointer.set_hovered(true);
        for _ in 0..24 {
            app.now += 0.05;
            let _ = visible(&mut pointer, &app, 500);
        }
        assert!(
            pointer
                .draw(&mut fonts, &app, 1., (500, 300), screen)
                .is_none()
        );
        pointer.set_hovered(false);
        app.reduced_motion = true;
        let (_, _, pix) = pointer
            .draw(&mut fonts, &app, 1., (500, 300), screen)
            .unwrap();
        assert!(pix.data().as_chunks::<4>().0.iter().any(|p| p[3] > 90));
    }

    #[test]
    fn wordless_cues_and_game_mode_suppress_the_overlay_but_economy_does_not() {
        let mut app = App::default();
        app.cfg.set(Flag::PointerLyric, true);
        app.media.playing = true;
        app.media.duration = 30.;
        app.lines.push(lyrics::Line {
            at: 0.,
            text: "  песня  ".into(),
        });
        app.cfg.mode = Mode::Economy;
        app.media.position = 3.8;
        assert_eq!(cue(&app), Some(("песня", 0.5)));
        app.cfg.mode = Mode::Game;
        assert_eq!(cue(&app), None);
        app.cfg.mode = Mode::Normal;
        app.lines[0].text = " — … ".into();
        assert_eq!(cue(&app), None);
    }
}
