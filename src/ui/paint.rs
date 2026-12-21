//! A small, DPI-aware premultiplied RGBA drawing surface shared by the overlay and snapshot tests.
#![allow(clippy::too_many_arguments)]
use ab_glyph::{Font, FontArc, ScaleFont, point};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};
use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_segmentation::UnicodeSegmentation;

pub const WHITE: u32 = 0xffffff;
pub const SECOND: u32 = 0xb8b8bf;
pub const DIM: u32 = 0x9999a1;
pub const MUTED: u32 = 0x76767d;
pub const CHIP: u32 = 0x202024;
pub const RED: u32 = 0xff453a;
pub const GREEN: u32 = 0x30d158;
pub const ORANGE: u32 = 0xff9f0a;
pub const BLUE: u32 = 0x64d2ff;
pub const VIOLET: u32 = 0x7d7aff;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn cx(self) -> f32 {
        self.x + self.w * 0.5
    }
    pub fn cy(self) -> f32 {
        self.y + self.h * 0.5
    }
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0., 1.);
    let channel = |n: u32| {
        (((a >> n & 255) as f32 * (1. - t) + (b >> n & 255) as f32 * t).round() as u32) << n
    };
    channel(0) | channel(8) | channel(16)
}
pub(super) fn rgba(c: u32, alpha: f32) -> Color {
    Color::from_rgba8(
        (c >> 16) as u8,
        (c >> 8) as u8,
        c as u8,
        (255. * alpha.clamp(0., 1.)).round() as u8,
    )
}

struct Glyph {
    mask: Vec<u8>,
    x: i32,
    y: i32,
    w: usize,
    advance: f32,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Regular,
    Bold,
    Icon,
}
pub struct Fonts {
    faces: Vec<FontArc>,
    cache: HashMap<(Face, char, u16), Arc<Glyph>>,
}
impl Fonts {
    pub fn system() -> Result<Self, String> {
        let folder = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:/Windows"))
            .join("Fonts");
        let load = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| {
                    let data = std::fs::read(folder.join(name)).ok()?;
                    FontArc::try_from_vec(data).ok()
                })
                .ok_or_else(|| format!("Не удалось загрузить {}", names[0]))
        };
        let faces = vec![
            load(&["segoeui.ttf", "arial.ttf"])?,
            load(&["seguisb.ttf", "arialbd.ttf"])?,
            load(&["SegoeIcons.ttf", "segmdl2.ttf", "seguisym.ttf"])?,
        ];
        Ok(Self {
            faces,
            cache: HashMap::new(),
        })
    }
    pub(super) fn glyph_width(&mut self, ch: char, size: f32) -> f32 {
        self.glyph(Face::Bold, ch, size).advance
    }
    pub(super) fn measure(&mut self, text: &str, size: f32, face: Face, scale: f32) -> f32 {
        text.chars()
            .map(|c| self.glyph(face, c, size * scale).advance)
            .sum::<f32>()
            / scale
    }
    pub(super) fn wrap(
        &mut self,
        text: &str,
        size: f32,
        face: Face,
        scale: f32,
        width: f32,
    ) -> Vec<String> {
        let mut rows = vec![];
        let mut start = 0;
        let mut prev = 0;
        let mut used = 0.;
        for (end, kind) in linebreaks(text) {
            // Spaces count between runs, never against the right edge of a row.
            let run = &text[prev..end];
            let word = run.trim_end();
            let w = self.measure(word, size, face, scale);
            if start < prev && used + w > width {
                rows.push(text[start..prev].trim_end().to_owned());
                start = prev;
                used = 0.;
            }
            if word.is_empty() && start == prev {
                start = end;
            } else if w > width {
                // Only break inside an unbreakable run if it cannot fit by itself.
                for (i, cluster) in word.grapheme_indices(true) {
                    let advance = self.measure(cluster, size, face, scale);
                    if used + advance > width && start < prev + i {
                        rows.push(text[start..prev + i].to_owned());
                        start = prev + i;
                        used = 0.;
                    }
                    used += advance;
                }
            } else {
                used += w;
            }
            if kind == BreakOpportunity::Mandatory {
                if start < end {
                    rows.push(text[start..end].trim_end().to_owned());
                }
                start = end;
                used = 0.;
            } else if start < end {
                used += self.measure(&run[word.len()..], size, face, scale);
            }
            prev = end;
        }
        rows
    }
    fn glyph(&mut self, face: Face, c: char, px: f32) -> Arc<Glyph> {
        let key = (face, c, (px * 4.).round().clamp(4., 1024.) as u16);
        if let Some(g) = self.cache.get(&key) {
            return g.clone();
        }
        if self.cache.len() >= 4096 {
            self.cache.clear();
        }
        let mut font = &self.faces[face as usize];
        if font.glyph_id(c).0 == 0 && face != Face::Icon {
            if self.faces.len() == 3 {
                let folder = std::env::var_os("WINDIR")
                    .map(PathBuf::from)
                    .unwrap_or_default()
                    .join("Fonts");
                let extra = ["msyh.ttc", "arialuni.ttf", "seguisym.ttf"]
                    .iter()
                    .find_map(|s| FontArc::try_from_vec(std::fs::read(folder.join(s)).ok()?).ok());
                self.faces
                    .push(extra.unwrap_or_else(|| self.faces[0].clone()));
            }
            font = &self.faces[3];
        }
        let scale = key.2 as f32 * 0.25 * font.height_unscaled()
            / font.units_per_em().unwrap_or(font.height_unscaled());
        let sf = font.as_scaled(scale);
        let id = font.glyph_id(c);
        let mut mask = vec![];
        let (mut x, mut y, mut w) = (0, 0, 0);
        let g = id.with_scale_and_position(scale, point(0., 0.));
        if let Some(outline) = font.outline_glyph(g) {
            let bounds = outline.px_bounds();
            x = bounds.min.x as i32;
            y = bounds.min.y as i32;
            w = bounds.width() as usize;
            mask.resize(w * bounds.height() as usize, 0);
            outline.draw(|i, j, a| mask[j as usize * w + i as usize] = (a * 255.).round() as u8);
            if face == Face::Icon {
                y = -(bounds.height() * 0.5).round() as i32;
            } else {
                y += ((sf.ascent() + sf.descent()) * 0.5).round() as i32;
            }
        }
        let g = Arc::new(Glyph {
            mask,
            x,
            y,
            w,
            advance: sf.h_advance(id),
        });
        self.cache.insert(key, g.clone());
        g
    }
}

