//! A tangent cubic, a circular arc and the reflected cubic. The straight runs
//! shorten as the radius grows, until a compact pill has two semicircular ends.
use super::Rect;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
use tiny_skia::PathBuilder;

pub(super) struct Corner {
    radius: f32,
    reach: f32,
    edge: f32,
    depth: f32,
    handle: f32,
    arc_x: f32,
    arc_y: f32,
}
impl Corner {
    pub(super) fn new(b: Rect, radius: f32) -> Self {
        let room = b.w.min(b.h) * 0.5;
        let r = radius.min(room).max(0.);
        let smooth = if r <= 0.01 {
            0.
        } else {
            (room / r - 1.).clamp(0., 0.6)
        };
        if smooth < 0.001 {
            return Self {
                radius: r,
                reach: r,
                edge: r,
                depth: 0.,
                handle: 0.,
                arc_x: 0.552_284_8 * r,
                arc_y: 0.,
            };
        }
        let reach = (1. + smooth) * r;
        let lean = FRAC_PI_4 * smooth;
        let (sin, cos) = lean.sin_cos();
        let edge = r * (1. - sin);
        let depth = r * (1. - cos);
        let handle = (reach - edge - r * (lean * 0.5).tan() * cos) / 3.;
        let arc = 4. / 3. * r * ((FRAC_PI_2 - 2. * lean) * 0.25).tan();
        Self {
            radius: r,
            reach,
            edge,
            depth,
            handle,
            arc_x: arc * cos,
            arc_y: arc * sin,
        }
    }

    pub(super) fn trace(&self, p: &mut PathBuilder, b: Rect) {
        let (l, t, r, bot) = (b.x, b.y, b.x + b.w, b.y + b.h);
        let reach = self.reach;
        p.move_to(l + reach, t);
        for (x, y, dx, dy) in [
            (r - reach, t, 1., 0.),
            (r, bot - reach, 0., 1.),
            (l + reach, bot, -1., 0.),
            (l, t + reach, 0., -1.),
        ] {
            p.line_to(x, y);
            if reach <= 0.01 {
                continue;
            }
            let point = |u: f32, v: f32| (x + dx * u - dy * v, y + dy * u + dx * v);
            let mut cubic = |(a, b), (c, d), (e, f)| p.cubic_to(a, b, c, d, e, f);
            let (first, last) = (reach - self.edge, reach - self.depth);
            if self.depth > 0. {
                cubic(
                    point(2. * self.handle, 0.),
                    point(3. * self.handle, 0.),
                    point(first, self.depth),
                );
            }
            cubic(
                point(first + self.arc_x, self.depth + self.arc_y),
                point(last - self.arc_y, self.edge - self.arc_x),
                point(last, self.edge),
            );
            if self.depth > 0. {
                cubic(
                    point(reach, reach - 3. * self.handle),
                    point(reach, reach - 2. * self.handle),
                    point(reach, reach),
                );
            }
        }
        p.close();
    }

    // Distance to the left edge at a given depth. Used by the direct rasterizer
    // for glows, dots and stars so they cannot leak outside the outline.
    pub(super) fn inset(&self, depth: f32) -> f32 {
        if depth >= self.reach {
            return 0.;
        }
        if depth <= 0. {
            return self.reach;
        }
        let along = |t: f32| {
            3. * self.handle * t * (1. - t) * (2. + t) + (self.reach - self.edge) * t * t * t
        };
        if depth < self.depth {
            return self.reach - along((depth / self.depth).cbrt());
        }
        if depth <= self.edge {
            return self.radius - (depth * (2. * self.radius - depth)).sqrt();
        }
        let wanted = self.reach - depth;
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..10 {
            let t = (lo + hi) * 0.5;
            if along(t) < wanted {
                lo = t;
            } else {
                hi = t;
            }
        }
        self.depth * ((lo + hi) * 0.5).powi(3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::rect;

    #[test]
    fn backdrop_and_painted_silhouette_agree_from_pill_to_open_page() {
        use tiny_skia::{FillRule, Mask, Transform};
        for (h, r) in [(34., 17.), (64., 29.), (176., 40.), (482., 34.)] {
            let b = rect(0., 0., 380., h);
            let corner = Corner::new(b, r);
            let mut path = PathBuilder::new();
            corner.trace(&mut path, b);
            let mut mask = Mask::new(760, (h * 2.) as u32).unwrap();
            mask.fill_path(
                &path.finish().unwrap(),
                FillRule::Winding,
                true,
                Transform::from_scale(2., 2.),
            );
            for (i, row) in mask.data().as_chunks::<760>().0.iter().enumerate() {
                let y = (i as f32 + 0.5) / 2.;
                let depth = y.min(h - y);
                let left = row.iter().position(|&v| v >= 128).unwrap();
                let right = row.iter().rev().position(|&v| v >= 128).unwrap();
                for x in [left, right] {
                    // The 4×4 coverage threshold quantizes depth by a quarter
                    // pixel. At a horizontal tangent measure vertically instead:
                    // the inverse slope in the other direction is unbounded.
                    let edge = x as f32 / 2.;
                    let error = if edge > depth {
                        corner.inset(edge) - depth
                    } else {
                        corner.inset(depth) - edge
                    };
                    assert!(error.abs() < 0.5, "{h} y={y} x={edge} error={error}");
                }
            }
        }
    }
}
