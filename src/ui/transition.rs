//! Page navigation slides the outgoing content as one piece. Incoming rows share
//! one raster and one timing function for painting, pointer coordinates and hits.
use super::{Canvas, Frame, Hit, Rect, View, rect};
use tiny_skia::{
    FillRule, FilterQuality, Mask, PathBuilder, Pixmap, PixmapPaint, PixmapRef, Transform,
};

// A quick second change starts at the color or opacity actually on screen.
#[derive(Default)]
pub(super) struct Fade<T> {
    from: T,
    to: Option<T>,
    start: f64,
}
pub(super) trait Blend: Copy + PartialEq {
    fn blend(self, end: Self, t: f32) -> Self;
}
impl Blend for u32 {
    fn blend(self, end: Self, t: f32) -> Self {
        super::mix(self, end, t)
    }
}
impl Blend for f32 {
    fn blend(self, end: Self, t: f32) -> Self {
        self + (end - self) * t
    }
}
impl Blend for (u32, f32) {
    fn blend(self, end: Self, t: f32) -> Self {
        (self.0.blend(end.0, t), self.1.blend(end.1, t))
    }
}
impl Blend for [u32; 3] {
    fn blend(self, end: Self, t: f32) -> Self {
        std::array::from_fn(|i| self[i].blend(end[i], t))
    }
}
impl<T: Blend> Fade<T> {
    pub(super) fn moving(&self) -> bool {
        self.to.is_some_and(|to| self.from != to)
    }
    pub(super) fn advance(
        &mut self,
        target: T,
        now: f64,
        duration: f64,
        snap: bool,
        moving: &mut bool,
    ) -> T {
        let current = match self.to {
            None => target,
            Some(_) if snap => target,
            Some(to) if self.from == to || now >= self.start + duration => to,
            Some(to) => self.from.blend(to, ((now - self.start) / duration) as f32),
        };
        if self.to != Some(target) || snap || current == target {
            self.start = now;
            self.from = current;
            self.to = Some(target);
        }
        *moving |= self.moving();
        current
    }
}
impl Fade<f32> {
    #[cfg(windows)]
    pub(super) fn visible(&self) -> bool {
        self.from > 0. || self.to.is_some_and(|value| value > 0.)
    }
}

pub(super) fn direction(previous: Option<View>, view: View) -> f32 {
    fn parent(v: View) -> Option<View> {
        match v {
            View::TimerBig | View::RecordBig => Some(View::Menu),
            View::Karaoke => None,
            _ => v.parent(),
        }
    }
    match previous {
        Some(old) if parent(view) == Some(old) => 1.,
        Some(old) if parent(old) == Some(view) => -1.,
        _ => 0.,
    }
}

pub(super) struct Slide {
    cuts: &'static [f32],
    age: f32,
    direction: f32,
}
impl Slide {
    pub fn new(view: View, height: f32, direction: f32, age: f32) -> Option<Self> {
        if direction == 0. {
            return None;
        }
        let cuts: &[f32] = match view {
            View::Menu => &[36., 76., 116., 156., 196., 236., 276., 316., 356.],
            View::Settings => &[40., 80., 120., 160., 200., 240., 280., 320., 360., 400.],
            View::Modes => &[39., 79., 129., 144., 166., 216., 266.],
            View::Lyrics => &[37., 77., 117., 157., 197., 222.],
            View::Mixer => &[44., 88.],
            View::Weather if height == 234. => &[39., 107., 184.],
            View::Weather => &[39.],
            View::Place => &[79., 122.],
            View::Qr => &[40.],
            View::TimerSet => &[31., 87., 126.],
            View::Update => &[40., 81.],
            _ => &[],
        };
        (age < 0.47 + 0.028 * cuts.len() as f32).then_some(Self {
            cuts,
            age,
            direction,
        })
    }
    fn timing(&self, index: usize) -> (f32, f32) {
        let age = (self.age - 0.05 - index as f32 * 0.028).max(0.);
        let x = self.direction * 56. * (1. - age / 0.42).max(0.).powi(4);
        (x, (age / 0.2).min(1.))
    }
    fn at(&self, y: f32) -> (f32, f32) {
        self.timing(self.cuts.partition_point(|cut| *cut <= y))
    }
    pub fn pointer(&self, (x, y): (f32, f32)) -> Option<(f32, f32)> {
        let (dx, opacity) = self.at(y);
        (opacity > 0.05).then_some((x - dx, y))
    }
    pub fn position_hits(&self, hits: &mut Vec<Hit>, width: f32) {
        hits.retain_mut(|hit| {
            let b = &mut hit.bounds;
            let (dx, opacity) = self.at(b.cy());
            let left = (b.x + dx).max(0.);
            b.w = (b.x + dx + b.w).min(width) - left;
            b.x = left;
            opacity > 0.05 && b.w > 0.
        });
    }
    pub fn paint(&self, c: &mut Canvas<'_>, page: &Pixmap, mask: &Mask) {
        let stride = page.width() as usize * 4;
        let mut start = 0;
        for i in 0..=self.cuts.len() {
            let end = self.cuts.get(i).map_or(page.height(), |y| {
                ((y * c.scale).round() as u32).min(page.height())
            });
            let (dx, opacity) = self.timing(i);
            if opacity > 0. && end > start {
                let pixels = &page.data()[start as usize * stride..end as usize * stride];
                let band = PixmapRef::from_bytes(pixels, page.width(), end - start).unwrap();
                c.pix.draw_pixmap(
                    ((c.x + dx) * c.scale).round() as i32,
                    (c.y * c.scale).round() as i32 + start as i32,
                    band,
                    &PixmapPaint {
                        opacity,
                        ..Default::default()
                    },
                    Transform::identity(),
                    Some(mask),
                );
            }
            start = end;
        }
    }
}

