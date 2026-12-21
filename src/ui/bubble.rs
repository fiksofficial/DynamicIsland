//! The sidecar moves out of the pill as one piece; each activity has its own spring.
use super::{Action, App, Canvas, Hit, Input, Rect, Spring, View, digits::Counters, player, rect};
use std::f32::consts::{FRAC_PI_2, PI};
use tiny_skia::PathBuilder;

const OVERLAP: f32 = 11.;
const VIEWS: [View; 3] = [View::RecordBig, View::TimerBig, View::Shelf];

#[derive(Default)]
pub(super) struct Bubble {
    split: Spring,
    zoom: Spring,
    parts: [Spring; 3],
    shelf_width: Spring,
    enabled: [bool; 3],
    pub bounds: Option<Rect>,
}
impl Bubble {
    pub fn hovered(&self, input: &Input) -> bool {
        self.split.value > 0.75
            && self
                .bounds
                .zip(input.pointer)
                .is_some_and(|(b, (x, y))| b.contains(x, y))
    }
    pub fn step(
        &mut self,
        a: &App,
        view: View,
        input: &Input,
        snap: bool,
        width: f32,
        radius: f32,
        scale: f32,
    ) -> bool {
        let flags = [
            a.obs.recording && view != View::Record,
            a.timer.active() && view != View::Timer,
            !a.cfg.shelf.is_empty(),
        ];
        let compact = view.compact();
        let show = compact && flags.contains(&true);
        let fresh = self.split.value < 0.05;
        let hot = show && self.hovered(input);
        let mut moving = false;
        let mut step = |s: &mut Spring, target: f32, k, damping, jump| {
            if snap || jump {
                *s = Spring::at(target);
            } else {
                moving |= s.step(target, input.dt.unwrap_or_default(), k, damping);
            }
        };
        let (k, d) = if compact { (140., 17.) } else { (300., 30.) };
        step(&mut self.split, show as u8 as f32, k, d, false);
        step(
            &mut self.zoom,
            if !hot {
                1.
            } else if input.pressed {
                0.93
            } else {
                1.07
            },
            320.,
            20.,
            fresh,
        );
        if show {
            for (s, enabled) in self.parts.iter_mut().zip(flags) {
                step(s, enabled as u8 as f32, 260., 24., fresh);
            }
            let count = a.cfg.shelf.len().max(1).ilog10() + 1;
            step(
                &mut self.shelf_width,
                (45. + 7.2 * count as f32).max(54.),
                260.,
                24.,
                fresh,
            );
        }
        self.enabled = if show { flags } else { [false; 3] };
        let split = self.split.value;
        self.bounds = if split > 0.01 {
            let [record, timer, shelf] = self.parts.map(|s| s.value.max(0.));
            let seams = record * timer + timer * shelf + record * shelf * (1. - timer.min(1.));
            let wide = (78. * (record + timer) + self.shelf_width.value * shelf - OVERLAP * seams)
                .max(34.);
            let tuck = (radius - 17.).max(0.) * 1.6 * (1. - split.min(1.));
            let x = width + ((7. + wide) * split - wide) / scale - tuck;
            let zoom = self.zoom.value / scale;
            // During a contraction the joint may be wider than the pill itself.
            let left = x.max(0.);
            let right = x + wide * zoom;
            (right > left).then_some(rect(left, 0., right - left, 34. * zoom))
        } else {
            None
        };
        moving
    }
    pub fn draw(
        &self,
        c: &mut Canvas<'_>,
        a: &App,
        digits: &mut Counters,
        hits: &mut Vec<Hit>,
    ) -> bool {
        let Some(b) = self.bounds else { return false };
        let opacity = (self.split.value * 4. - 3.).clamp(0., 1.);
        if opacity == 0. {
            return false;
        }
        let zoom = b.h / 34.;
        let (x, y, scale, alpha) = (c.x, c.y, c.scale, c.alpha);
        c.x = (x + b.x) / zoom;
        c.y = y / zoom;
        c.scale *= zoom;
        let right = b.w / zoom;
        let mut moving = false;
        let mut start = 0.;
        let mut edge = 0.;
        for (i, v) in VIEWS.into_iter().enumerate() {
            let part = self.parts[i].value.max(0.);
            let length = if i == 2 { self.shelf_width.value } else { 78. };
            let at = if i == 2 { right - length } else { start };
            let end = if self.enabled[i + 1..].contains(&true) {
                (start + (length - OVERLAP) * part + OVERLAP * 0.5).min(right)
            } else {
                right
            };
            if self.enabled[i] && part > 0.5 && end > edge {
                hits.push(Hit {
                    bounds: rect(b.x + edge * zoom, 0., (end - edge) * zoom, b.h),
                    action: Action::Open(v),
                });
                edge = end;
            }
            c.alpha = alpha * opacity * (2. * part - 1.).clamp(0., 1.);
            if c.alpha > 0.
                && at >= -1.
                && at + length <= right + 12.
                && match v {
                    View::TimerBig => a.timer.active(),
                    View::RecordBig => a.obs.recording,
                    _ => !a.cfg.shelf.is_empty(),
                }
            {
                moving |= player::bubble(c, a, rect(at, 0., length, 34.), v, digits);
            }
            start += (length - OVERLAP) * part;
        }
        (c.x, c.y, c.scale, c.alpha) = (x, y, scale, alpha);
        moving
    }
}

