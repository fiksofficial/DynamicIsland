//! Small hand-drawn symbols for actions that are absent or inconsistent across Windows fonts.
use super::paint::{Canvas, rect};
use std::f32::consts::TAU;
use tiny_skia::PathBuilder;

impl Canvas<'_> {
    pub(super) fn vector_icon(&mut self, x: f32, y: f32, ch: char, size: f32, color: u32) -> bool {
        let k = size / 16.;
        let w = 1.35 * k;
        let line = |c: &mut Canvas<'_>, a: f32, b: f32, d: f32, e: f32| {
            c.line(x + a * k, y + b * k, x + d * k, y + e * k, w, color, 1.)
        };
        match ch {
            '\u{e782}' => {
                for dx in [-7., 0.6] {
                    for dy in [-7., 0.6] {
                        self.rounded(
                            rect(x + dx * k, y + dy * k, 6.4 * k, 6.4 * k),
                            0.3 * k,
                            color,
                            1.,
                        );
                    }
                }
            }
            '\u{e8ea}' => {
                for (i, h) in [-2.3, 2.5, -1.].into_iter().enumerate() {
                    let a = -5. + i as f32 * 5.;
                    line(self, a, -6.5, a, h - 2.3);
                    line(self, a, h + 2.3, a, 6.5);
                    self.dot(x + a * k, y + h * k, 1.75 * k, color, 1.);
                }
            }
            '\u{e7eb}' => {
                line(self, -3., -4., 3., -4.);
                line(self, -3., 4., 3., 4.);
                self.ring(x - 3. * k, y, 4. * k, 0.5, 0.5, w, color, 1.);
                self.ring(x + 3. * k, y, 4. * k, 0., 0.5, w, color, 1.);
            }
            '\u{e8ec}' => {
                self.dot(x - 3. * k, y, 2.25 * k, color, 1.);
                line(self, -7.5, 0., -6.5, 0.);
                line(self, 1., 0., 7., 0.);
            }
            '\u{e7e7}' => {
                let mut p = PathBuilder::new();
                p.move_to(x - 4. * k, y + 4. * k);
                p.cubic_to(
                    x - 10. * k,
                    y - 5. * k,
                    x + 1. * k,
                    y - 4. * k,
                    x + 6. * k,
                    y - 7. * k,
                );
                p.cubic_to(
                    x + 7. * k,
                    y + 3. * k,
                    x + 2. * k,
                    y + 8. * k,
                    x - 4. * k,
                    y + 4. * k,
                );
                self.path(p, color, 1., w);
                line(self, -7., 7., 2., -2.);
            }
            '\u{ed15}' => {
                let mut p = PathBuilder::new();
                p.move_to(x - 6. * k, y - 1. * k);
                p.line_to(x - 6. * k, y - 6. * k);
                p.line_to(x - 2. * k, y - 3.5 * k);
                p.line_to(x + 2. * k, y - 3.5 * k);
                p.line_to(x + 6. * k, y - 6. * k);
                p.line_to(x + 6. * k, y - 1. * k);
                p.cubic_to(
                    x + 9. * k,
                    y + 8. * k,
                    x - 9. * k,
                    y + 8. * k,
                    x - 6. * k,
                    y - 1. * k,
                );
                self.path(p, color, 1., w);
                for side in [-1., 1.] {
                    self.dot(x + side * 2.7 * k, y, 0.95 * k, color, 1.);
                }
                self.dot(x, y + 2. * k, 0.85 * k, color, 1.);
            }
            '\u{e91b}' | '\u{e706}' => {
                self.ring(x, y, 3.25 * k, 0., 1., w, color, 1.);
                for i in 0..8 {
                    let (s, c) = (i as f32 * TAU / 8.).sin_cos();
                    line(self, s * 5.6, c * 5.6, s * 7.2, c * 7.2);
                }
            }
            '\u{e9c4}' | '\u{e9c3}' | '\u{e9c8}' | '\u{e9c6}' => {
                self.icon(x, y - 2.5 * k, '\u{e753}', size * 0.87, color);
                match ch {
                    '\u{e9c6}' => {
                        line(self, 1., 1., -1.7, 4.);
                        line(self, -1.7, 4., 1.4, 4.);
                        line(self, 1.4, 4., -1., 7.);
                    }
                    '\u{e9c3}' => {
                        line(self, -5., 3., 5., 3.);
                        line(self, -3., 6., 3., 6.);
                    }
                    '\u{e9c8}' => {
                        for i in [-3., 0., 3.] {
                            self.dot(x + i * k, y + (4.5 + i * 0.27) * k, k, color, 1.);
                        }
                    }
                    _ => {
                        for i in [-3., 0., 3.] {
                            line(self, i + 0.6, 3.5, i - 0.6, 6.);
                        }
                    }
                }
            }
            '\u{e823}' => {
                let mut p = PathBuilder::new();
                p.move_to(x - 6. * k, y + 4. * k);
                p.cubic_to(
                    x - 3. * k,
                    y + 2. * k,
                    x - 7. * k,
                    y - 5. * k,
                    x,
                    y - 5. * k,
                );
                p.cubic_to(
                    x + 7. * k,
                    y - 5. * k,
                    x + 3. * k,
                    y + 2. * k,
                    x + 6. * k,
                    y + 4. * k,
                );
                p.close();
                self.path(p, color, 1., w);
                line(self, 0., -6., 0., -7.);
                line(self, -1., 6.5, 1., 6.5);
            }
            _ => return false,
        }
        true
    }
}
