use super::*;
use crate::palette;
use std::{
    f32::consts::{PI, TAU},
    hash::{BuildHasher, RandomState},
    sync::LazyLock,
};

const MATRIX: u32 = 1;
const STARS: u32 = 2;
const ROUNDING: f32 = 40.;
const STILL: f32 = 0.002;
const PATCHES: [(f32, f32, f32, usize); 4] = [
    (0.40, 0.55, 0., 1),
    (0.63, 0.43, 2.1, 2),
    (0.15, 0.71, 4., 0),
    (0.86, 0.62, 5.3, 0),
];

#[derive(Default)]
pub(super) struct Backdrop {
    tint: transition::Fade<[u32; 3]>,
    patches: [f32; 4],
    sky: Sky,
    time: f32,
}

impl Backdrop {
    pub(super) fn draw(
        &mut self,
        c: &mut Canvas<'_>,
        a: &App,
        width: f32,
        height: f32,
        levels: &[f32; 16],
        eq: &[f32; 8],
        dt: Option<f32>,
    ) -> bool {
        if a.cfg.mode == Mode::Game {
            return false;
        }
        let style = a.cfg.backdrop;
        let playing = a.media.playing;
        let dt = dt.filter(|_| !a.reduced_motion);
        let mut moving = false;
        let mut surface = Surface::new(c, rect(0., 0., width, height), ROUNDING);
        // All three elements stay bottom-aligned when lyrics extend the player.
        let h = height.min(176.);
        let colors = if style == STARS {
            [WHITE; 3]
        } else {
            let target = palette::colors(a.cfg.accent, a.media.cover.as_ref());
            self.tint
                .advance(target, a.now, 0.45, dt.is_none(), &mut moving)
        };
        if style == 0 {
            let drifting = self.follow_glow(eq, playing, dt);
            moving |= drifting;
            if playing || drifting || dt.is_none() {
                self.time = if a.reduced_motion || (!playing && dt.is_none()) {
                    0.
                } else {
                    a.now as f32
                };
            }
            for (&level, &(center, speed, phase, index)) in self.patches.iter().zip(&PATCHES) {
                let x = width * (center + 0.06 * (self.time * speed + phase).sin());
                surface.glow(
                    x,
                    height,
                    width * (0.26 + 0.1 * level),
                    h * (0.3 + 0.4 * level),
                    colors[index],
                    0.16 + 0.5 * level,
                    true,
                );
            }
        } else {
            // The caller smooths the bands (in economy mode, from the peak-driven EQ),
            // including their release after pause. Don't leave a paused snapshot lit.
            let bands = if !playing && dt.is_none() {
                &[0.; 16]
            } else {
                levels
            };
            if !playing && let Some(dt) = dt {
                let fall = 1. - (-dt / 0.17).exp();
                moving |= bands.iter().any(|&v| v * fall > STILL);
            }
            if style & STARS != 0 {
                let sky_height = h - 6. - if style & MATRIX != 0 { 40. } else { 16. };
                if let Some(dt) = dt {
                    let bass = (bands[0] + bands[1] + bands[2]) / 3.;
                    moving |= self.sky.tick(bass, playing, width, sky_height, dt);
                } else {
                    self.sky = Sky::default();
                    if playing && !a.reduced_motion {
                        self.sky.activity = 1.;
                    }
                }
                let time = if a.reduced_motion { 0. } else { a.now as f32 };
                self.sky
                    .draw(&mut surface, width, height - h, sky_height, bands, time);
            }
            if style & MATRIX != 0 {
                matrix(&mut surface, width, height, colors, false, |s| {
                    band_at(bands, s)
                });
            }
        }
        !a.reduced_motion && (playing || (dt.is_some() && moving))
    }

