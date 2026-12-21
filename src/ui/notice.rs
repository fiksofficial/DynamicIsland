//! The notification can change while the same page stays open. Animate on the
//! notification's clock, not the lifetime of the page.
use super::*;
use crate::app::NoticeKind;

fn piece(age: f32, delay: f32) -> f32 {
    let t = ((age - delay) / 0.16).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Default)]
pub(super) struct VolumeGlyph {
    from: [f32; 4],
    target: [f32; 4],
    start: [f64; 4],
}
impl VolumeGlyph {
    fn at(&self, now: f64) -> [f32; 4] {
        std::array::from_fn(|i| {
            self.from[i] + (self.target[i] - self.from[i]) * piece((now - self.start[i]) as f32, 0.)
        })
    }
    fn update(&mut self, now: f64, volume: f32, muted: bool, snap: bool) -> [f32; 4] {
        let silent = muted || (volume * 100.).round() == 0.;
        let next = [
            !silent,
            !silent && volume >= 0.34,
            !silent && volume >= 0.67,
            silent,
        ]
        .map(|v| u8::from(v) as f32);
        if snap {
            self.from = next;
            self.target = next;
            return next;
        }
        let current = self.at(now);
        if self.target != next {
            self.from = current;
            self.target = next;
            let mut when = now;
            for i in (0..4)
                .rev()
                .filter(|&i| next[i] == 0.)
                .chain((0..4).filter(|&i| next[i] != 0.))
            {
                self.start[i] = when;
                if current[i] != next[i] {
                    when += 0.06;
                }
            }
        }
        current
    }
    pub(super) fn draw(&mut self, c: &mut Canvas<'_>, a: &App, snap: bool) -> bool {
        let master = &a.audio.master;
        let [first, second, third, slash] = self.update(a.now, master.level, master.muted, snap);
        c.status_icon(21., 17., &icons::VOLUME, 16., WHITE, 0., 12.);
        for (i, opacity) in [first, second, third].into_iter().enumerate() {
            if opacity > 0. {
                c.ring(
                    21.,
                    17.,
                    2. + 2.5 * i as f32,
                    0.125,
                    0.25,
                    1.35,
                    WHITE,
                    opacity,
                );
            }
        }
        if slash > 0. {
            c.line(
                15.,
                10.,
                15. + 13. * slash,
                10. + 13. * slash,
                3.1,
                0,
                slash,
            );
            c.line(
                15.,
                10.,
                15. + 13. * slash,
                10. + 13. * slash,
                1.35,
                WHITE,
                1.,
            );
        }
        [first, second, third, slash] != self.target
    }
}