pub(super) fn clip(c: &Canvas<'_>, body: Rect, radius: f32) -> Mask {
    let mut mask = Mask::new(c.pix.width(), c.pix.height()).unwrap();
    let mut path = PathBuilder::new();
    Canvas::outline(
        &mut path,
        rect(1., 1., body.w - 2., body.h - 2.),
        radius - 1.,
    );
    mask.fill_path(
        &path.finish().unwrap(),
        FillRule::Winding,
        true,
        c.transform(),
    );
    mask
}

// The layer is already premultiplied. Blur at a resolution proportional to
// the effect, then reconstruct with bilinear sampling, never blurring the rim.
fn composite(
    c: &mut Canvas<'_>,
    layer: &Pixmap,
    transform: Transform,
    opacity: f32,
    mask: &Mask,
    radius: f32,
) {
    let sigma = radius / 3.;
    let soft;
    let (image, transform) = if sigma >= 0.7 {
        let (w, h) = (layer.width(), layer.height());
        let step = (sigma / 1.4).ceil().max(1.) as u32;
        let (sw, sh) = (w.div_ceil(step), h.div_ceil(step));
        let source =
            image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, h, layer.data()).unwrap();
        let scaled = image::imageops::thumbnail(&source, sw, sh);
        soft = image::imageops::fast_blur(&scaled, sigma / step as f32);
        (
            PixmapRef::from_bytes(soft.as_raw(), sw, sh).unwrap(),
            transform.pre_scale(w as f32 / sw as f32, h as f32 / sh as f32),
        )
    } else {
        (layer.as_ref(), transform)
    };
    c.pix.draw_pixmap(
        0,
        0,
        image,
        &PixmapPaint {
            opacity,
            quality: FilterQuality::Bilinear,
            ..Default::default()
        },
        transform,
        Some(mask),
    );
}

pub(super) fn arrive(c: &mut Canvas<'_>, page: &Pixmap, opacity: f32, mask: &Mask, radius: f32) {
    composite(
        c,
        page,
        Transform::from_translate(c.x * c.scale, c.y * c.scale),
        opacity,
        mask,
        radius * c.scale,
    );
}

pub(super) fn depart(
    c: &mut Canvas<'_>,
    old: &Frame,
    body: Rect,
    mask: &Mask,
    direction: f32,
    age: f32,
    blur: bool,
) {
    let sliding = direction != 0.;
    let opacity = (1. - age / if sliding { 0.15 } else { 0.14 }).max(0.);
    let pinch = if sliding {
        1.
    } else {
        1. - 0.1 * (age / 0.17).powi(2)
    };
    let shift = -direction * 56. * (1. - (std::f32::consts::FRAC_PI_2 * age / 0.19).cos());
    let fit = (body.w / old.width)
        .min(body.h / old.height)
        .clamp(0.5, 1.15);
    let s = c.scale * fit * pinch / old.scale;
    let x = (c.x + body.cx() + shift) * c.scale
        - (old.center as f32 + (old.left + old.width * 0.5) * old.scale) * s;
    let y = (c.y + body.cy()) * c.scale - (old.top as f32 + old.height * old.scale * 0.5) * s;
    let radius = if sliding || !blur {
        0.
    } else {
        12. * old.scale * age / 0.17
    };
    composite(
        c,
        &old.pix,
        Transform::from_row(s, 0., 0., s, x, y),
        opacity,
        mask,
        radius,
    );
}