    fn follow_glow(&mut self, eq: &[f32; 8], playing: bool, dt: Option<f32>) -> bool {
        let rise = dt.map_or(1., |d| 1. - (-d / 0.07).exp());
        let fall = dt.map_or(1., |d| 1. - (-d / 0.45).exp());
        let mut moved = false;
        for (level, pair) in self.patches.iter_mut().zip(eq.as_chunks::<2>().0) {
            let target = if !playing && dt.is_none() {
                0.
            } else {
                (pair[0] + pair[1]) * 0.5
            };
            let delta = (target - *level) * if target > *level { rise } else { fall };
            moved |= delta.abs() > STILL;
            *level += delta;
        }
        moved
    }
}

fn band_at(bands: &[f32; 16], share: f32) -> f32 {
    let at = share * 15.;
    let low = (at as usize).min(14);
    bands[low] + (bands[low + 1] - bands[low]) * (at - low as f32)
}

fn matrix(
    s: &mut Surface<'_>,
    w: f32,
    h: f32,
    colors: [u32; 3],
    small: bool,
    level: impl Fn(f32) -> f32,
) {
    let (inset, pitch, bottom, spacing, radius, rows) = if small {
        (5., 5.5, 5., 4.5, 1.1, 3)
    } else {
        (6., 8., 7., 6.5, 1.5, 4)
    };
    let middle = ((w * 0.5 - inset) / pitch) as usize;
    // Intersect each row with the rounded end, leaving a 3 DIP gap beyond the dot.
    let mut edges = [0.; 4];
    if !small {
        for (row, edge) in edges.iter_mut().enumerate() {
            let y = bottom + row as f32 * spacing;
            *edge = ROUNDING - ((ROUNDING - radius - 3.).powi(2) - (ROUNDING - y).powi(2)).sqrt();
        }
    }
    for i in 0..=middle {
        let share = i as f32 / middle.max(1) as f32;
        let lit = level(share) * rows as f32 * 1.1;
        let color = if small {
            colors[((share * 3.) as usize).min(2)]
        } else {
            let at = (share * 23.).round_ties_even() * (2. / 23.);
            let low = (at as usize).min(1);
            mix(colors[low], colors[low + 1], at - low as f32)
        };
        let left = w * 0.5 - i as f32 * pitch;
        for row in (0..rows).rev() {
            if left < edges[row] {
                break;
            }
            let y = h - bottom - row as f32 * spacing;
            let amount = lit - row as f32;
            let on = amount.clamp(0., 1.);
            let head = on * (1. - (amount - 1.).clamp(0., 1.));
            let mut dot = |x| {
                s.dot(x, y, radius, WHITE, if small { 0.1 } else { 0.08 });
                if small {
                    s.dot(x, y, radius, color, 0.9 * on);
                } else if on > 0.01 {
                    s.dot(x, y, radius, color, 0.85 * on);
                    if head > 0.01 {
                        s.dot(x, y, radius, WHITE, 0.5 * head);
                    }
                }
            };
            dot(left);
            if i > 0 {
                dot(w - left);
            }
        }
    }
}

struct Star {
    x: f32,
    y: f32,
    radius: f32,
    glow: f32,
    share: f32,
    speed: f32,
    phase: f32,
}

// Seeded System.Random's subtractive sequence keeps the original constellations.
fn scatter<const N: usize>(seed: i32, small: bool) -> [Star; N] {
    let mut state = [0i32; 56];
    let mut prev = 161_803_398 - seed;
    state[55] = prev;
    let mut next = 1;
    for i in 1..55 {
        let at = 21 * i % 55;
        state[at] = next;
        next = (prev - next).rem_euclid(i32::MAX);
        prev = state[at];
    }
    for _ in 0..4 {
        for i in 1..56 {
            state[i] = (state[i] - state[1 + (i + 30) % 55]).rem_euclid(i32::MAX);
        }
    }
    let mut index = 0;
    let mut random = || {
        let at = index + 1;
        let value = (state[at] - state[1 + (index + 21) % 55]).rem_euclid(i32::MAX);
        state[at] = value;
        index = at % 55;
        (value as f64 / i32::MAX as f64) as f32
    };
    std::array::from_fn(|_| {
        let size = random();
        let x = random();
        let y = random();
        Star {
            x,
            y: if small { y } else { y.powf(1.4) },
            radius: if small {
                0.4 + 0.55 * size
            } else {
                0.45 + 0.65 * size.powi(3)
            },
            glow: if small {
                0.25 + 0.45 * size
            } else {
                0.2 + 0.4 * size
            },
            share: random(),
            speed: if small {
                1.1 + 2.4 * random()
            } else {
                0.7 + 1.7 * random()
            },
            phase: TAU * random(),
        }
    })
}

