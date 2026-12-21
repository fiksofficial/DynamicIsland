//! Bass only draws the features. The pill still owns the glass, rim and hit area.
use super::{App, Canvas, Input, Mode, Rhythm, Spring, View, WHITE, paint::rgba, rect};
use std::{
    f32::consts::{PI, TAU},
    sync::LazyLock,
};
use tiny_skia::{
    FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder, Point,
    SpreadMode, Stroke, Transform,
};

pub(super) const INSET: f32 = 36.;
const BLUE: u32 = 0x69a6f2;
const PINK: u32 = 0xff77a1;
const YAWN_LEAD: f64 = 1.35;
const GREETING: f64 = 0.65;
const BLINK: f64 = 0.19;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Hidden,
    Alert,
    Idle,
    Playing,
    Paused,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Expression {
    #[default]
    Rest,
    Twitch(f32),
    Look(f32),
    Yawn,
    Dream(f32),
    Enjoy,
    Shake,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Features {
    ear: f32,
    whiskers: f32,
    look: f32,
    yawn: f32,
    squint: f32,
    enjoy: f32,
    shake: f32,
    tint: f32,
}
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
impl Expression {
    fn duration(self) -> f64 {
        match self {
            Self::Rest => 0.,
            Self::Twitch(_) => 0.42,
            Self::Look(_) => 2.45,
            Self::Yawn => 2.,
            Self::Dream(_) => 0.8,
            Self::Enjoy => 1.65,
            Self::Shake => 0.72,
        }
    }
    fn at(self, age: f64) -> Features {
        let mut f = Features::default();
        if age <= 0. || age >= self.duration() {
            return f;
        }
        let t = (age / self.duration()) as f32;
        let window = |start, up, down, end| {
            smooth(f32::min(
                (t - start) / (up - start),
                (end - t) / (end - down),
            ))
        };
        let flick = || window(0., 0.16, 0.19, 0.45) + 0.55 * window(0.46, 0.6, 0.62, 1.);
        match self {
            Self::Rest => (),
            Self::Twitch(side) => f.ear = side * flick(),
            Self::Look(side) => {
                f.look = side * (window(0., 0.17, 0.36, 0.51) - 0.8 * window(0.44, 0.6, 0.82, 1.))
            }
            Self::Yawn => {
                f.yawn = window(0.12, 0.5, 0.61, 0.83);
                f.squint = window(0., 0.32, 0.88, 1.);
            }
            Self::Dream(side) => {
                f.ear = side * flick();
                f.whiskers = side * (t * TAU * 3.).sin() * (t * PI).sin();
            }
            Self::Enjoy => f.enjoy = window(0., 0.18, 0.8, 1.),
            Self::Shake => {
                f.shake = (t * TAU * 3.).sin() * window(0., 0.12, 0.22, 0.82);
                f.tint = window(0., 0.14, 0.32, 1.);
            }
        }
        f
    }
}

#[derive(Default, Clone, Copy)]
struct Pull {
    stack: f32,
    lift: f32,
    zoom: f32,
}
impl Pull {
    fn from_height(h: f32) -> Self {
        let extra = (h - 34.).max(0.);
        let stack = smooth((extra - 6.) / 14.);
        Self {
            stack,
            lift: (extra * 0.85).min(h * 0.19),
            zoom: stack * (extra / 66.).min(1.),
        }
    }
}

#[derive(Default)]
pub(super) struct Bass {
    state: State,
    shown: Spring,
    music: Spring,
    clock: Spring,
    gaze: Spring,
    sleep: Spring,
    pulling: bool,
    nap: f64,
    next_ear: f64,
    next_look: f64,
    next_dream: f64,
    next_enjoy: f64,
    next_blink: f64,
    blink: Option<f64>,
    greet: Option<f64>,
    breathing: Option<f64>,
    last_shake: f64,
    expression: Expression,
    since: f64,
    rhythm: Rhythm,
    pub(super) pose: Pose,
}
#[derive(Clone, Copy, Default)]
pub(super) struct Pose {
    pub(super) opacity: f32,
    pub(super) music: f32,
    clock: f32,
    gaze: f32,
    sleep: f32,
    breath: f32,
    blink: f32,
    smile: f32,
    nod: f32,
    sway: f32,
    pull: Pull,
    features: Features,
}
fn jitter(range: f64) -> f64 {
    rand::random::<f64>() * range
}
fn side() -> f32 {
    if rand::random() { -1. } else { 1. }
}
fn pulse(start: Option<f64>, now: f64, duration: f64) -> f32 {
    let Some(start) = start else { return 0. };
    let t = (now - start) / duration;
    if (0.0..1.).contains(&t) {
        (PI * t as f32).sin()
    } else {
        0.
    }
}
impl Bass {
    fn change(&mut self, state: State, now: f64, economy: bool) {
        if self.state == state {
            return;
        }
        let keep_sleep = self.state == State::Paused && now >= self.nap;
        if self.state == State::Hidden {
            self.next_blink = now + 3.;
        }
        if state == State::Alert && self.state != State::Hidden {
            self.greet = Some(now);
            self.next_blink = now + 4.;
        }
        if state == State::Hidden {
            self.greet = None;
            self.blink = None;
        }
        self.expression = Expression::Rest;
        self.state = state;
        self.nap = match state {
            State::Idle => now + if keep_sleep { 0. } else { 25. },
            State::Paused => now + if economy { 0. } else { YAWN_LEAD },
            _ => f64::INFINITY,
        };
        self.next_ear = now + 3. + jitter(4.);
        self.next_look = now + 7. + jitter(5.);
        self.next_dream = self.nap + 6. + jitter(8.);
        self.next_enjoy = now + 9. + jitter(7.);
    }
    fn choose(&mut self, now: f64, low: f32) {
        if now < self.since + self.expression.duration() {
            return;
        }
        let asleep = now >= self.nap;
        self.expression = if !asleep && now >= self.nap - YAWN_LEAD {
            Expression::Yawn
        } else if asleep && now >= self.next_dream {
            self.next_dream = now + 12. + jitter(16.);
            Expression::Dream(side())
        } else if self.state == State::Idle && now < self.nap - 4. && now >= self.next_look {
            self.next_look = now + 10. + jitter(6.);
            Expression::Look(side())
        } else if self.state == State::Idle && now < self.nap - 2. && now >= self.next_ear {
            self.next_ear = now + 5. + jitter(5.);
            Expression::Twitch(side())
        } else if self.state == State::Playing && now >= self.next_enjoy && low > 0.25 {
            self.next_enjoy = now + 14. + jitter(12.);
            Expression::Enjoy
        } else {
            if !asleep && now >= self.next_blink {
                self.blink = Some(now);
                self.next_blink = now + 4. + jitter(2.);
            }
            Expression::Rest
        };
        self.since = now;
    }
    pub(super) fn step(
        &mut self,
        a: &App,
        input: &Input,
        view: View,
        w: f32,
        h: f32,
        low: f32,
        snap: bool,
    ) -> bool {
        let now = a.now;
        let music = view == View::Media;
        let visible = a.bass_enabled() && (view == View::Idle || music);
        let hovered = input
            .pointer
            .is_some_and(|(x, y)| rect(0., 0., w, h).contains(x, y));
        let state = if !visible {
            State::Hidden
        } else if hovered || input.pull > 0. {
            State::Alert
        } else if !music {
            State::Idle
        } else if a.media.playing {
            State::Playing
        } else {
            State::Paused
        };
        if visible && self.state == State::Hidden && self.shown.value < 0.05 {
            self.music = Spring::at(music as u8 as f32);
        }
        let quiet = a.cfg.mode != Mode::Normal || a.reduced_motion;
        self.change(state, now, quiet);
        if !visible && (snap || !a.bass_enabled() || self.shown.value == 0.) {
            self.shown = Spring::default();
            self.sleep = Spring::default();
            self.gaze = Spring::default();
            self.clock = Spring::default();
            self.rhythm = Rhythm::default();
            self.pose = Pose::default();
            self.breathing = None;
            self.pulling = false;
            return false;
        }
        self.pulling = visible && !music && (input.pull > 0. || (self.pulling && h > 34.));
        let pull = if self.pulling {
            Pull::from_height(h)
        } else {
            Pull::default()
        };
        let dt = input.dt.unwrap_or_default();
        let mut moving = false;
        let mut spring = |s: &mut Spring, target, k, d| {
            if snap {
                *s = Spring::at(target);
            } else {
                moving |= s.step(target, dt, k, d);
            }
            s.value.clamp(0., 1.)
        };
        let shown = spring(&mut self.shown, visible as u8 as f32, 420., 36.);
        let music_target = if visible {
            music as u8 as f32
        } else {
            self.pose.music
        };
        let mut mix = spring(&mut self.music, music_target, 320., 31.);
        if view == View::Idle {
            mix = 1. - (1. - mix).powi(3);
        }
        let sleep = spring(&mut self.sleep, (now >= self.nap) as u8 as f32, 150., 24.);
        let clock = spring(
            &mut self.clock,
            (visible && hovered && !music) as u8 as f32,
            340.,
            30.,
        )
        .max(pull.stack);
        let gaze = input
            .pointer
            .filter(|_| visible && hovered)
            .map_or(0., |(x, _)| (2. * x / w - 1.).clamp(-1., 1.));
        spring(&mut self.gaze, gaze, 250., 28.);
        let opacity = shown
            * ((w - 64.) / 42.).clamp(0., 1.)
            * if self.pulling {
                1.
            } else {
                ((54. - h) / 20.).clamp(0., 1.)
            };
        let awake = visible && !a.activity_ring() && !quiet;
        if awake {
            self.choose(now, low);
            if a.shake_until > now
                && self.last_shake != a.shake_until
                && music
                && opacity > 0.85
                && mix > 0.95
            {
                self.last_shake = a.shake_until;
                self.expression = Expression::Shake;
                self.since = now;
            }
        } else {
            self.expression = Expression::Rest;
        }
        let (nod, sway) = if awake && music && a.media.playing {
            self.rhythm.advance(low, dt)
        } else {
            self.rhythm = Rhythm::default();
            (0., 0.)
        };
        let breath = if awake && sleep > 0.95 {
            let start = *self.breathing.get_or_insert(now);
            0.525 * (((now - start) * std::f64::consts::TAU / 3.7).cos() as f32 - 1.)
        } else {
            self.breathing = None;
            0.
        };
        self.pose = Pose {
            opacity,
            music: mix,
            clock,
            gaze: self.gaze.value,
            sleep,
            breath,
            nod,
            sway,
            pull,
            blink: if awake {
                pulse(self.blink, now, BLINK)
            } else {
                0.
            },
            smile: if a.reduced_motion {
                0.
            } else {
                pulse(self.greet, now, GREETING)
            },
            features: self.expression.at(now - self.since),
        };
        moving
            || visible
                && !a.reduced_motion
                && (self.greet.is_some_and(|t| now < t + GREETING)
                    || awake
                        && (now < self.since + self.expression.duration()
                            || self.blink.is_some_and(|t| now < t + BLINK)))
    }
    pub(super) fn breathing(&self) -> bool {
        self.breathing.is_some()
    }
}

// Local vector paths are constant; transforms place them in the current DPI-scaled pill.
fn geometry(build: impl FnOnce(&mut PathBuilder)) -> Path {
    let mut p = PathBuilder::new();
    build(&mut p);
    p.finish().unwrap()
}
static EAR: LazyLock<Path> = LazyLock::new(|| {
    geometry(|p| {
        p.move_to(-14., 0.5);
        p.line_to(-2., -7.25);
        p.quad_to(0.4, -8.45, 1., -6.5);
        p.line_to(3.5, 0.5);
    })
});
static INNER: LazyLock<Path> = LazyLock::new(|| {
    geometry(|p| {
        p.move_to(-8., 0.2);
        p.line_to(-1.2, -4.5);
        p.line_to(0.5, 0.2);
        p.close();
    })
});
static MOUTH: LazyLock<Path> = LazyLock::new(|| {
    geometry(|p| {
        p.move_to(-4.3, 6.);
        p.quad_to(-2.15, 9.2, 0., 6.);
        p.quad_to(2.15, 9.2, 4.3, 6.);
    })
});
static HEART: LazyLock<Path> = LazyLock::new(|| {
    geometry(|p| {
        p.move_to(0., 3.);
        p.cubic_to(-8., -2., -3., -6., 0., -3.);
        p.cubic_to(3., -6., 8., -2., 0., 3.);
        p.close();
    })
});
fn lids(y: f32) -> Path {
    geometry(|p| {
        p.move_to(-14., 0.);
        p.quad_to(-10., y, -6., 0.);
        p.move_to(6., 0.);
        p.quad_to(10., y, 14., 0.);
    })
}
static CLOSED: LazyLock<Path> = LazyLock::new(|| lids(4.5));
static HAPPY: LazyLock<Path> = LazyLock::new(|| lids(-5.));
static DOT: LazyLock<Path> = LazyLock::new(|| PathBuilder::from_circle(0., 0., 1.).unwrap());
fn gradient(top: f32, bottom: f32, from: u32, to: u32, alpha: f32) -> Paint<'static> {
    let shader = LinearGradient::new(
        Point::from_xy(0., top),
        Point::from_xy(0., bottom),
        vec![
            GradientStop::new(0., rgba(from, alpha)),
            GradientStop::new(1., rgba(to, alpha)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    Paint {
        shader,
        ..Default::default()
    }
}
fn solid(color: u32, alpha: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(rgba(color, alpha));
    p
}
fn draw(c: &mut Canvas<'_>, path: &Path, ts: Transform, color: &Paint<'_>, width: f32) {
    if width > 0. {
        let style = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        c.pix.stroke_path(path, color, &style, ts, None);
    } else {
        c.pix.fill_path(path, color, FillRule::Winding, ts, None);
    }
}
impl Pose {
    pub(super) fn clock(
        &self,
        c: &mut Canvas<'_>,
        a: &App,
        w: f32,
        h: f32,
        digits: &mut super::digits::Digits,
    ) -> bool {
        let mut x = w * 0.5;
        let old = c.alpha;
        if a.bass_enabled() {
            x += (-25. + 4. * self.clock) * (1. - self.pull.stack);
            c.alpha *= ((self.clock - 0.7) / 0.3).clamp(0., 1.);
        }
        let moving = c.alpha > 0.
            && digits.draw(
                c,
                a.now,
                x,
                h * 0.5 - 0.5 + self.pull.lift,
                &a.clock,
                13.5 * (1. + self.pull.zoom),
                WHITE,
                110.,
                0.5,
            );
        c.alpha = old;
        moving
    }
    pub(super) fn draw(
        &self,
        c: &mut Canvas<'_>,
        w: f32,
        h: f32,
        gap: f32,
        eq: &[f32; 8],
        a: &App,
    ) {
        if self.opacity <= 0.001 || w < 64. {
            return;
        }
        let half = w * 0.5;
        let music = self.music;
        let clock = self.clock * (1. - music);
        let playing = music * (1. - self.sleep);
        let g = self.features;
        let origin = c.transform().pre_translate(half, 0.);
        let alpha = self.opacity * c.alpha;
        let accent = c.accent;
        let room = (gap - 1.4).clamp(0., 19.);
        if room > 1. {
            let edge = gradient(-8., 0.5, 0xd3e2f9, 0x455477, alpha);
            for side in [-1., 1.] {
                let flick = f32::max(0., side * g.ear);
                let band = eq[if side < 0. { 0 } else { 4 }];
                let fold = (0.42 * self.sleep
                    + 0.09 * self.smile
                    + 0.56 * g.yawn
                    + 0.32 * playing * (1. - band)
                    + 0.38 * flick
                    + if side > 0. { 0.17 * self.blink } else { 0. })
                .min(0.86);
                let height = room * (1. - fold);
                let tip = half * 0.58 + 4. * fold + 2. * flick + side * 2. * g.shake;
                let ts = origin
                    .pre_translate(side * tip, 0.)
                    .pre_scale(side * (10. + 0.5 * height) / 14., height / 8.);
                draw(c, &EAR, ts, &solid(0, alpha), 0.);
                draw(c, &EAR, ts, &edge, 0.95);
                draw(
                    c,
                    &INNER,
                    ts,
                    &solid(if music > 0.5 { accent } else { BLUE }, 0.78 * alpha),
                    0.,
                );
                if g.tint > 0. {
                    draw(
                        c,
                        &INNER,
                        ts,
                        &solid(
                            if accent >> 16 > accent & 255 {
                                BLUE
                            } else {
                                PINK
                            },
                            0.78 * alpha * g.tint,
                        ),
                        0.,
                    );
                }
            }
        }
        if a.activity_ring() {
            return;
        }
        let look = g.look * (1. - clock);
        let sway = playing * self.sway;
        let nod = playing * self.nod;
        let x = (music * (half - INSET) + 23. * clock + 2.3 * self.gaze) * (1. - self.pull.stack)
            + 3.4 * look
            + 1.8 * sway
            + 2.4 * g.shake;
        let y =
            h * 0.5 - 1.5 + self.sleep - self.pull.lift + 3.1 * nod - 1.2 * g.yawn + self.breath;
        let size = 1. - 0.19 * clock * (1. - self.pull.stack) - 0.05 * music + 0.3 * self.pull.zoom;
        let face = origin
            .pre_translate(x, y)
            .pre_rotate(6. * look + 3.2 * sway + 8. * g.shake)
            .pre_scale(size, size * (1. - 0.12 * nod));
        let sleepy = self.sleep.max(g.squint);
        let happy = self.smile.max(g.enjoy);
        let shut = sleepy.max(happy);
        let open = (1. - 1.9 * shut).max(0.) * (1. - 0.86 * self.blink);
        if shut > 0.3 {
            draw(
                c,
                if sleepy > happy { &CLOSED } else { &HAPPY },
                face,
                &solid(WHITE, alpha * ((shut - 0.3) * 3.2).min(1.)),
                2.15,
            );
        }
        if g.yawn < 1. {
            draw(c, &MOUTH, face, &solid(WHITE, alpha * (1. - g.yawn)), 1.65);
        }
        if g.yawn > 0. {
            let dy = 4.1 * g.yawn;
            if let Some(oval) = tiny_skia::Rect::from_xywh(-3.2, 6. - dy, 6.4, 2. * dy)
                .and_then(PathBuilder::from_oval)
            {
                draw(c, &oval, face, &solid(WHITE, alpha * g.yawn), 1.65);
            }
        }
        let whiskers = geometry(|p| {
            for s in [-1., 1.] {
                let twitch = 2.1 * s * g.whiskers;
                p.move_to(18. * s, 2.);
                p.line_to(22. * s, 1. + twitch);
                p.move_to(18. * s, 5.);
                p.line_to(21.5 * s, 6. + twitch);
            }
        });
        draw(c, &whiskers, face, &solid(WHITE, alpha * 0.62), 1.25);
        if open >= 0.08 {
            let dots = music > 0.5 && a.cfg.on(super::Flag::Dots);
            let ink = if music > 0.5 {
                solid(accent, alpha)
            } else {
                gradient(-0.5, 0.5, WHITE, 0x90d4ff, alpha)
            };
            for (side, bands) in [(-1., [1, 0, 3]), (1., [2, 0, 4])] {
                for (n, band) in bands.into_iter().enumerate() {
                    let rest = if n == 1 { 11. } else { 5.5 };
                    let height = (rest + music * (3. + 11. * eq[band] - rest)) * open;
                    let ts = face.pre_translate(side * (10. + 3.8 * (n as f32 - 1.)), 0.);
                    if dots {
                        let count = (height / 3.4).round().max(1.) as usize;
                        for i in 0..count {
                            let yy = (i as f32 - (count - 1) as f32 * 0.5) * 3.4;
                            draw(
                                c,
                                &DOT,
                                ts.pre_translate(0., yy)
                                    .pre_scale(1.3, 1.3_f32.min(height * 0.5)),
                                &ink,
                                0.,
                            );
                        }
                    } else {
                        let ry = (1.35 / height).min(0.5);
                        let bar = geometry(|p| {
                            p.move_to(-1.35, -0.5 + ry);
                            p.cubic_to(
                                -1.35,
                                -0.5 - ry * 0.333,
                                1.35,
                                -0.5 - ry * 0.333,
                                1.35,
                                -0.5 + ry,
                            );
                            p.line_to(1.35, 0.5 - ry);
                            p.cubic_to(
                                1.35,
                                0.5 + ry * 0.333,
                                -1.35,
                                0.5 + ry * 0.333,
                                -1.35,
                                0.5 - ry,
                            );
                            p.close();
                        });
                        draw(c, &bar, ts.pre_scale(1., height), &ink, 0.);
                    }
                }
            }
        }
        if self.smile > 0.15 {
            draw(
                c,
                &HEART,
                face.pre_translate(20., -5. - 2. * self.smile),
                &solid(PINK, alpha * self.smile),
                0.,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Flag;
    fn island() -> App {
        let mut a = App::default();
        a.cfg.set(Flag::Bass, true);
        a
    }
    fn step(bass: &mut Bass, a: &mut App, time: f64, input: Input) {
        a.tick(time);
        let view = a.view();
        bass.step(
            a,
            &input,
            view,
            if view == View::Media { 210. } else { 118. },
            34.,
            0.8,
            input.dt.is_none(),
        );
    }
    #[test]
    fn nap_wakes_to_a_greeting_then_restarts_after_leave() {
        let mut a = island();
        let mut b = Bass::default();
        let idle = Input::default();
        step(&mut b, &mut a, 0., idle);
        b.next_ear = 6.;
        step(&mut b, &mut a, 3., idle);
        step(&mut b, &mut a, 3.095, idle);
        assert!(b.pose.blink > 0.99);
        step(&mut b, &mut a, 23.66, idle);
        step(&mut b, &mut a, 24.76, idle);
        assert!(b.pose.features.yawn > 0.99 && b.pose.sleep == 0.);
        step(&mut b, &mut a, 25.01, idle);
        assert_eq!(b.pose.sleep, 1.);
        step(&mut b, &mut a, 26.86, idle);
        assert!(b.pose.breath < -1.);
        let dream = b.next_dream;
        step(&mut b, &mut a, dream, idle);
        step(&mut b, &mut a, dream + 0.15, idle);
        assert!(b.pose.features.ear.abs() > 0.9 && b.pose.features.whiskers.abs() > 0.1);
        let hover = Input {
            pointer: Some((4., 17.)),
            ..idle
        };
        step(&mut b, &mut a, 45., hover);
        step(&mut b, &mut a, 45.325, hover);
        assert!(b.pose.smile > 0.99 && b.pose.gaze < -0.9 && b.pose.clock == 1.);
        assert_eq!(b.pose.sleep, 0.);
        step(&mut b, &mut a, 46., hover);
        assert_eq!(b.pose.smile, 0.);
        step(&mut b, &mut a, 47., idle);
        assert_eq!(b.nap, 72.);
        assert_eq!(b.pose.clock, 0.);
    }
    #[test]
    fn music_shakes_after_toast_then_paused_face_stays_asleep_in_idle() {
        let mut a = island();
        let mut b = Bass::default();
        let idle = Input::default();
        a.media.title = "A".into();
        a.media.playing = true;
        step(&mut b, &mut a, 0., idle);
        let mut next = a.media.clone();
        next.title = "B".into();
        a.set_media(next);
        step(&mut b, &mut a, 1., idle);
        assert_eq!(b.pose.opacity, 0.);
        step(&mut b, &mut a, 3.3, idle);
        step(&mut b, &mut a, 3.48, idle);
        assert!(b.pose.features.tint > 0.99 && b.pose.features.shake < -0.9);
        step(&mut b, &mut a, 4.1, idle);
        assert_eq!(b.pose.features, Features::default());
        let enjoy = b.next_enjoy;
        step(&mut b, &mut a, enjoy, idle);
        step(&mut b, &mut a, enjoy + 0.6, idle);
        assert!(b.pose.features.enjoy > 0.99 && b.pose.smile == 0.);
        a.media.playing = false;
        step(&mut b, &mut a, 22., idle);
        step(&mut b, &mut a, 23.1, idle);
        assert!(b.pose.features.yawn > 0.99);
        step(&mut b, &mut a, 23.4, idle);
        assert_eq!((b.pose.sleep, b.pose.nod, b.pose.sway), (1., 0., 0.));
        step(&mut b, &mut a, 55., idle);
        assert_eq!(a.view(), View::Idle);
        assert_eq!((b.pose.music, b.pose.sleep), (0., 1.));
    }
    #[test]
    fn game_hides_and_economy_sleeps_without_wasapi_dancing() {
        let mut a = island();
        let mut b = Bass::default();
        a.media.title = "Song".into();
        a.last_played = 0.;
        a.cfg.mode = Mode::Economy;
        step(&mut b, &mut a, 1., Input::default());
        assert_eq!(b.pose.sleep, 1.);
        assert!(!b.breathing());
        a.cfg.mode = Mode::Game;
        step(&mut b, &mut a, 2., Input::default());
        assert_eq!(b.pose.opacity, 0.);
        assert!(!a.eq_visible());
    }
    #[test]
    fn look_reverses_and_cancelled_pull_restores_the_face() {
        let look = Expression::Look(1.);
        assert!(look.at(0.6).look > 0. && look.at(1.7).look < 0.);
        assert_eq!(look.at(2.45), Features::default());
        let mut a = island();
        let mut b = Bass::default();
        let pull = Input {
            pull: 50.,
            ..Input::default()
        };
        for height in [54., 100., 130.] {
            b.step(&a, &pull, View::Idle, 144., height, 0., true);
            assert!(b.pose.pull.stack == 1. && b.pose.pull.zoom > 0. && b.pose.clock == 1.);
        }
        b.step(&a, &Input::default(), View::Idle, 144., 65., 0., true);
        assert_eq!(b.pose.pull.stack, 1.);
        step(&mut b, &mut a, 1., Input::default());
        assert_eq!((b.pose.pull.stack, b.pose.clock), (0., 0.));
    }
    #[cfg(windows)]
    #[test]
    fn ear_bands_motion_and_lyrics_have_disjoint_pixel_regions() {
        use crate::ui::paint::Fonts;
        let mut fonts = Fonts::system().unwrap();
        let mut a = island();
        a.forced = Some(View::Media);
        let mut frame = |pose: Pose, gap: f32, eq: [f32; 8], a: &App| {
            let mut c = Canvas::new(&mut fonts, 210., 60., 1.);
            c.y = 24.;
            pose.draw(&mut c, 210., 34., gap, &eq, a);
            c.pix
        };
        let region = |p: &tiny_skia::Pixmap, left: usize, top: usize, w: usize, h: usize| {
            p.data()
                .as_chunks::<840>()
                .0
                .iter()
                .skip(top)
                .take(h)
                .flat_map(|row| row[left * 4..(left + w) * 4].iter().copied())
                .collect::<Vec<_>>()
        };
        let idle = Pose {
            opacity: 1.,
            ..Pose::default()
        };
        let music = Pose { music: 1., ..idle };
        let blank = [0.; 8];
        let left = |p: &tiny_skia::Pixmap| region(p, 0, 12, 105, 12);
        let right = |p: &tiny_skia::Pixmap| region(p, 105, 12, 105, 12);
        let silent = frame(music, 8., blank, &a);
        let mut low = blank;
        low[0] = 1.;
        let mut high = blank;
        high[4] = 1.;
        let bass = frame(music, 8., low, &a);
        let treble = frame(music, 8., high, &a);
        assert!(left(&silent) != left(&bass) && right(&silent) == right(&bass));
        assert!(left(&silent) == left(&treble) && right(&silent) != right(&treble));
        let shake = Pose {
            nod: 1.,
            sway: -1.,
            gaze: -1.,
            features: Expression::Shake.at(0.18),
            ..music
        };
        let dancing = frame(shake, 8., low, &a);
        assert!(region(&dancing, 0, 27, 145, 28).iter().all(|v| *v == 0));
        assert!(
            right(&dancing)
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0].saturating_sub(p[1]) > 30)
        );
        let face = |p: &tiny_skia::Pixmap| region(p, 150, 29, 48, 24);
        assert!(face(&silent) != face(&dancing));
        a.activities.push(Default::default());
        a.cfg.set(Flag::Activities, true);
        assert!(face(&frame(music, 8., low, &a)).iter().all(|v| *v == 0));
        a.forced = Some(View::Idle);
        for gap in [0, 2, 8, 18] {
            let p = frame(idle, gap as f32, blank, &a);
            assert!(region(&p, 0, 0, 210, 24 - gap).iter().all(|v| *v == 0));
        }
        let rest = frame(idle, 8., blank, &a);
        let twitch = frame(
            Pose {
                features: Expression::Twitch(-1.).at(0.07),
                ..idle
            },
            8.,
            blank,
            &a,
        );
        assert!(left(&rest) != left(&twitch) && right(&rest) == right(&twitch));
        let yawn = frame(
            Pose {
                features: Expression::Yawn.at(1.1),
                ..idle
            },
            8.,
            blank,
            &a,
        );
        assert!(left(&rest) != left(&yawn) && region(&yawn, 102, 47, 6, 4).iter().any(|v| *v > 0));
        let smile = frame(
            Pose {
                smile: 1.,
                clock: 1.,
                gaze: -1.,
                ..idle
            },
            8.,
            blank,
            &a,
        );
        assert!(region(&smile, 62, 31, 44, 20).iter().all(|v| *v == 0));
        assert!(
            region(&smile, 134, 27, 14, 14)
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0].saturating_sub(p[1]) > 30)
        );
    }
}
