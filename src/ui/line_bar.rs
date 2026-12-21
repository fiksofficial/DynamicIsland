use super::*;
use crate::lyrics::Line;
use std::ops::Range;
use tiny_skia::{FillRule, Mask, Paint, PathBuilder, PixmapMut, Transform};

const REST: f32 = 6.;
const LIFT: f32 = 12.;
const MIN_SEGMENT: f64 = 6.;
const GAP: f32 = 2.;
const WAVE_SPEED: f32 = 800.;
const FADE: f32 = 0.26;

#[derive(Default)]
pub(super) struct LineBar {
    plain: Track,
    marked: Track,
    tip: Tip,
    brush: Brush,
    lined: bool,
    fade_from: f32,
    fade_time: f32,
    opacity: f32,
}

impl LineBar {
    pub(super) fn draw(
        &mut self,
        c: &mut Canvas<'_>,
        a: &App,
        track: Rect,
        fill: f32,
        thickness: f32,
        pointer: Option<f32>,
        dt: Option<f32>,
    ) -> bool {
        if track.w <= 0. || track.h <= 0. {
            return false;
        }
        let dt = dt.filter(|_| !a.reduced_motion);
        let duration = a.media.duration;
        let lines = if a.cfg.on(Flag::Lyrics) && duration >= 1. {
            a.lines.as_slice()
        } else {
            &[]
        };
        let mut moving = self.fade(a.cfg.on(Flag::LineBar) && !lines.is_empty(), dt);
        let pointer = pointer.map(|x| (x - track.x).clamp(0., track.w));
        let fill = fill.clamp(0., 1.) * track.w;
        let thickness = thickness.max(2.);
        let dt = dt.map(|t| t.min(0.05));
        let alpha = c.alpha;
        if self.opacity < 1. {
            c.alpha = alpha * (1. - self.opacity);
            self.plain.sample(track.w);
            moving |= self.plain.advance(pointer, a.cfg.seek_hover, true, dt);
            self.plain
                .draw_plain(&mut self.brush, c, track, fill, thickness);
        }
        if self.opacity > 0. || self.lined {
            c.alpha = alpha * self.opacity;
            if self.marked.mark(track.w, lines, duration) {
                self.tip.line = None;
            }
            moving |= self.marked.advance(pointer, a.cfg.seek_hover, false, dt);
            moving |= self.tip.advance(&self.marked, lines, dt);
            self.marked.draw_lines(
                &mut self.brush,
                c,
                track,
                fill,
                thickness,
                c.accent,
                self.tip.focus.value.clamp(0., 1.),
            );
            self.tip.draw(c, track, lines);
        }
        c.alpha = alpha;
        moving
    }