static SKY: LazyLock<[Star; 44]> = LazyLock::new(|| scatter(7, false));
static TILE: LazyLock<[Star; 14]> = LazyLock::new(|| scatter(3, true));

struct Meteor {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    age: f32,
}

impl Meteor {
    fn draw(&self, s: &mut Surface<'_>, top: f32) {
        let fade = (PI * self.age / 0.6).sin();
        let x = self.x + self.dx * 260. * self.age;
        let y = top + self.y + self.dy * 260. * self.age;
        let length = 46. * (0.4 + 0.6 * fade);
        let (tx, ty) = (self.dx * length * 0.5, self.dy * length * 0.5);
        let scale = s.scale;
        s.paint(
            x - tx,
            y - ty,
            tx.abs() + 0.6,
            ty.abs() + 0.6,
            WHITE,
            fade,
            |px, py| {
                let along = (px * self.dx + py * self.dy) / scale;
                let away = (py * self.dx - px * self.dy).abs();
                let coverage = (0.6 * scale + 0.5 - away).clamp(0., 1.);
                if along > length * 0.5 {
                    0.
                } else {
                    (0.5 + along / length).max(0.) * coverage
                }
            },
        );
        s.dot(x, y, 1.1, WHITE, fade);
    }
}

struct Sky {
    activity: f32,
    bass_average: f32,
    rest: f32,
    meteor: Option<Meteor>,
}

impl Default for Sky {
    fn default() -> Self {
        Self {
            activity: 0.,
            bass_average: 0.,
            rest: 6.,
            meteor: None,
        }
    }
}

impl Sky {
    fn tick(&mut self, bass: f32, playing: bool, width: f32, sky_height: f32, dt: f32) -> bool {
        let (target, duration) = if playing { (1., 0.8) } else { (0., 1.2) };
        self.activity += (target - self.activity) * (1. - (-dt / duration).exp());
        if self.activity < STILL {
            self.activity = 0.;
        }
        let onset = bass - self.bass_average > 0.22;
        self.bass_average += (bass - self.bass_average) * (1. - (-dt / 0.5).exp());
        self.rest -= dt;
        if onset && self.rest <= 0. && self.activity > 0.5 && self.meteor.is_none() {
            let rng = RandomState::new();
            let unit = |index: u8| (rng.hash_one(index) >> 40) as f32 / 16_777_216.;
            self.rest = 6. + 8. * unit(0);
            let x = width * (0.5 + 0.6 * (unit(1) - 0.5));
            let y = 6. + sky_height * 0.35 * unit(2);
            let speed = 1. / (1. + 0.35f32.powi(2)).sqrt();
            let dx = if x < width * 0.5 { speed } else { -speed };
            self.meteor = Some(Meteor {
                x,
                y,
                dx,
                dy: 0.35 * speed,
                age: 0.,
            });
        }
        if let Some(meteor) = &mut self.meteor {
            meteor.age += dt;
            if meteor.age >= 0.6 {
                self.meteor = None;
            }
            return true;
        }
        self.activity > 0.
    }

