//! Artwork and meters belong to the pill, not the page fading in or out.
use super::*;
use crate::spectrum::{BAR_ORDER, Equalizer};

#[derive(Default)]
pub(super) struct MediaSpot {
    springs: [Spring; 8],
    scale: Spring,
    visible: bool,
    cover: Option<Arc<Pixmap>>,
    strip: Option<Pixmap>,
    changed: f64,
    direction: f32,
    pub eq: Equalizer,
}
impl MediaSpot {
    pub fn step(
        &mut self,
        a: &App,
        view: View,
        input: &Input,
        pull: f32,
        snap: bool,
        tuning: (f32, f32),
    ) -> bool {
        let target = match view {
            View::Media => [
                7.,
                6. + pull / 2.,
                22.,
                if a.bass_enabled() {
                    bass::INSET - 10.5
                } else {
                    13.
                },
                17. + pull / 2.,
                21.,
                16.,
                0.,
            ],
            View::Toast => [12., 12., 44., 20., 34., 23., 20., 0.],
            View::MediaBig => [20., 20., 64., 22., 52., 38., 26., 1.],
            _ => {
                if self.visible {
                    *self = Self::default();
                }
                return false;
            }
        };
        let dt = input.dt.unwrap_or_default();
        let mut moving = false;
        let fresh = !self.visible || snap;
        self.visible = true;
        for (spring, value) in self.springs.iter_mut().zip(target) {
            if fresh {
                *spring = Spring::at(value);
            } else {
                moving |= spring.step(value, dt, tuning.0, tuning.1);
            }
        }
        let small = view == View::MediaBig && !a.media.playing;
        let scale = if small { 0.85 } else { 1. };
        if fresh {
            self.scale = Spring::at(scale);
        } else if !small && view == View::MediaBig {
            moving |= self.scale.step(scale, dt, 260., 13.);
        } else {
            moving |= self.scale.step(scale, dt, 240., 25.);
        }
        let changed = match (&self.cover, &a.media.cover) {
            (Some(old), Some(new)) => !Arc::ptr_eq(old, new),
            (None, None) => false,
            _ => true,
        };
        if changed || fresh {
            self.direction = if a.direction < 0 && a.now - a.skip_at < 3. {
                -1.
            } else {
                1.
            };
            self.strip = self.cover.as_deref().filter(|_| !fresh).map(|old| {
                let (w, h) = (old.width(), old.height());
                let mut pair = Pixmap::new(2 * w, h).unwrap();
                let first = if self.direction > 0. { 0 } else { w as i32 };
                pair.draw_pixmap(
                    first,
                    0,
                    old.as_ref(),
                    &Default::default(),
                    tiny_skia::Transform::identity(),
                    None,
                );
                if let Some(new) = a.media.cover.as_deref() {
                    let scale = tiny_skia::Transform::from_row(
                        w as f32 / new.width() as f32,
                        0.,
                        0.,
                        h as f32 / new.height() as f32,
                        (w as i32 - first) as f32,
                        0.,
                    );
                    pair.draw_pixmap(0, 0, new.as_ref(), &Default::default(), scale, None);
                }
                pair
            });
            self.cover.clone_from(&a.media.cover);
            self.changed = if fresh { f64::NEG_INFINITY } else { a.now };
        }
        if a.now - self.changed >= 0.46 {
            self.strip = None;
        } else {
            moving = true;
        }
        if a.eq_visible() {
            moving |= self.eq.tick(
                &a.signal,
                a.media.playing,
                self.springs[7].value.clamp(0., 1.),
                view == View::MediaBig && a.cfg.backdrop != 0,
                a.now,
                input.dt,
            );
        } else {
            self.eq = Equalizer::default();
        }
        moving
    }
    pub fn draw(
        &self,
        c: &mut Canvas<'_>,
        a: &App,
        w: f32,
        h: f32,
        pose: &bass::Pose,
        hits: &mut Vec<Hit>,
    ) {
        if !self.visible {
            return;
        }
        let [left, top, art, right, cy, width, height, open] = self.springs.map(|s| s.value);
        let cover_size = art * self.scale.value;
        let inset = (art - cover_size) * 0.5;
        let b = rect(left + inset, top + inset, cover_size, cover_size);
        if b.y + b.h <= h + 1. && b.x + b.w < w {
            let t = ((a.now - self.changed) / 0.46).clamp(0., 1.) as f32;
            let radius = b.w * 0.25;
            let remaining = (1. - t).powi(4);
            if let Some(pair) = &self.strip {
                let offset = if self.direction > 0. {
                    1. - remaining
                } else {
                    remaining
                };
                let alpha = if self.cover.is_some() {
                    1.
                } else {
                    (1. - t * 0.46 / 0.24).max(0.)
                };
                c.picture_region(pair, b, radius, alpha, offset, 2.);
            } else if let Some(cover) = &self.cover {
                let d = b.w * 0.06 * remaining;
                c.picture(
                    cover,
                    rect(b.x + d, b.y + d, b.w - 2. * d, b.h - 2. * d),
                    radius,
                    (t * 0.46 / 0.3).min(1.),
                );
            } else {
                c.rounded(b, radius, mix(0x202027, c.accent, 0.28), 1.);
                c.icon(b.cx(), b.cy(), '\u{e8d6}', b.w * 0.52, WHITE);
            }
            if a.view() == View::MediaBig {
                hits.push(Hit {
                    bounds: b,
                    action: Action::Player(crate::app::Transport::Open),
                });
            }
        }
        let x = w - right - width;
        if cy + height * 0.5 > h || x < 0. {
            return;
        }
        if a.activity_ring() {
            let cx = x + width * 0.5;
            activity(c, &a.activities[0], cx, cy, 19., a);
            hits.push(Hit {
                bounds: rect(cx - 14., cy - 14., 28., 28.),
                action: Action::Open(View::Activities),
            });
        } else if a.eq_visible() {
            let old = c.alpha;
            c.alpha *= 1. - pose.opacity * pose.music;
            if c.alpha > 0.001 {
                self.bars(c, a, x, cy, width, height, open.clamp(0., 1.));
            }
            c.alpha = old;
        }
    }
    fn bars(&self, c: &mut Canvas<'_>, a: &App, mut x: f32, y: f32, w: f32, h: f32, open: f32) {
        let standing = 5. + 3. * open;
        let gap = (w - standing * 3.) / (standing - 1.);
        let color = c.accent;
        let dots = a.cfg.on(Flag::Dots);
        let fit = h / 4.2;
        let part = ((fit.fract() - 0.3) / 0.4).clamp(0., 1.);
        let rows = (fit.floor() + part * part * (3. - 2. * part)).max(1.);
        let pitch = 3. + (h - rows * 3.) / (rows - 1.).max(1.);
        for band in BAR_ORDER {
            let presence = (standing - band as f32).clamp(0., 1.);
            if presence <= 0.001 {
                continue;
            }
            let width = 3. * presence;
            let level = self.eq.levels[band];
            if dots {
                let lit = 1. + level * (rows - 1.);
                let mut yy = y + h * 0.5;
                for j in 0..rows.ceil() as usize {
                    let row = (rows - j as f32).min(1.);
                    let radius = width * row * 0.5;
                    let on = (lit - j as f32).clamp(0., 1.);
                    let head = on * (1. - (lit - j as f32 - 1.).clamp(0., 1.));
                    let alpha = (0.16 + 0.56 * on + 0.28 * head) * presence * row;
                    c.dot(x + width / 2., yy - radius, radius, color, alpha);
                    if head > 0.01 {
                        c.dot(
                            x + width / 2.,
                            yy - radius,
                            radius,
                            WHITE,
                            0.5 * head * presence * row,
                        );
                    }
                    yy -= row * pitch;
                }
            } else {
                let height = width + level * (h - width) * presence;
                c.rounded(
                    rect(x, y - height / 2., width, height),
                    width / 2.,
                    color,
                    (0.55 + 0.45 * level) * presence,
                );
            }
            x += presence * (3. + gap);
        }
    }
}

