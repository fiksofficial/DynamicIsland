use super::*;

const WIDTH: f32 = 114.;
const HEIGHT: f32 = 16.;
const OPEN: f32 = 28.;

#[derive(Default)]
pub(super) struct Edge {
    shown: Spring,
    pull: Spring,
}
impl Edge {
    pub fn draw(&mut self, fonts: &mut Fonts, scale: f32, input: Input) -> Frame {
        let mut moving = false;
        let down = input.pull.max(0.);
        if let Some(dt) = input.dt {
            moving |= self.shown.step(1., dt, 300., 30.);
            if !input.pressed {
                moving |= self.pull.step(0., dt, 440., 26.);
            }
        } else {
            self.shown = Spring::at(1.);
            self.pull = Spring::default();
        }
        if input.pressed {
            let excess = (down - OPEN).max(0.);
            self.pull = Spring::at(down.min(OPEN) + 96. * (1. - 1. / (1. + 0.9 * excess / 96.)));
        }
        let shown = self.shown.value.clamp(0., 1.);
        let t = (self.pull.value / OPEN).clamp(0., 1.);
        let width = 84. + 24. * t;
        let x = (WIDTH - width) * 0.5;
        let mut c = Canvas::new(fonts, WIDTH, HEIGHT, scale);
        // A nonzero alpha keeps the 114×16 drag target in layered-window hit testing.
        c.pix.fill(rgba(0, 3. / 255.));
        c.alpha = shown * (0.78 + 0.22 * t);
        c.rounded(rect(x, 5., width, 6.), 3., 0, 0.75);
        c.rounded(rect(x + 1., 6., width - 2., 4.), 2., WHITE, 0.94);
        Frame {
            pix: c.pix,
            center: (WIDTH * scale * 0.5).round() as i32,
            top: 0,
            edge_y: Some(((self.pull.value - (1. - shown) * HEIGHT) * scale).round() as i32),
            scale,
            left: -WIDTH * 0.5,
            width: WIDTH,
            height: HEIGHT,
            radius: 3.,
            bubble: None,
            scroll_range: (0., 0.),
            hits: Vec::new(),
            moving,
        }
    }
}

#[cfg(any(windows, test))]
pub(crate) fn release(dx: f32, dy: f32, dragged: bool) -> crate::motion::Gesture {
    use crate::motion::Gesture;
    if dy >= OPEN {
        Gesture::Pull
    } else if !dragged && dx.hypot(dy) < 5. {
        Gesture::Tap
    } else {
        Gesture::Cancel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::Gesture;

    #[test]
    fn horizontal_short_diagonal_and_cancelled_pulls_do_not_open_or_reveal() {
        for (x, y) in [(50., 1.), (0., 14.), (0., 0.), (4., 4.), (1., 27.99)] {
            assert_eq!(release(x, y, true), Gesture::Cancel);
        }
        assert_eq!(release(0., 0., false), Gesture::Tap);
        assert_eq!(release(3., 28., true), Gesture::Pull);
    }

    #[cfg(windows)]
    #[test]
    fn handle_tracks_the_cursor_then_springs_back_without_showing_activity_controls() {
        let mut r = Renderer::new().unwrap();
        let a = preview::sample(View::Media);
        let mut input = Input {
            edge: true,
            ..Default::default()
        };
        let rest = r.render(&a, 1.5, input);
        input.pressed = true;
        input.dt = Some(1. / 60.);
        input.pull = 14.;
        let moving = r.render(&a, 1.5, input);
        assert_eq!(moving.edge_y, Some(21));
        assert!(moving.hits.is_empty() && moving.bubble.is_none());
        let ink = |f: &Frame| {
            f.pix
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 120)
                .count()
        };
        assert!(ink(&moving) > ink(&rest));
        input.pull = 140.;
        assert!(r.render(&a, 1.5, input).edge_y.unwrap() < 140 * 3 / 2);
        input.pressed = false;
        input.pull = 0.;
        for _ in 0..100 {
            let f = r.render(&a, 1.5, input);
            if !f.moving {
                assert_eq!(f.edge_y, Some(0));
                assert_eq!(f.pix.data(), rest.pix.data());
                return;
            }
        }
        panic!("strip never settled");
    }
}