impl Ui<'_, '_> {
    pub(super) fn notice(&mut self) {
        use NoticeKind::*;
        let a = self.a;
        let kind = a.notice.kind;
        let tint = match kind {
            Wifi(true) | Mobile(true) | Wired(true) | Vpn(true) => GREEN,
            Vpn(false) | NoQr => DIM,
            Offline | Recording | RecordError => RED,
            Picking | Qr | Headphones | Speaker => WHITE,
            Wifi(false) | Mobile(false) | Wired(false) | Bell | Warning => ORANGE,
        };
        let key = (kind, a.transient.map(|(_, until)| until));
        if self.m.notice_key != Some(key) {
            self.m.notice_key = Some(key);
            self.m.notice_since = a.now;
        }
        let age = if self.input.dt.is_none() {
            self.m.notice_since = a.now - 2.;
            2.
        } else {
            (a.now - self.m.notice_since) as f32
        };
        let t = age - 0.16;
        self.m.active |= t < match kind {
            Recording | RecordError | Qr | NoQr | Picking => menu_art::DURATION,
            Headphones | Wired(_) | Speaker => 0.46,
            Bell | Warning => 0.,
            _ => 0.28,
        };
        let c = &mut self.c;
        c.rounded(rect(12., 12., 40., 40.), 11., tint, 0.2);
        match kind {
            Bell => {
                let angle = if a.reduced_motion {
                    0.
                } else {
                    player::sway(a.alarm_phase(), 0.8, &[24., -22., 17., -13., 8., -4., 0.])
                };
                for part in [&*icons::BELL, &*icons::CLAPPER] {
                    c.status_icon(32., 32., part, 22., tint, angle, 3.);
                }
            }
            Wifi(_) | Offline => {
                let offline = kind == Offline;
                let show = |delay| if offline { 1. } else { piece(t, delay) };
                c.dot(32., 39., 2., tint, show(0.));
                for i in 1..=2 {
                    c.ring(
                        32.,
                        40.,
                        1.5 + 6. * i as f32,
                        -0.133,
                        0.266,
                        3.2,
                        tint,
                        show(i as f32 * 0.06),
                    );
                }
                if offline {
                    let s = piece(t, 0.);
                    if s > 0. {
                        c.line(23., 23., 23. + 18. * s, 23. + 18. * s, 4.4, 0, s);
                        c.line(23., 23., 23. + 18. * s, 23. + 18. * s, 2., tint, 1.);
                    }
                }
            }
            Vpn(on) => {
                c.status_icon(32., 32., &icons::SHIELD, 22., tint, 0., 12.);
                let share = if on { piece(t, 0.) } else { 1. - piece(t, 0.) };
                let f = (share * 3.).min(1.);
                if f > 0. {
                    c.line(28., 32., 28. + 3. * f, 32. + 3. * f, 2., 0, 1.);
                }
                if f == 1. {
                    let r = (share - 1. / 3.) * 9.;
                    c.line(31., 35., 31. + r, 35. - r, 2., 0, 1.);
                }
            }
            Mobile(_) => {
                for i in 0..4 {
                    let h = 4. + 4. * i as f32;
                    c.rounded(
                        rect(22.5 + i as f32 * 5., 41. - h, 3.5, h),
                        1.3,
                        tint,
                        piece(t, i as f32 * 0.04),
                    );
                }
            }
            Wired(_) | Headphones => {
                let (code, delta) = if kind == Headphones {
                    ('\u{e7f6}', -9.)
                } else {
                    ('\u{e839}', 8.)
                };
                let y = 32. + delta * (1. - player::land(t / 0.46, 0.8));
                c.icon(32., y, code, 22., tint);
            }
            Speaker => {
                let u = (t / 0.46).clamp(0., 1.);
                let size = 22. * (1. - 0.4 * (1. - u).powi(3) * (u * std::f32::consts::TAU).cos());
                c.icon(32., 32., '\u{e7f5}', size, tint);
            }
            Warning => c.icon(32., 32., '\u{e7ba}', 22., tint),
            Recording | RecordError | Picking | Qr | NoQr => {
                let icon = match kind {
                    Recording => '\u{e9d9}',
                    RecordError => '\u{e7c8}',
                    _ => '\u{ed14}',
                };
                c.menu_icon(32., 32., icon, 22., tint, t);
            }
        }
        c.text(64., 21., &a.notice.title, 14., WHITE, 234.);
        c.sub(64., 42., &a.notice.detail, 12., DIM, 234.);
        if a.ringing() || a.notice.target.is_some() {
            self.hit(rect(0., 0., self.w, self.h), Action::Notice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mute_then_quick_reversal_continues_from_the_visible_waves() {
        let mut g = VolumeGlyph::default();
        let loud = g.update(0., 0.8, false, true);
        g.update(0., 0.8, true, false);
        let mid = g.update(0.09, 0.8, true, false);
        assert!(mid[2] < mid[1] && mid[1] < mid[0] && mid[3] == 0.);
        assert_eq!(g.update(0.09, 0.8, false, false), mid);
        assert_eq!(g.update(0.6, 0.8, false, false), loud);
        assert_eq!(g.update(0.7, 0.004, false, true), [0., 0., 0., 1.]);
    }
    #[cfg(windows)]
    #[test]
    fn replacing_a_notice_restarts_the_icon_and_invalidates_old_clicks() {
        let mut r = Renderer::new().unwrap();
        let mut a = App::default();
        a.recording_saved("recording.mkv".into(), 90.);
        let old = r.render(&a, 1.5, Input::default());
        assert_eq!(old.hit((30., 20.)).unwrap().action, Action::Notice);
        a.tick(1.);
        a.message(NoticeKind::Wifi(true), "Дом", "Wi-Fi подключён", false);
        let input = Input {
            dt: Some(0.02),
            ..Default::default()
        };
        let first = r.render(&a, 1.5, input);
        assert!(first.hit((30., 20.)).is_none());
        let ink = |f: &Frame| {
            let x = (f.center as f32 + (f.left + 20.) * f.scale) as u32;
            let y = f.top as u32 + (20. * f.scale) as u32;
            (y..y + 36)
                .flat_map(|row| (x..x + 36).map(move |column| (column, row)))
                .filter(|&(xx, yy)| f.pix.pixel(xx, yy).unwrap().green() > 155)
                .count()
        };
        a.tick(1.26);
        let partial = r.render(&a, 1.5, input);
        a.tick(1.6);
        let full = r.render(&a, 1.5, input);
        assert!(ink(&first) < ink(&partial) && ink(&partial) < ink(&full));
    }
}
