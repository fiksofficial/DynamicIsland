//! A small, DPI-aware premultiplied RGBA drawing surface shared by the overlay and snapshot tests.
#![allow(clippy::too_many_arguments)]
use ab_glyph::{Font, FontArc, ScaleFont, point};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

pub const WHITE: u32 = 0xffffff;
pub const SECOND: u32 = 0xb8b8bf;
pub const DIM: u32 = 0x9999a1;
pub const MUTED: u32 = 0x76767d;
pub const CHIP: u32 = 0x202024;
pub const RED: u32 = 0xff453a;
pub const GREEN: u32 = 0x30d158;
pub const ORANGE: u32 = 0xff9f0a;
pub const BLUE: u32 = 0x64d2ff;
pub const VIOLET: u32 = 0xb59aff;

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
fn rgba(c: u32, alpha: f32) -> Color {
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

pub struct Canvas<'a> {
    pub pix: Pixmap,
    pub fonts: &'a mut Fonts,
    pub scale: f32,
    pub x: f32,
    pub y: f32,
    pub alpha: f32,
    pub clip: Option<Rect>,
}
impl<'a> Canvas<'a> {
    pub fn new(fonts: &'a mut Fonts, width: f32, height: f32, scale: f32) -> Self {
        let size = |d: f32| (d * scale).ceil().clamp(1., 4096.) as u32;
        Self {
            pix: Pixmap::new(size(width), size(height)).expect("bounded surface"),
            fonts,
            scale,
            x: 0.,
            y: 0.,
            alpha: 1.,
            clip: None,
        }
    }
    fn paint(&self, col: u32, alpha: f32) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(rgba(col, alpha * self.alpha));
        p
    }
    fn transform(&self) -> Transform {
        Transform::from_row(
            self.scale,
            0.,
            0.,
            self.scale,
            self.x * self.scale,
            self.y * self.scale,
        )
    }
    pub fn rounded(&mut self, b: Rect, r: f32, col: u32, a: f32) {
        self.fill_rounded(b, r, col, a, tiny_skia::BlendMode::SourceOver);
    }
    /// Punch through the shadow and rim instead of stacking translucent layers.
    pub fn glass(&mut self, b: Rect, r: f32, a: f32) {
        self.fill_rounded(b, r, 0, a, tiny_skia::BlendMode::Source);
    }
    fn fill_rounded(&mut self, b: Rect, r: f32, col: u32, a: f32, blend: tiny_skia::BlendMode) {
        if b.w <= 0. || b.h <= 0. || a <= 0. {
            return;
        }
        let r = r.min(b.w * 0.5).min(b.h * 0.5).max(0.);
        let (l, t, right, bottom) = (b.x, b.y, b.x + b.w, b.y + b.h);
        let inset = r * if r > 25. { 0.36 } else { 0.448 };
        let mut p = PathBuilder::new();
        p.move_to(l + r, t);
        p.line_to(right - r, t);
        p.cubic_to(right - inset, t, right, t + inset, right, t + r);
        p.line_to(right, bottom - r);
        p.cubic_to(
            right,
            bottom - inset,
            right - inset,
            bottom,
            right - r,
            bottom,
        );
        p.line_to(l + r, bottom);
        p.cubic_to(l + inset, bottom, l, bottom - inset, l, bottom - r);
        p.line_to(l, t + r);
        p.cubic_to(l, t + inset, l + inset, t, l + r, t);
        p.close();
        if let Some(path) = p.finish() {
            let mut paint = self.paint(col, a);
            paint.blend_mode = blend;
            self.pix
                .fill_path(&path, &paint, FillRule::Winding, self.transform(), None);
        }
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
        s.chars()
            .map(|c| self.fonts.glyph(face, c, size * self.scale).advance)
            .sum::<f32>()
            / self.scale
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
        let dst = self.pix.data_mut();
        for (j, row) in g.mask.chunks_exact(g.w).enumerate() {
            let yy = y + j as i32;
            if yy < t || yy >= b {
                continue;
            }
            for (i, &mask) in row.iter().enumerate() {
                let xx = x + i as i32;
                if mask == 0 || xx < l || xx >= r {
                    continue;
                }
                let a = (f32::from(mask) * alpha).round() as u8;
                let mul = |shift: u32| (((c >> shift & 255) * u32::from(a) + 127) / 255) as u8;
                let off = ((yy * w + xx) * 4) as usize;
                Self::blend(&mut dst[off..off + 4], mul(16), mul(8), mul(0), a);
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
    pub fn picture(
        &mut self,
        img: &Pixmap,
        b: Rect,
        radius: f32,
        frame: Option<usize>,
        alpha: f32,
    ) {
        let s = self.scale;
        let x = ((b.x + self.x) * s).round() as i32;
        let y = ((b.y + self.y) * s).round() as i32;
        let (w, h) = ((b.w * s).round() as i32, (b.h * s).round() as i32);
        let (dw, dh) = (self.pix.width() as i32, self.pix.height() as i32);
        let iw = img.width() as usize;
        let ih = img.height() as usize;
        let (sx, sy, sw, sh) = if let Some(i) = frame {
            (i % 9 * (iw / 9), i / 9 * (ih / 9), iw / 9, ih / 9)
        } else {
            (0, 0, iw, ih)
        };
        let r = radius * s;
        let data = img.data();
        let dst = self.pix.data_mut();
        for j in 0.max(-y)..h.min(dh - y) {
            for i in 0.max(-x)..w.min(dw - x) {
                let dx = (r - i.min(w - 1 - i) as f32 - 0.5).max(0.);
                let dy = (r - j.min(h - 1 - j) as f32 - 0.5).max(0.);
                let opacity =
                    ((r + 0.5 - dx.hypot(dy)).clamp(0., 1.)).max(if r == 0. { 1. } else { 0. })
                        * self.alpha
                        * alpha;
                if opacity <= 0. {
                    continue;
                }
                let u = (sx + (i as usize * sw + sw / 2) / w as usize).min(iw - 1);
                let v = (sy + (j as usize * sh + sh / 2) / h as usize).min(ih - 1);
                let so = 4 * (v * iw + u);
                let offset = (((y + j) * dw + x + i) * 4) as usize;
                let channel = |n: usize| (data[so + n] as f32 * opacity).round() as u8;
                Self::blend(
                    &mut dst[offset..offset + 4],
                    channel(0),
                    channel(1),
                    channel(2),
                    channel(3),
                );
            }
        }
    }
}