    fn draw(
        &self,
        s: &mut Surface<'_>,
        width: f32,
        top: f32,
        sky_height: f32,
        bands: &[f32; 16],
        t: f32,
    ) {
        for star in SKY.iter() {
            let twinkle = 0.5 + 0.5 * (t * star.speed + star.phase).sin();
            let level = bands[3 + (star.share * 13.) as usize];
            let flare = ((level - 0.45) / 0.55).clamp(0., 1.);
            let glow = (star.glow * (1. - 0.5 * self.activity * twinkle) + 0.75 * flare).min(1.);
            let x = 10. + (width - 20.) * star.x;
            let y = top + 6. + sky_height * star.y;
            s.dot(x, y, star.radius, WHITE, glow);
            if glow > 0.55 {
                let radius = 4. * star.radius;
                let halo = (glow - 0.55) / 0.45;
                s.glow(x, y, radius, radius, WHITE, halo * 0.8 * 0.6, false);
            }
        }
        if let Some(meteor) = &self.meteor {
            meteor.draw(s, top);
        }
    }
}

pub(super) fn preview(c: &mut Canvas<'_>, a: &App, b: Rect, style: u32) {
    if b.w <= 0. || b.h <= 0. {
        return;
    }
    let mut s = Surface::new(c, b, 8.);
    if s.clip.w <= 0. || s.clip.h <= 0. {
        return;
    }
    s.paint(b.w * 0.5, b.h * 0.5, b.w * 0.5, b.h * 0.5, 0, 1., |_, _| 1.);
    let t = if a.reduced_motion {
        0.
    } else {
        ((a.now * 30.).floor() / 30.) as f32
    };
    let beat = (0.5 + 0.5 * (TAU * 1.9 * t).sin()).powi(3);
    let level = |share: f32| {
        let ripple = (t * 3.1 + share * 7.).sin();
        (0.18 + 0.6 * beat * (1. - 0.55 * share) + 0.2 * ripple).clamp(0., 1.)
    };
    if style == 0 {
        let colors = palette::colors(a.cfg.accent, a.media.cover.as_ref());
        for (i, center) in [0.22, 0.52, 0.82].into_iter().enumerate() {
            let power = level(i as f32 / 3.);
            s.glow(
                b.w * center,
                b.h,
                b.w * (0.3 + 0.1 * power),
                b.h * (0.4 + 0.45 * power),
                colors[i],
                0.3 + 0.55 * power,
                false,
            );
        }
    }
    if style & STARS != 0 {
        let sky = b.h - if style & MATRIX != 0 { 17. } else { 0. };
        for star in TILE.iter() {
            let twinkle = 0.5 + 0.5 * (t * star.speed + star.phase).sin();
            let glow = star.glow * (1. - 0.6 * twinkle + 0.5 * level(star.share));
            s.dot(
                5. + (b.w - 10.) * star.x,
                5. + (sky - 10.) * star.y,
                star.radius,
                WHITE,
                glow.min(1.),
            );
        }
    }
    if style & MATRIX != 0 {
        matrix(
            &mut s,
            b.w,
            b.h,
            palette::colors(a.cfg.accent, a.media.cover.as_ref()),
            true,
            level,
        );
    }
}

// Rasterize directly into the premultiplied Canvas. The bounded spans avoid
// building a path and a temporary clip mask for every tiny dot, star or halo.
struct Surface<'a> {
    data: &'a mut [u8],
    stride: usize,
    scale: f32,
    alpha: f32,
    bounds: Rect,
    clip: Rect,
    corner: shape::Corner,
}

