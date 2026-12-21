#[derive(Clone, Copy, Debug, Default)]
pub struct Spring {
    pub value: f32,
    pub speed: f32,
}

impl Spring {
    pub fn at(value: f32) -> Self {
        Self { value, speed: 0. }
    }
    pub fn tick(&mut self, target: f32, dt: f32) -> bool {
        self.step(target, dt, 300., 24.)
    }
    pub fn step(&mut self, target: f32, dt: f32, k: f32, damping: f32) -> bool {
        let mut remaining = dt.clamp(0., 0.2);
        while remaining > 0. {
            let h = remaining.min(1. / 240.);
            self.speed += ((target - self.value) * k - self.speed * damping) * h;
            self.value += self.speed * h;
            remaining -= h;
        }
        if (target - self.value).abs() < 0.005 && self.speed.abs() < 0.05 {
            *self = Self::at(target);
            false
        } else {
            true
        }
    }
}

#[derive(Debug)]
pub struct Rhythm {
    average: f32,
    strength: f32,
    age: f32,
    side: f32,
    armed: bool,
    sway: Spring,
}
impl Default for Rhythm {
    fn default() -> Self {
        Self {
            average: 0.,
            strength: 0.,
            age: 1.,
            side: -1.,
            armed: true,
            sway: Spring::default(),
        }
    }
}
impl Rhythm {
    pub fn advance(&mut self, bass: f32, dt: f32) -> (f32, f32) {
        self.age += dt;
        let rise = bass - self.average;
        self.average += rise * (1. - (-dt / 0.22).exp());
        self.armed |= rise < 0.04;
        if self.armed && self.age >= 0.24 && bass > 0.36 && rise > 0.12 {
            self.age = 0.;
            self.armed = false;
            self.strength = 0.;
            self.side *= -1.;
        }
        if self.age < 0.09 {
            self.strength = self.strength.max(((bass - 0.52) * 2.6).clamp(0., 1.));
        }
        let target = if self.age > 0.58 {
            0.
        } else {
            self.side * (0.6 + 0.4 * self.strength)
        };
        self.sway.step(target, dt, 65., 14.);
        let nod = if self.age < 0.24 {
            self.strength * (std::f32::consts::PI * self.age / 0.24).sin()
        } else {
            0.
        };
        (nod, self.sway.value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    Tap,
    Pull,
    Skip(i32),
    Cancel,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Grab {
    #[default]
    Held,
    Pull,
    Lean,
}
impl Grab {
    pub fn update(&mut self, dx: f32, dy: f32) {
        if *self == Self::Held && dx.abs().max(dy.abs()) >= 5. {
            *self = if dx.abs() > dy.abs() {
                Self::Lean
            } else {
                Self::Pull
            };
        }
    }
    pub fn release(mut self, dx: f32, dy: f32, vx: f32, vy: f32) -> Gesture {
        self.update(dx, dy);
        let far =
            |d: f32, v: f32, enough: f32| (d >= 12. && v >= 550.) || (d >= enough && v > -275.);
        match self {
            Self::Held => Gesture::Tap,
            Self::Lean if far(dx.abs(), vx * dx.signum(), 40.) => {
                Gesture::Skip(-dx.signum() as i32)
            }
            Self::Pull if far(dy, vy, 42.) => Gesture::Pull,
            _ => Gesture::Cancel,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_and_flick_thresholds() {
        let gesture = |x, y, vx, vy| Grab::Held.release(x, y, vx, vy);
        assert_eq!(gesture(2., 3., 0., 0.), Gesture::Tap);
        assert_eq!(gesture(-40., 2., 0., 0.), Gesture::Skip(1));
        assert_eq!(gesture(15., 1., 560., 0.), Gesture::Skip(-1));
        assert_eq!(gesture(45., 1., -500., 0.), Gesture::Cancel);
        assert_eq!(gesture(0., 42., 0., 0.), Gesture::Pull);
        assert_eq!(gesture(0., -100., 0., 0.), Gesture::Cancel);
    }
    #[test]
    fn captured_axis_does_not_turn_into_a_skip_or_tap() {
        let mut grab = Grab::Held;
        grab.update(3., 5.);
        grab.update(80., 3.);
        assert_eq!(grab.release(80., 3., 900., 0.), Gesture::Cancel);
        assert_eq!(grab.release(0., 0., 0., 0.), Gesture::Cancel);
        assert_eq!(grab.release(100., 45., 0., 0.), Gesture::Pull);
        assert_eq!(Grab::Lean.release(-41., 99., 0., 850.), Gesture::Skip(1));
    }
    #[test]
    fn spring_settles_after_hiccup() {
        let mut x = Spring::at(118.);
        x.tick(380., 10.);
        for _ in 0..100 {
            x.tick(380., 0.016);
        }
        assert_eq!(x.value, 380.);
    }
    #[test]
    fn sustained_input_does_not_repeat_beats() {
        let mut r = Rhythm::default();
        for _ in 0..10 {
            assert_eq!(r.advance(0.22, 0.02), (0., 0.));
        }
        let hit: Vec<_> = (0..50).map(|_| r.advance(0.95, 0.02)).collect();
        assert!(hit.iter().any(|f| f.0 > 0.95));
        assert!(hit[14..].iter().all(|f| f.0 == 0.));
        assert!(hit[15].1 > 0.5);
        for _ in 0..12 {
            r.advance(0.05, 0.02);
        }
        for _ in 0..15 {
            r.advance(0.85, 0.02);
        }
        assert!(r.advance(0.85, 0.02).1 < -0.5);
    }
}