#[cfg(all(test, windows))]
#[test]
fn wrapping_keeps_punctuation_and_graphemes_with_their_text() {
    let mut fonts = Fonts::system().unwrap();
    for (face, size) in [(Face::Regular, 12.5), (Face::Bold, 19.)] {
        for scale in [1., 1.25, 1.5, 2.] {
            let width = fonts.measure("активным окном", size, face, scale) + 0.1;
            assert_eq!(
                fonts.wrap("активным окном.", size, face, scale, width),
                ["активным", "окном."]
            );
            assert_eq!(
                fonts.wrap("активным окном  \r\nснова", size, face, scale, width),
                ["активным окном", "снова"]
            );
            let cluster = "и\u{301}";
            let width = fonts.measure(cluster, size, face, scale) - 0.1;
            assert_eq!(
                fonts.wrap(&cluster.repeat(3), size, face, scale, width),
                [cluster; 3]
            );
        }
    }
}

pub struct Canvas<'a> {
    pub pix: Pixmap,
    pub fonts: &'a mut Fonts,
    pub scale: f32,
    pub x: f32,
    pub y: f32,
    pub alpha: f32,
    pub accent: u32,
    pub clip: Option<Rect>,
    pub fade: (f32, f32),
}
impl<'a> Canvas<'a> {
    pub fn new(fonts: &'a mut Fonts, width: f32, height: f32, scale: f32) -> Self {
        Self::reuse(fonts, width, height, scale, None)
    }
    pub(super) fn reuse(
        fonts: &'a mut Fonts,
        width: f32,
        height: f32,
        scale: f32,
        previous: Option<Pixmap>,
    ) -> Self {
        let size = |d: f32| (d * scale).ceil().clamp(1., 4096.) as u32;
        let (w, h) = (size(width), size(height));
        let pix = if let Some(mut pix) = previous.filter(|p| p.width() == w && p.height() == h) {
            pix.data_mut().fill(0);
            pix
        } else {
            Pixmap::new(w, h).expect("bounded surface")
        };
        Self {
            pix,
            fonts,
            scale,
            x: 0.,
            y: 0.,
            alpha: 1.,
            accent: WHITE,
            clip: None,
            fade: (0., 0.),
        }
    }
    fn paint(&self, col: u32, alpha: f32) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(rgba(col, alpha * self.alpha));
        p
    }
    pub(super) fn transform(&self) -> Transform {
        Transform::from_row(
            self.scale,
            0.,
            0.,
            self.scale,
            self.x * self.scale,
            self.y * self.scale,
        )
    }
    pub(super) fn zoom_layer(&mut self, layer: &Pixmap, zoom: f32) {
        self.pix.draw_pixmap(
            0,
            0,
            layer.as_ref(),
            &tiny_skia::PixmapPaint {
                opacity: self.alpha,
                quality: tiny_skia::FilterQuality::Bilinear,
                ..Default::default()
            },
            self.transform()
                .pre_scale(zoom / self.scale, zoom / self.scale),
            None,
        );
    }
    pub fn rounded(&mut self, b: Rect, r: f32, col: u32, a: f32) {
        if b.w <= 0. || b.h <= 0. || a <= 0. {
            return;
        }
        let mut path = PathBuilder::new();
        Self::outline(&mut path, b, r);
        self.path(path, col, a, 0.);
    }
    pub(super) fn pill(
        &mut self,
        body: Rect,
        radius: f32,
        bubble: Option<Rect>,
        alpha: f32,
        rim: u32,
        opacity: f32,
        ringing: bool,
    ) {
        let contour = |inset: f32| {
            let shrink =
                |b: Rect| rect(b.x + inset, b.y + inset, b.w - 2. * inset, b.h - 2. * inset);
            let b = shrink(body);
            let r = radius - inset;
            let mut p = PathBuilder::new();
            Self::outline(&mut p, b, r);
            if let Some(side) = bubble.map(shrink).filter(|s| s.w > 0. && s.h > 0.) {
                Self::outline(&mut p, side, side.h * 0.5);
                super::bubble::neck(&mut p, b, r, side, inset);
            }
            p.finish().unwrap()
        };
        let outer = contour(0.);
        let transform = self.transform();
        let mut ink = self.paint(0, alpha);
        // Replace the shadow inside the silhouette rather than darkening the glass twice.
        ink.blend_mode = tiny_skia::BlendMode::Source;
        self.pix
            .fill_path(&outer, &ink, FillRule::Winding, transform, None);
        self.pix.fill_path(
            &outer,
            &self.paint(rim, opacity),
            FillRule::Winding,
            transform,
            None,
        );
        self.pix.fill_path(
            &contour(if ringing { 1.6 } else { 1. }),
            &ink,
            FillRule::Winding,
            transform,
            None,
        );
        if ringing {
            for reach in [2., 3., 4.] {
                let stroke = Stroke {
                    width: 2. * reach,
                    ..Stroke::default()
                };
                self.pix.stroke_path(
                    &outer,
                    &self.paint(rim, opacity * 0.14),
                    &stroke,
                    transform,
                    None,
                );
            }
        }
    }
    pub(super) fn outline(p: &mut PathBuilder, b: Rect, r: f32) {
        super::shape::Corner::new(b, r).trace(p, b);
    }
    pub fn dot(&mut self, x: f32, y: f32, r: f32, c: u32, a: f32) {
        if r <= 0. || a <= 0. {
            return;
        }
        if let Some(path) = PathBuilder::from_circle(x, y, r) {
            self.pix.fill_path(
                &path,
                &self.paint(c, a),
                FillRule::Winding,
                self.transform(),
                None,
            );
        }
    }
    pub fn line(&mut self, x: f32, y: f32, xx: f32, yy: f32, w: f32, c: u32, a: f32) {
        let mut p = PathBuilder::new();
        p.move_to(x, y);
        p.line_to(xx, yy);
        self.path(p, c, a, w);
    }
    pub fn path(&mut self, p: PathBuilder, c: u32, a: f32, width: f32) {
        if let Some(path) = p.finish() {
            let paint = self.paint(c, a);
            if width > 0. {
                let stroke = Stroke {
                    width,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                self.pix
                    .stroke_path(&path, &paint, &stroke, self.transform(), None);
            } else {
                self.pix
                    .fill_path(&path, &paint, FillRule::Winding, self.transform(), None);
            }
        }
    }
    pub fn arc(&mut self, x: f32, y: f32, r: f32, share: f32, w: f32, c: u32) {
        self.ring(x, y, r, 0., 1., w, c, 0.24);
        if share > 0. {
            self.ring(x, y, r, 0., share.clamp(0., 1.), w, c, 1.);
        }
    }
    pub fn ring(
        &mut self,
        x: f32,
        y: f32,
        r: f32,
        start: f32,
        share: f32,
        w: f32,
        col: u32,
        a: f32,
    ) {
        let mut path = PathBuilder::new();
        let steps = (share * r * 4.).ceil().max(3.) as usize;
        for i in 0..=steps {
            let angle = (start + share * i as f32 / steps as f32) * std::f32::consts::TAU;
            let (xx, yy) = (x + r * angle.sin(), y - r * angle.cos());
            if i == 0 {
                path.move_to(xx, yy);
            } else {
                path.line_to(xx, yy);
            }
        }
        self.path(path, col, a, w);
    }
    pub fn measure(&mut self, s: &str, size: f32, face: Face) -> f32 {
        self.fonts.measure(s, size, face, self.scale)
    }
    fn blend(d: &mut [u8], r: u8, g: u8, b: u8, a: u8) {
        let inv = 255 - u16::from(a);
        for (v, src) in d.iter_mut().zip([r, g, b, a]) {
            *v = src.saturating_add(((u16::from(*v) * inv + 127) / 255) as u8);
        }
    }
    fn paint_glyph(&mut self, g: &Glyph, x: f32, y: f32, c: u32, a: f32) {
        if g.mask.is_empty() || a <= 0. {
            return;
        }
        let x = ((self.x + x) * self.scale).round() as i32 + g.x;
        let y = ((self.y + y) * self.scale).round() as i32 + g.y;
        let (w, h) = (self.pix.width() as i32, self.pix.height() as i32);
        let (l, t, r, b) = if let Some(cl) = self.clip {
            (
                (((cl.x + self.x) * self.scale) as i32).max(0),
                (((cl.y + self.y) * self.scale) as i32).max(0),
                (((cl.x + cl.w + self.x) * self.scale) as i32).min(w),
                (((cl.y + cl.h + self.y) * self.scale) as i32).min(h),
            )
        } else {
            (0, 0, w, h)
        };
        let alpha = (a * self.alpha).clamp(0., 1.);
        let fade_x = self.fade.0 * self.scale;
        let fade_y = self.fade.1 * self.scale;
        let fade = |d: i32, span: f32| {
            if span > 0. {
                ((d as f32 + 0.5) / span).min(1.)
            } else {
                1.
            }
        };
        let dst = self.pix.data_mut();
        for (j, row) in g.mask.chunks_exact(g.w).enumerate() {
            let yy = y + j as i32;
            if yy < t || yy >= b {
                continue;
            }
            let line_alpha = alpha * fade((yy - t).min(b - 1 - yy), fade_y);
            for (i, &mask) in row.iter().enumerate() {
                let xx = x + i as i32;
                if mask == 0 || xx < l || xx >= r {
                    continue;
                }
                let a = (f32::from(mask) * line_alpha * fade((xx - l).min(r - 1 - xx), fade_x))
                    .round() as u8;
                let mul = |shift: u32| (((c >> shift & 255) * u32::from(a) + 127) / 255) as u8;
                let off = ((yy * w + xx) * 4) as usize;
                Self::blend(&mut dst[off..off + 4], mul(16), mul(8), mul(0), a);
            }
        }
    }
    pub(super) fn digit(
        &mut self,
        x: f32,
        y: f32,
        ch: char,
        size: f32,
        color: u32,
        opacity: f32,
        blur: f32,
    ) {
        let glyph = self.fonts.glyph(Face::Bold, ch, size * self.scale);
        if blur * self.scale < 0.6 {
            self.paint_glyph(&glyph, x, y, color, opacity);
        } else {
            // Short vertical exposure along the roll, without allocating a layer per cell.
            for (offset, weight) in [
                (-0.5, 0.08),
                (-0.25, 0.24),
                (0., 0.52),
                (0.25, 0.24),
                (0.5, 0.08),
            ] {
                self.paint_glyph(&glyph, x, y + offset * blur, color, opacity * weight);
            }
        }
    }
    pub fn label(
        &mut self,
        x: f32,
        y: f32,
        s: &str,
        size: f32,
        face: Face,
        c: u32,
        max: f32,
        align: f32,
    ) {
        if let Some(ch) = s
            .chars()
            .next()
            .filter(|ch| ch.len_utf8() == s.len() && !ch.is_control())
        {
            let g = self.fonts.glyph(face, ch, size * self.scale);
            if g.advance <= max * self.scale + 0.05 {
                self.paint_glyph(&g, x - align * g.advance / self.scale, y, c, 1.);
                return;
            }
        }
        let mut glyphs = vec![];
        let mut width = 0.;
        let mut overflow = false;
        for ch in s.chars().filter(|c| !c.is_control()) {
            let g = self.fonts.glyph(face, ch, size * self.scale);
            if width + g.advance > max * self.scale + 0.05 {
                overflow = true;
                break;
            }
            width += g.advance;
            glyphs.push(g);
        }
        if overflow {
            let end = self.fonts.glyph(face, '…', size * self.scale);
            while width + end.advance > max * self.scale {
                if let Some(last) = glyphs.pop() {
                    width -= last.advance;
                } else {
                    return;
                }
            }
            width += end.advance;
            glyphs.push(end);
        }
        let mut at = x - align * width / self.scale;
        for g in glyphs {
            self.paint_glyph(&g, at, y, c, 1.);
            at += g.advance / self.scale;
        }
    }
    pub fn text(&mut self, x: f32, y: f32, s: &str, size: f32, c: u32, max: f32) {
        self.label(x, y, s, size, Face::Bold, c, max, 0.);
    }
    pub fn sub(&mut self, x: f32, y: f32, s: &str, size: f32, c: u32, max: f32) {
        self.label(x, y, s, size, Face::Regular, c, max, 0.);
    }
    pub fn center(&mut self, x: f32, y: f32, s: &str, size: f32, c: u32, max: f32) {
        self.label(x, y, s, size, Face::Bold, c, max, 0.5);
    }
    pub fn right(&mut self, x: f32, y: f32, s: &str, size: f32, c: u32, max: f32) {
        self.label(x, y, s, size, Face::Bold, c, max, 1.);
    }
    pub fn icon(&mut self, x: f32, y: f32, code: char, size: f32, c: u32) {
        if self.vector_icon(x, y, code, size, c) {
            return;
        }
        let g = self.fonts.glyph(Face::Icon, code, size * self.scale);
        self.paint_glyph(
            &g,
            x - (g.x as f32 + g.w as f32 * 0.5) / self.scale,
            y,
            c,
            1.,
        );
    }
    pub(super) fn gadget(&mut self, sheet: &Pixmap, b: Rect, turn: f32, rock: f32) {
        use tiny_skia::{FilterQuality, Pattern, SpreadMode};
        let frame = ((turn + 142.) / 2.).clamp(0., 80.);
        let (w, h) = ((sheet.width() / 9) as f32, (sheet.height() / 9) as f32);
        let ts = self
            .transform()
            .pre_rotate_at(rock, b.cx(), b.cy())
            .pre_translate(b.x, b.y)
            .pre_scale(b.w / w, b.h / h);
        for (index, opacity) in [(frame as u32, 1.), (frame as u32 + 1, frame.fract())] {
            if opacity <= 0. {
                continue;
            }
            let (x, y) = ((index % 9) as f32 * w, (index / 9) as f32 * h);
            let paint = Paint {
                shader: Pattern::new(
                    sheet.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Bilinear,
                    opacity * self.alpha,
                    Transform::identity(),
                ),
                ..Default::default()
            };
            if let Some(region) = tiny_skia::Rect::from_xywh(x, y, w, h) {
                self.pix
                    .fill_rect(region, &paint, ts.pre_translate(-x, -y), None);
            }
        }
    }
    pub fn picture(&mut self, img: &Pixmap, b: Rect, radius: f32, alpha: f32) {
        self.picture_region(img, b, radius, alpha, 0., 1.);
    }
    // A cover change scrolls a two-cell image under one fixed clip. Snap the
    // destination, not the source offset: subpixel movement must remain smooth.
    pub(super) fn picture_region(
        &mut self,
        img: &Pixmap,
        b: Rect,
        radius: f32,
        alpha: f32,
        offset: f32,
        cells: f32,
    ) {
        use tiny_skia::{FilterQuality, Pattern, SpreadMode};
        if alpha * self.alpha <= 0. {
            return;
        }
        let b = rect(
            ((b.x + self.x) * self.scale).round(),
            ((b.y + self.y) * self.scale).round(),
            (b.w * self.scale).round(),
            (b.h * self.scale).round(),
        );
        if b.w < 1. || b.h < 1. {
            return;
        }
        let transform = Transform::from_row(
            b.w * cells / img.width() as f32,
            0.,
            0.,
            b.h / img.height() as f32,
            b.x - b.w * offset,
            b.y,
        );
        let paint = Paint {
            shader: Pattern::new(
                img.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                alpha * self.alpha,
                transform,
            ),
            ..Default::default()
        };
        let mut path = PathBuilder::new();
        Self::outline(&mut path, b, radius * self.scale);
        self.pix.fill_path(
            &path.finish().unwrap(),
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}