impl<'a> Surface<'a> {
    fn new(c: &'a mut Canvas<'_>, b: Rect, radius: f32) -> Self {
        let scale = c.scale;
        let device = |r: Rect| {
            rect(
                (r.x + c.x) * scale,
                (r.y + c.y) * scale,
                r.w * scale,
                r.h * scale,
            )
        };
        let bounds = device(b);
        let clip = c.clip.map_or(bounds, device);
        let (w, h) = (c.pix.width() as f32, c.pix.height() as f32);
        let l = bounds.x.max(clip.x).max(0.);
        let t = bounds.y.max(clip.y).max(0.);
        let r = (bounds.x + bounds.w).min(clip.x + clip.w).min(w);
        let bottom = (bounds.y + bounds.h).min(clip.y + clip.h).min(h);
        Self {
            stride: c.pix.width() as usize * 4,
            data: c.pix.data_mut(),
            scale,
            alpha: c.alpha,
            bounds,
            clip: rect(l, t, (r - l).max(0.), (bottom - t).max(0.)),
            corner: shape::Corner::new(bounds, radius * scale),
        }
    }

    fn dot(&mut self, x: f32, y: f32, radius: f32, color: u32, opacity: f32) {
        let r = radius * self.scale;
        if r < 0.5 {
            // Conserve the luminous area of stars smaller than a device pixel.
            self.paint(x, y, radius, radius, color, opacity * PI * r * r, |x, y| {
                (1. - x.abs()).max(0.) * (1. - y.abs()).max(0.)
            });
        } else {
            self.paint(x, y, radius, radius, color, opacity, |x, y| {
                (r + 0.5 - (x * x + y * y).sqrt()).clamp(0., 1.)
            });
        }
    }

    fn glow(&mut self, x: f32, y: f32, rx: f32, ry: f32, color: u32, opacity: f32, aura: bool) {
        let ix = 1. / (rx * self.scale);
        let iy = 1. / (ry * self.scale);
        self.paint(x, y, rx, ry, color, opacity, |x, y| {
            let d = ((x * ix).powi(2) + (y * iy).powi(2)).sqrt();
            if d >= 1. {
                return 0.;
            }
            if !aura {
                return 1. - d;
            }
            const STOPS: [f32; 5] = [1., 0.7, 0.3, 0.07, 0.];
            let at = d * 4.;
            let i = at as usize;
            STOPS[i] + (STOPS[i + 1] - STOPS[i]) * (at - i as f32)
        });
    }