// Add the neck with the same winding as both rounded rectangles. Filling the three
// contours together avoids an internal rim or a dark seam in translucent mode.
pub(super) fn neck(path: &mut PathBuilder, body: Rect, radius: f32, side: Rect, inset: f32) {
    let (r, s) = (radius, side.h.min(side.w) * 0.5);
    let a = (body.x + body.w - r, body.y + r);
    let b = (side.x + s, side.y + s);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let d = dx.hypot(dy);
    let gap = d - r - s + 2. * (1. - inset);
    if dx <= 0. || r <= 0. || s <= 0. || d <= (r - s).abs() || gap >= 7.5 {
        return;
    }
    let grip = 0.5 * (1. - (gap / 7.5).max(0.));
    let angle = dy.atan2(dx);
    let wide = ((r - s) / d).clamp(-1., 1.).acos();
    let arc = |r: f32, s: f32, limit: f32| {
        let overlap = if gap < 0. {
            ((r * r + d * d - s * s) / (2. * r * d))
                .clamp(-1., 1.)
                .acos()
        } else {
            0.
        };
        overlap + (limit - overlap) * grip
    };
    let u = arc(r, s, wide);
    let v = arc(s, r, PI - wide);
    let point =
        |(x, y): (f32, f32), t: f32, radius: f32| (x + radius * t.cos(), y + radius * t.sin());
    let angles = [angle - u, angle - PI + v, angle + PI - v, angle + u];
    let [p, q, t, z] = [
        point(a, angles[0], r),
        point(b, angles[1], s),
        point(b, angles[2], s),
        point(a, angles[3], r),
    ];
    let reach =
        (grip * 2.4).min((p.0 - q.0).hypot(p.1 - q.1) / (r + s)) * (2. * d / (r + s)).min(1.);
    let h1 = point(p, angles[0] + FRAC_PI_2, r * reach);
    let h2 = point(q, angles[1] - FRAC_PI_2, s * reach);
    let h3 = point(t, angles[2] + FRAC_PI_2, s * reach);
    let h4 = point(z, angles[3] - FRAC_PI_2, r * reach);
    path.move_to(p.0, p.1);
    path.cubic_to(h1.0, h1.1, h2.0, h2.1, q.0, q.1);
    path.line_to(t.0, t.1);
    path.cubic_to(h3.0, h3.1, h4.0, h4.1, z.0, z.1);
    path.close();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn joined_activities_stay_visible_until_they_tuck_back_into_the_pill() {
        let mut a = App::default();
        a.timer.start(60., 0.);
        a.obs.recording = true;
        a.cfg.shelf.push("song.wav".into());
        let mut bubble = Bubble::default();
        let mut input = Input::default();
        bubble.step(&a, View::Media, &input, true, 210., 17., 1.);
        let side = bubble.bounds.unwrap();
        assert_eq!((side.x, side.w), (217., 188.));
        input.dt = Some(1. / 60.);
        input.pointer = Some((230., 10.));
        for _ in 0..20 {
            bubble.step(&a, View::Media, &input, false, 210., 17., 1.);
        }
        assert!(bubble.bounds.unwrap().h > 35.);
        bubble.step(&a, View::TimerBig, &input, false, 220., 21., 1.);
        assert!(bubble.bounds.unwrap().x < 220.);
        assert!(!bubble.enabled.contains(&true));
        for _ in 0..60 {
            bubble.step(&a, View::TimerBig, &input, false, 330., 40., 1.);
        }
        assert!(bubble.bounds.is_none());
    }
}
