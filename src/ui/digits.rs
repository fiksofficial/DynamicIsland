//! Keep the stationary suffix fixed when a countdown gains or loses a leading digit.
use super::{Canvas, Face};

#[derive(Default)]
pub(super) struct Counters {
    pub clock: Digits,
    pub timer: Digits,
    pub record: Digits,
    pub shelf: Digits,
    pub setup: Digits,
    pub elapsed: Digits,
    pub remaining: Digits,
    pub volume: Digits,
    pub headset: Digits,
    pub battery: Digits,
    pub weather: Digits,
    pub loading: Digits,
}

#[derive(Default)]
pub(super) struct Digits {
    text: String,
    old: String,
    since: f64,
    down: bool,
    shift: f32,
}

fn number(text: &str) -> Option<u64> {
    text.bytes()
        .filter(u8::is_ascii_digit)
        .fold(None, |n: Option<u64>, b| {
            Some(
                n.unwrap_or_default()
                    .saturating_mul(10)
                    .saturating_add(u64::from(b - b'0')),
            )
        })
}

impl Digits {
    pub fn draw(
        &mut self,
        c: &mut Canvas<'_>,
        now: f64,
        x: f32,
        y: f32,
        value: &str,
        size: f32,
        color: u32,
        width: f32,
        align: f32,
    ) -> bool {
        self.roll(c, now, x, y, value, size, color, width, align, false)
    }
    pub fn setup(&mut self, c: &mut Canvas<'_>, now: f64, x: f32, minutes: i32) -> bool {
        let clip = c.clip;
        let fade = c.fade;
        c.clip = Some(super::rect(x - 117., 31., 234., 56.));
        c.fade = (0., 12.);
        let moving = self.roll(
            c,
            now,
            x,
            58.5,
            &format!("{minutes}:00"),
            38.,
            super::WHITE,
            220.,
            0.5,
            true,
        );
        c.clip = clip;
        c.fade = fade;
        moving
    }
    fn roll(
        &mut self,
        c: &mut Canvas<'_>,
        now: f64,
        x: f32,
        y: f32,
        value: &str,
        size: f32,
        color: u32,
        width: f32,
        align: f32,
        quick: bool,
    ) -> bool {
        if self.text != value {
            if let (Some(a), Some(b)) = (number(&self.text), number(value))
                && a != b
            {
                self.down = a > b;
            }
            // Rapid wheel events retarget an incoming number instead of repeatedly hiding it.
            let retarget = quick
                && !self.old.is_empty()
                && now - self.since < 0.064
                && self.text.len() == value.len();
            if !retarget {
                self.shift = if quick && !self.text.is_empty() {
                    let remaining = (1. - (now - self.since) as f32 / 0.24)
                        .clamp(0., 1.)
                        .powi(3);
                    self.shift * remaining
                        + (c.measure(&self.text, size, Face::Bold)
                            - c.measure(value, size, Face::Bold))
                            * 0.5
                } else {
                    0.
                };
                std::mem::swap(&mut self.old, &mut self.text);
                self.since = now;
            }
            self.text.clear();
            self.text.push_str(value);
        }
        let age = (now - self.since).max(0.) as f32;
        let duration = if quick { 0.245 } else { 0.38 };
        if self.old.is_empty() || age >= duration {
            self.old.clear();
            c.label(x, y, value, size, Face::Bold, color, width, align);
            return false;
        }
        let next_width = c.measure(value, size, Face::Bold);
        if next_width > width || c.measure(&self.old, size, Face::Bold) > width {
            self.old.clear();
            c.label(x, y, value, size, Face::Bold, color, width, align);
            return false;
        }
        let mut right =
            x + next_width * (1. - align) + self.shift * (1. - age / 0.24).max(0.).powi(3);
        let travel =
            (size * if quick { 0.86 } else { 0.5 }).round() * if self.down { 1. } else { -1. };
        let blur = if quick {
            2.5
        } else {
            (size * 0.4).clamp(4., 12.)
        };
        let incoming = (1. - age / duration).powi(3);
        let outgoing = if quick {
            1. - incoming
        } else {
            (age / 0.26).min(1.).powi(3)
        };
        let enter = if quick {
            1. - (1. - age / 0.155).max(0.).powi(2)
        } else {
            (age / 0.26).min(1.)
        };
        let leave = (1. - age / if quick { 0.15 } else { 0.2 }).max(0.);
        let mut before = self.old.chars().rev();
        let mut after = value.chars().rev();
        loop {
            let (old, new) = (before.next(), after.next());
            let Some(ch) = new.or(old) else { break };
            right -= c.fonts.glyph_width(ch, size * c.scale) / c.scale;
            if old == new {
                c.digit(right, y, ch, size, color, 1., 0.);
                continue;
            }
            if let Some(ch) = old
                && leave > 0.
            {
                c.digit(
                    right,
                    y + travel * outgoing,
                    ch,
                    size,
                    color,
                    leave,
                    blur * (1. - leave),
                );
            }
            if let Some(ch) = new
                && enter > 0.
            {
                c.digit(
                    right,
                    y - travel * incoming,
                    ch,
                    size,
                    color,
                    enter,
                    blur * incoming,
                );
            }
        }
        true
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::ui::{Fonts, WHITE};
    #[test]
    fn wheel_reversal_keeps_seconds_in_place_and_lands_on_last_preset() {
        let mut fonts = Fonts::system().unwrap();
        let mut digits = Digits::default();
        let mut draw = |at: f64, n| {
            let mut c = Canvas::new(&mut fonts, 350., 125., 1.);
            let moving = digits.setup(&mut c, at, 175., n);
            (c.pix, moving)
        };
        let (ten, _) = draw(0., 10);
        let (first, moving) = draw(1., 9);
        assert!(moving);
        for (a, b) in ten
            .data()
            .as_chunks::<1400>()
            .0
            .iter()
            .zip(first.data().as_chunks::<1400>().0)
        {
            assert_eq!(&a[175 * 4..], &b[175 * 4..]);
        }
        let (mid, _) = draw(1.045, 8);
        assert_ne!(mid.data(), first.data());
        draw(1.06, 15);
        let (settled, moving) = draw(1.4, 15);
        assert!(!moving);
        let mut expected = Canvas::new(&mut fonts, 350., 125., 1.);
        expected.clip = Some(crate::ui::rect(58., 31., 234., 56.));
        expected.fade = (0., 12.);
        expected.center(175., 58.5, "15:00", 38., WHITE, 220.);
        assert!(
            settled.data() == expected.pix.data(),
            "the last timer selection must finish at rest"
        );
    }
}