    fn fade(&mut self, lined: bool, dt: Option<f32>) -> bool {
        if self.lined != lined {
            self.lined = lined;
            self.fade_from = self.opacity;
            self.fade_time = 0.;
        }
        let target = if lined { 1. } else { 0. };
        if self.opacity == target {
            return false;
        }
        self.fade_time += dt.unwrap_or(FADE);
        if self.fade_time >= FADE {
            self.opacity = target;
            false
        } else {
            self.opacity = self.fade_from + (target - self.fade_from) * (self.fade_time / FADE);
            true
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Hover {
    #[default]
    Magnifier,
    Lift,
    Wave,
}

struct Column {
    left: f32,
    right: f32,
    lines: Range<usize>,
    rise: Spring,
}

impl Column {
    fn new(left: f32, right: f32, lines: Range<usize>) -> Self {
        Self {
            left,
            right,
            lines,
            rise: Spring::at(REST),
        }
    }

    fn center(&self) -> f32 {
        (self.left + self.right) * 0.5
    }

    fn half_height(&self, thickness: f32) -> f32 {
        thickness.max(self.rise.value) * 0.5
    }
}

struct Ripple {
    from: f32,
    reach: f32,
    swelling: bool,
}

#[derive(Default)]
struct Track {
    columns: Vec<Column>,
    width: f32,
    hover: Hover,
    pointed: Option<usize>,
    last_x: f32,
    moving: bool,
    ripples: Vec<Ripple>,
    swollen: bool,
}

impl Track {
    fn sample(&mut self, width: f32) {
        if self.width == width {
            return;
        }
        self.width = width;
        self.moving = true;
        self.columns.clear();
        let count = (width / 4.).ceil() as usize;
        let edge = |i: usize| width * i as f32 / count as f32;
        self.columns
            .extend((0..count).map(|i| Column::new(edge(i), edge(i + 1), 0..0)));
    }

    // LRC timestamps are sorted. Merge short spans without dropping their lyrics, keeping
    // the first and last segment at least as wide as the interior ones. Reconcile in place
    // so a provider replacing the lines (even with the same length) cannot leave stale marks.
    fn mark(&mut self, width: f32, lines: &[Line], duration: f64) -> bool {
        let mut count = 0;
        let mut changed = false;
        let mut add = |left: f32, right: f32, range: Range<usize>| {
            if let Some(col) = self.columns.get_mut(count) {
                if col.left != left || col.right != right || col.lines != range {
                    *col = Column::new(left, right, range);
                    changed = true;
                }
            } else {
                self.columns.push(Column::new(left, right, range));
                changed = true;
            }
            count += 1;
        };
        let span = f64::from(width);
        let mut left = 0.;
        let mut start = 0;
        let mut end = lines.len();
        for (i, line) in lines.iter().enumerate() {
            let x = line.at / duration * span;
            if x >= span {
                end = i;
                break;
            }
            if x - left >= MIN_SEGMENT && span - x >= MIN_SEGMENT {
                add(left as f32, x as f32, start..i);
                start = i;
                left = x;
            }
        }
        add(left as f32, width, start..end);
        changed |= self.columns.len() != count;
        self.columns.truncate(count);
        self.width = width;
        self.moving |= changed;
        changed
    }

    fn at(&self, x: f32) -> usize {
        self.columns
            .partition_point(|col| col.right <= x)
            .min(self.columns.len() - 1)
    }

    fn advance(
        &mut self,
        pointer: Option<f32>,
        setting: u32,
        solid: bool,
        dt: Option<f32>,
    ) -> bool {
        let hover = match setting {
            1 if !solid => Hover::Lift,
            2 => Hover::Wave,
            _ => Hover::Magnifier,
        };
        let x = pointer.unwrap_or(self.last_x).min(self.width);
        if hover != self.hover {
            self.hover = hover;
            self.ripples.clear();
            self.pointed = None;
            self.swollen = false;
        } else if !self.moving && self.pointed.is_some() == pointer.is_some() && self.last_x == x {
            return false;
        }
        if hover == Hover::Wave {
            if let Some(dt) = dt {
                for ripple in &mut self.ripples {
                    ripple.reach += WAVE_SPEED * dt;
                }
                if pointer.is_some() != self.pointed.is_some() {
                    self.ripples.push(Ripple {
                        from: x,
                        reach: 0.,
                        swelling: pointer.is_some(),
                    });
                }
                // An expired wave has reached every column. Newer waves may still be in flight.
                self.ripples.retain(|r| {
                    if r.reach >= self.width {
                        self.swollen = r.swelling;
                        false
                    } else {
                        true
                    }
                });
            } else {
                self.ripples.clear();
                self.swollen = pointer.is_some();
            }
        }
        self.last_x = x;
        self.pointed = pointer.map(|_| self.at(x));
        self.moving = !self.ripples.is_empty();
        let (k, damping) = if hover == Hover::Wave {
            (520., 20.)
        } else {
            (420., 26.)
        };
        for (i, col) in self.columns.iter_mut().enumerate() {
            let target = match hover {
                Hover::Lift if self.pointed == Some(i) => LIFT,
                Hover::Wave => {
                    let raised = self
                        .ripples
                        .iter()
                        .rev()
                        .find(|r| (col.center() - r.from).abs() <= r.reach)
                        .map_or(self.swollen, |r| r.swelling);
                    if raised { 10. } else { REST }
                }
                Hover::Magnifier if pointer.is_some() => {
                    let distance = if solid {
                        (col.center() - x).abs()
                    } else {
                        (col.left - x).max(x - col.right).max(0.)
                    };
                    REST + 8. * (-(distance / 28.).powi(2)).exp()
                }
                _ => REST,
            };
            self.moving |= step(&mut col.rise, target, dt, k, damping);
        }
        self.moving
    }

    fn draw_plain(
        &self,
        brush: &mut Brush,
        c: &mut Canvas<'_>,
        track: Rect,
        fill: f32,
        thickness: f32,
    ) {
        let radius = |i: usize| self.columns[i].half_height(thickness).min(track.w * 0.5);
        let left = radius(0);
        let right = radius(self.columns.len() - 1);
        let inner = self
            .columns
            .iter()
            .filter(|col| col.center() > left && col.center() < track.w - right);
        let path = &mut brush.path;
        path.move_to(left, -left);
        for col in inner.clone() {
            path.line_to(col.center(), -col.half_height(thickness));
        }
        cap(path, track.w - right, right, right);
        for col in inner.rev() {
            path.line_to(col.center(), col.half_height(thickness));
        }
        cap(path, left, -left, -left);
        path.close();
        brush.fill(c, track, WHITE, 0.2, fill, radius(self.at(fill)), 1.);
    }

    fn draw_lines(
        &self,
        brush: &mut Brush,
        c: &mut Canvas<'_>,
        track: Rect,
        fill: f32,
        thickness: f32,
        accent: u32,
        focus: f32,
    ) {
        let current = self.at(fill);
        let mut batch = None;
        for (i, col) in self.columns.iter().enumerate() {
            let left = col.left + if i > 0 { GAP * 0.5 } else { 0. };
            let right = col.right
                - if i + 1 < self.columns.len() {
                    GAP * 0.5
                } else {
                    0.
                };
            let pointed = self.pointed == Some(i);
            let dim = if pointed { 1. } else { 1. - 0.45 * focus };
            let opacity = if i < current {
                0.85 * dim
            } else if pointed {
                0.2 + 0.25 * focus
            } else {
                0.2
            };
            if let Some(previous) = batch
                && (i == current || opacity != previous)
            {
                brush.fill(c, track, WHITE, previous, 0., 0., 0.);
            }
            let h = col.half_height(thickness);
            let r = h.min((right - left) * 0.5);
            brush.path.move_to(left + r, -h);
            cap(&mut brush.path, right - r, h, r);
            cap(&mut brush.path, left + r, -h, -r);
            brush.path.close();
            if i == current {
                brush.fill(
                    c,
                    track,
                    accent,
                    0.3 * dim,
                    if fill > left { fill } else { 0. },
                    0.,
                    dim,
                );
                batch = None;
            } else {
                batch = Some(opacity);
            }
        }
        if let Some(opacity) = batch {
            brush.fill(c, track, WHITE, opacity, 0., 0., 0.);
        }
    }
}

fn step(spring: &mut Spring, target: f32, dt: Option<f32>, k: f32, damping: f32) -> bool {
    if spring.value == target && spring.speed == 0. {
        return false;
    }
    if let Some(dt) = dt {
        spring.step(target, dt, k, damping)
    } else {
        *spring = Spring::at(target);
        false
    }
}

#[derive(Default)]
struct Tip {
    focus: Spring,
    shown: Spring,
    x: Spring,
    target_x: f32,
    line: Option<usize>,
}

impl Tip {
    fn advance(&mut self, track: &Track, lines: &[Line], dt: Option<f32>) -> bool {
        let lifted = track.pointed.filter(|_| track.hover == Hover::Lift);
        let mut visible = false;
        if let Some(i) = lifted {
            let col = &track.columns[i];
            if let Some(line) = col
                .lines
                .clone()
                .find(|&j| lines[j].text.chars().any(char::is_alphanumeric))
            {
                visible = true;
                self.line = Some(line);
                self.target_x = col.center();
                if self.shown.value < 0.01 {
                    self.x = Spring::at(self.target_x);
                }
            }
        }
        step(
            &mut self.focus,
            if lifted.is_some() { 1. } else { 0. },
            dt,
            300.,
            30.,
        ) | step(
            &mut self.shown,
            if visible { 1. } else { 0. },
            dt,
            300.,
            30.,
        ) | step(&mut self.x, self.target_x, dt, 420., 32.)
    }

    fn draw(&self, c: &mut Canvas<'_>, track: Rect, lines: &[Line]) {
        let shown = self.shown.value.clamp(0., 1.);
        if shown < 0.01 {
            return;
        }
        let Some(i) = self.line else { return };
        let text = lines[i].text.trim();
        let width = (c.measure(text, 12., Face::Regular) + 20.).min(track.w);
        let center = track.x + self.x.value.clamp(width * 0.5, track.w - width * 0.5);
        let bottom = track.cy() - LIFT * 0.5 - 4. + (1. - shown) * 4.;
        let pill = rect(center - width * 0.5, bottom - 22., width, 22.);
        let alpha = c.alpha;
        c.alpha *= shown;
        c.rounded(pill, 11., 0x242424, 240. / 255.);
        c.sub(
            pill.x + 10.,
            pill.cy(),
            text,
            12.,
            WHITE,
            (track.w - 20.).max(1.),
        );
        c.alpha = alpha;
    }
}

// Signed half-height and corner radius trace the right end down and the left end up.
fn cap(p: &mut PathBuilder, x: f32, h: f32, r: f32) {
    let k = r * 0.552_284_8;
    p.line_to(x, -h);
    p.cubic_to(x + k, -h, x + r, -h + r - k, x + r, -h + r);
    if h != r {
        p.line_to(x + r, h - r);
    }
    p.cubic_to(x + r, h - r + k, x + k, h, x, h);
}

#[derive(Default)]
struct Brush {
    path: PathBuilder,
    mask: Option<Mask>,
}

impl Brush {
    // The played portion clips the same outline, not a second, narrower rounded bar.
    // Restrict the reusable mask to the track's scanlines rather than the whole window.
    fn fill(
        &mut self,
        c: &mut Canvas<'_>,
        track: Rect,
        color: u32,
        base: f32,
        fill: f32,
        radius: f32,
        played: f32,
    ) {
        let s = c.scale;
        let x = (c.x + track.x) * s;
        let y = (c.y + track.cy()) * s;
        let transform = Transform::from_row(s, 0., 0., s, x, y);
        let shape = std::mem::take(&mut self.path)
            .finish()
            .unwrap()
            .transform(transform)
            .unwrap();
        let paint = |opacity: f32| {
            let mut paint = Paint::default();
            paint.set_color_rgba8(
                (color >> 16) as u8,
                (color >> 8) as u8,
                color as u8,
                (255. * opacity * c.alpha).round() as u8,
            );
            paint
        };
        c.pix.fill_path(
            &shape,
            &paint(base),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        if fill <= 0. {
            self.path = shape.clear();
            return;
        }
        let width = c.pix.width();
        let top = (y - track.h * s * 0.5).floor() as u32;
        let bottom = ((y + track.h * s * 0.5).ceil() as u32).min(c.pix.height());
        if top >= bottom {
            self.path = shape.clear();
            return;
        }
        let height = bottom - top;
        let mask = match &mut self.mask {
            Some(m) if m.width() == width && m.height() == height => {
                m.clear();
                m
            }
            slot => slot.insert(Mask::new(width, height).unwrap()),
        };
        let shape = shape
            .transform(Transform::from_translate(0., -(top as f32)))
            .unwrap();
        mask.fill_path(&shape, FillRule::Winding, true, Transform::identity());
        self.path = shape.clear();
        let stride = width as usize * 4;
        let pixels = &mut c.pix.data_mut()[top as usize * stride..bottom as usize * stride];
        let mut dst = PixmapMut::from_bytes(pixels, width, height).unwrap();
        let end = x + (fill - radius) * s;
        let rect = tiny_skia::Rect::from_ltrb(x, 0., end, height as f32);
        if radius > 0. {
            if let Some(rect) = rect {
                self.path.push_rect(rect);
            }
            self.path.push_circle(end, y - top as f32, radius * s);
            let reach = std::mem::take(&mut self.path).finish().unwrap();
            dst.fill_path(
                &reach,
                &paint(played),
                FillRule::Winding,
                Transform::identity(),
                Some(mask),
            );
            self.path = reach.clear();
        } else if let Some(rect) = rect {
            dst.fill_rect(rect, &paint(played), Transform::identity(), Some(mask));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(at: f64, text: &str) -> Line {
        Line {
            at,
            text: text.into(),
        }
    }

    #[test]
    fn close_marks_merge_and_lift_uses_first_sung_line_in_each_span() {
        let lines = [
            line(0., "…"),
            line(5., "first"),
            line(6., "♪"),
            line(7., "вторая"),
            line(12., "—"),
            line(58., ""),
            line(60., "end"),
            line(64., "outside"),
        ];
        let mut track = Track::default();
        let mut tip = Tip::default();
        track.mark(64., &lines, 64.);
        assert_eq!(
            track.columns.iter().map(|c| c.right).collect::<Vec<_>>(),
            [6., 12., 58., 64.]
        );
        for (x, expected) in [(5., Some(1)), (6., Some(3)), (12., None), (64., Some(6))] {
            track.advance(Some(x), 1, false, None);
            tip.advance(&track, &lines, None);
            assert_eq!(tip.line.filter(|_| tip.shown.value > 0.), expected);
            assert_eq!(track.columns[track.at(x)].rise.value, LIFT);
        }
        track.mark(64., &lines, 128.);
        track.advance(Some(6.), 1, false, None);
        tip.advance(&track, &lines, None);
        assert_eq!(tip.shown.value, 0.);
        assert_eq!(track.columns[track.at(6.)].right, 29.);
    }

    #[test]
    fn wave_front_travels_outward_and_trailing_leave_restores_the_bar() {
        let mut track = Track::default();
        track.sample(260.);
        let dt = Some(0.05);
        track.advance(Some(2.), 2, true, dt);
        track.advance(Some(2.), 2, true, dt);
        assert!(track.columns[10].rise.value > REST);
        assert_eq!(track.columns[11].rise.value, REST);
        track.advance(None, 2, true, dt);
        assert!(track.columns[20].rise.value > REST);
        assert!((0..60).any(|_| !track.advance(None, 2, true, dt)));
        assert!(track.columns.iter().all(|c| c.rise.value == REST));
        assert!(!track.advance(Some(20.), 2, true, None));
        assert!(track.columns.iter().all(|c| c.rise.value == 10.));
    }

    #[test]
    fn all_hover_styles_settle_and_sleep_after_leave() {
        let lines = [line(0., "one"), line(40., "two"), line(80., "three")];
        for solid in [true, false] {
            for style in 0..=2 {
                let mut track = Track::default();
                let mut tip = Tip::default();
                if solid {
                    track.sample(260.);
                } else {
                    track.mark(260., &lines, 100.);
                }
                let mut frame = |pointer| {
                    let dt = Some(1. / 60.);
                    track.advance(pointer, style, solid, dt) | tip.advance(&track, &lines, dt)
                };
                assert!(!frame(None));
                for pointer in [Some(55.), None] {
                    assert!(frame(pointer));
                    assert!((0..180).any(|_| !frame(pointer)));
                    assert!(!frame(pointer));
                }
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn played_clip_stays_flat_inside_marks_and_round_on_the_plain_track() {
        let mut fonts = Fonts::system().unwrap();
        let mut bar = LineBar::default();
        let mut a = App::default();
        a.media.duration = 100.;
        a.cfg.accent = 0xff0000;
        a.lines = vec![line(0., "a"), line(40., "b"), line(70., "c")];
        let mut render = |a: &App| {
            let mut c = Canvas::new(&mut fonts, 140., 48., 2.);
            c.accent = a.accent();
            c.x = 3.;
            c.y = 5.;
            let track = rect(17., 7., 100., 24.);
            assert!(!bar.draw(&mut c, a, track, 0.5, 12., None, None));
            c.pix
        };
        let marks = render(&a);
        assert_eq!(marks.pixel(120, 48).unwrap().alpha(), 0);
        assert_eq!(marks.pixel(139, 38).unwrap().red(), 255);
        let unplayed = marks.pixel(141, 48).unwrap();
        assert_eq!(unplayed.green(), 0);
        assert!(unplayed.alpha() < 100);
        a.cfg.set(Flag::LineBar, false);
        let plain = render(&a);
        assert_eq!(plain.pixel(120, 48).unwrap().alpha(), 255);
        assert_eq!(plain.pixel(139, 38).unwrap().alpha(), 51);
        assert!(plain.pixel(139, 48).unwrap().alpha() > 200);
    }
}