pub(super) fn activity(
    c: &mut Canvas<'_>,
    task: &crate::activity::Activity,
    x: f32,
    y: f32,
    size: f32,
    a: &App,
) {
    let mut scale = size / 22.;
    if let Some(percent) = task.percent {
        c.arc(x, y, 9.5 * scale, percent as f32 / 100., 2.5 * scale, GREEN);
        scale *= 0.62;
    }
    if !task.download {
        return;
    }
    let t = if a.reduced_motion || task.waiting || task.percent == Some(100) {
        0.
    } else {
        a.now.fract() as f32
    };
    let pulse = |start, peak, end| {
        let u = f32::min((t - start) / (peak - start), (end - t) / (end - peak)).clamp(0., 1.);
        u * u * (3. - 2. * u)
    };
    let tip = -2.9 * pulse(0., 0.27, 0.46) + 3.2 * pulse(0.27, 0.46, 0.74) - pulse(0.46, 0.74, 1.);
    let tail =
        -1.6 * pulse(0., 0.34, 0.53) + 4. * pulse(0.34, 0.53, 0.78) - 0.6 * pulse(0.53, 0.78, 1.);
    let impact = pulse(0.43, 0.535, 0.7) - 0.32 * pulse(0.535, 0.7, 0.92);
    let stretch = (tip - tail) / 11.;
    let point = y + (3. + tip) * scale;
    c.line(
        x,
        y + (-8. + tail) * scale,
        x,
        point,
        2.4 * scale,
        GREEN,
        1.,
    );
    let dx = (1. - 0.5 * stretch) * 5. * scale;
    for s in [-1., 1.] {
        c.line(
            x + s * dx,
            point - (1. + stretch) * 5. * scale,
            x,
            point,
            2.4 * scale,
            GREEN,
            1.,
        );
    }
    let bottom = y + (8. + 1.6 * impact) * scale;
    let w = 8. * (1. + 0.11 * impact) * scale;
    let h = 4. * (1. - 0.22 * impact) * scale;
    let mut tray = tiny_skia::PathBuilder::new();
    tray.move_to(x - w, bottom - h);
    tray.quad_to(x - w, bottom, x - w + scale * 2., bottom);
    tray.line_to(x + w - scale * 2., bottom);
    tray.quad_to(x + w, bottom, x + w, bottom - h);
    c.path(tray, GREEN, 1., 2. * scale);
}