    fn paint(
        &mut self,
        x: f32,
        y: f32,
        rx: f32,
        ry: f32,
        color: u32,
        opacity: f32,
        coverage: impl Fn(f32, f32) -> f32,
    ) {
        let opacity = opacity * self.alpha * 255.;
        if opacity < 0.5 || self.clip.w <= 0. || self.clip.h <= 0. {
            return;
        }
        let b = self.bounds;
        let cx = b.x + x * self.scale;
        let cy = b.y + y * self.scale;
        let (rx, ry) = (rx * self.scale + 0.5, ry * self.scale + 0.5);
        let top = (cy - ry).max(self.clip.y).floor() as usize;
        let bottom = (cy + ry).min(self.clip.y + self.clip.h).ceil() as usize;
        let [_, r, g, blue] = color.to_be_bytes();
        for row in top..bottom.min(self.data.len() / self.stride) {
            let py = row as f32 + 0.5;
            let depth = (py - b.y).min(b.y + b.h - py);
            let inset = self.corner.inset(depth);
            let l = self.clip.x.max(b.x + inset);
            let right = (self.clip.x + self.clip.w).min(b.x + b.w - inset);
            let first = (cx - rx).max(l).floor() as usize;
            let end = ((cx + rx).min(right).ceil() as usize).min(self.stride / 4);
            if end <= first {
                continue;
            }
            let vertical = (py - self.clip.y + 0.5)
                .min(self.clip.y + self.clip.h - py + 0.5)
                .min(1.);
            let start = row * self.stride;
            let span = &mut self.data[start + first * 4..start + end * 4];
            for (offset, dest) in span.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let px = (first + offset) as f32 + 0.5;
                let edge = (px - l + 0.5).min(right - px + 0.5).min(1.);
                let alpha = (coverage(px - cx, py - cy) * opacity * edge * vertical).round() as u8;
                if alpha == 0 {
                    continue;
                }
                let a = u16::from(alpha);
                for (dst, src) in dest.iter_mut().zip([r, g, blue, 255]) {
                    *dst = ((u16::from(src) * a + u16::from(*dst) * (255 - a) + 127) / 255) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glow_separates_bands_and_releases_more_slowly_than_it_attacks() {
        let mut backdrop = Backdrop::default();
        let eq = [1., 1., 0., 0., 0., 0., 0., 0.];
        assert!(backdrop.follow_glow(&eq, true, Some(0.035)));
        let attack = backdrop.patches[0];
        assert!((0.39..0.4).contains(&attack));
        assert_eq!(backdrop.patches[1..], [0.; 3]);
        assert!(backdrop.follow_glow(&[0.; 8], false, Some(0.035)));
        assert!(backdrop.patches[0] > attack * 0.9);
        for _ in 0..100 {
            backdrop.follow_glow(&[0.; 8], false, Some(0.035));
        }
        assert!(!backdrop.follow_glow(&[0.; 8], false, Some(0.035)));
        assert!(backdrop.patches[0] < STILL);
    }

    #[test]
    fn tint_can_change_mid_fade_without_jumping() {
        let mut tint = transition::Fade::default();
        let mut change = |color, at, snap| {
            let mut moving = false;
            let rgb = tint.advance([color; 3], at, 0.45, snap, &mut moving);
            (rgb, moving)
        };
        change(0xff0000, 0., true);
        change(0x0000ff, 0., false);
        assert_eq!(change(0x0000ff, 0.225, false), ([0x800080; 3], true));
        assert_eq!(change(0x00ff00, 0.225, false), ([0x800080; 3], true));
        assert_eq!(change(0x00ff00, 0.7, false), ([0x00ff00; 3], false));
        assert_eq!(change(WHITE, 0.71, true), ([WHITE; 3], false));
    }

    #[test]
    fn sustained_bass_does_not_launch_until_a_new_onset_after_rest() {
        let mut sky = Sky::default();
        for _ in 0..130 {
            sky.tick(1., true, 380., 130., 0.05);
        }
        assert!(sky.meteor.is_none());
        for _ in 0..20 {
            sky.tick(0., true, 380., 130., 0.05);
        }
        sky.tick(1., true, 380., 130., 0.05);
        let meteor = sky.meteor.as_ref().unwrap();
        assert!((190. - meteor.x) * meteor.dx >= 0. && meteor.dy > 0.);
        for _ in 0..15 {
            sky.tick(0., true, 380., 130., 0.05);
        }
        sky.tick(1., true, 380., 130., 0.05);
        assert!(sky.meteor.is_none());
        for _ in 0..160 {
            sky.tick(0., false, 380., 130., 0.05);
        }
        assert!(!sky.tick(0., false, 380., 130., 0.05));
    }

    #[test]
    fn matrix_mirrors_bass_in_the_middle_and_keeps_corner_clearance() {
        let mut data = vec![0; 380 * 176 * 4];
        let bounds = rect(0., 0., 380., 176.);
        let mut s = Surface {
            data: &mut data,
            stride: 380 * 4,
            scale: 1.,
            alpha: 1.,
            bounds,
            clip: bounds,
            corner: shape::Corner::new(bounds, ROUNDING),
        };
        let mut bands = [0.; 16];
        bands[0] = 1.;
        matrix(&mut s, 380., 176., [WHITE; 3], false, |share| {
            band_at(&bands, share)
        });
        let alpha = |x: usize, y: usize| data[(380 * y + x) * 4 + 3];
        assert!(alpha(190, 149) > 200);
        assert_eq!(alpha(182, 169), alpha(197, 169));
        assert!(alpha(182, 169) > 200);
        assert!((18..=22).contains(&alpha(30, 169)));
        assert_eq!(alpha(22, 169), 0);
        assert_eq!(alpha(357, 169), 0);
    }
}
