//! The shelf strip is clipped independently of its header. A tile keeps its path
//! while its position changes, but only live indices can receive clicks.
use super::*;
use crate::app::{Action::*, SHELF_COLUMNS};
use tiny_skia::{Paint, PathBuilder, PixmapPaint, Stroke, StrokeDash, Transform};

const STRIP: Rect = Rect {
    x: 18.,
    y: 36.,
    w: 344.,
    h: 90.,
};
const PITCH: f32 = 68.;
const TILE: f32 = 64.;
const EDGE: f32 = 16.;

pub enum ShelfPicture {
    Photo(Pixmap),
    Icon(Pixmap),
}
impl ShelfPicture {
    /// A Shell thumbnail with transparent corners is usually a decorated file icon.
    /// Photos fill the square from their centre; icons keep their aspect ratio.
    pub fn photo(picture: Pixmap) -> Option<Self> {
        let (w, h) = (picture.width(), picture.height());
        let pixels = picture.pixels();
        let last = pixels.len() - 1;
        if [0, w as usize - 1, last + 1 - w as usize, last]
            .iter()
            .any(|&i| pixels[i].alpha() != 255)
        {
            return None;
        }
        let side = w.min(h);
        let square = if w == h {
            picture
        } else {
            picture.clone_rect(tiny_skia::IntRect::from_xywh(
                ((w - side) / 2) as i32,
                ((h - side) / 2) as i32,
                side,
                side,
            )?)?
        };
        Some(Self::Photo(square))
    }
    fn paint(&self, c: &mut Canvas<'_>, frame: Rect, opacity: f32) {
        match self {
            Self::Photo(img) => c.picture(img, frame, 13. * frame.w / 56., opacity),
            Self::Icon(img) => {
                let (w, h) = (img.width() as f32, img.height() as f32);
                let k = frame.w * (40. / 56.) / w.max(h);
                c.picture(
                    img,
                    rect(
                        frame.cx() - w * k * 0.5,
                        frame.cy() - h * k * 0.5,
                        w * k,
                        h * k,
                    ),
                    0.,
                    opacity,
                );
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Shelf {
    tiles: Vec<Tile>,
    count: Option<usize>,
    scroll: Spring,
    zone: f32,
    hint: f32,
    layer: Option<Pixmap>,
}
struct Tile {
    path: PathBuf,
    index: usize,
    slot: Spring,
    added: f64,
    removed: Option<f64>,
    picture: Option<(f64, Arc<ShelfPicture>)>,
    hover: f32,
    opacity: f32,
}

fn fade(value: &mut f32, target: f32, dt: Option<f32>, rise: f32, fall: f32) -> bool {
    *value = match dt {
        None => target,
        Some(dt) if target > *value => (*value + dt / rise).min(target),
        Some(dt) => (*value - dt / fall).max(target),
    };
    *value != target
}

impl Shelf {
    fn layout(&mut self, files: &[PathBuf], now: f64, dt: Option<f32>, offset: f32) -> bool {
        // Changes are appends, a single removal or a clear. Only retain tiles
        // near the visible window, even for a drop of thousands of files.
        let first = (offset / PITCH) as usize;
        let range = first.saturating_sub(1)..(first + SHELF_COLUMNS + 2).min(files.len());
        let old = self.count.replace(files.len()).unwrap_or(files.len());
        let mut moving = false;
        self.tiles.retain_mut(|tile| {
            if let Some(at) = tile.removed {
                return dt.is_some() && now - at < 0.3;
            }
            if files.get(tile.index) != Some(&tile.path) {
                if tile.index > 0 && files.get(tile.index - 1) == Some(&tile.path) {
                    tile.index -= 1;
                } else {
                    tile.removed = Some(now);
                    return dt.is_some();
                }
            }
            range.contains(&tile.index)
        });
        for (i, path) in files.iter().enumerate().take(range.end).skip(range.start) {
            if self
                .tiles
                .iter()
                .any(|t| t.removed.is_none() && t.index == i)
            {
                continue;
            }
            self.tiles.push(Tile {
                path: path.clone(),
                index: i,
                slot: Spring::at(i as f32 * PITCH),
                added: if i >= old && dt.is_some() {
                    now
                } else {
                    now - 1.
                },
                removed: None,
                picture: None,
                hover: 0.,
                opacity: 1.,
            });
        }
        for tile in &mut self.tiles {
            if tile.removed.is_some() {
                moving = true;
                continue;
            }
            let target = tile.index as f32 * PITCH;
            if let Some(dt) = dt {
                moving |= tile.slot.step(target, dt, 320., 34.);
            } else {
                tile.slot = Spring::at(target);
                tile.added = now - 1.;
            }
        }
        moving
    }

    fn draw(
        &mut self,
        c: &mut Canvas<'_>,
        a: &App,
        input: Input,
        hits: &mut Vec<Hit>,
        thumbs: &HashMap<PathBuf, Option<Arc<ShelfPicture>>>,
    ) -> bool {
        let dt = input.dt;
        let empty = a.cfg.shelf.is_empty();
        let b = rect(14., 40., 352., 84.);
        let hot = input.pointer.is_some_and(|(x, y)| b.contains(x, y));
        let zone = if a.dragging_files {
            0.5
        } else if empty && hot {
            0.25
        } else {
            0.
        };
        let mut moving = fade(&mut self.zone, zone, dt, 0.3, 0.6);
        if self.zone > 0. {
            c.rounded(b, 16., WHITE, self.zone * 0.04);
            let mut path = PathBuilder::new();
            Canvas::outline(&mut path, b, 16.);
            let mut paint = Paint::default();
            paint.set_color(rgba(WHITE, c.alpha * self.zone));
            let stroke = Stroke {
                width: 1.5,
                dash: StrokeDash::new(vec![4.5, 3.75], 0.),
                ..Default::default()
            };
            c.pix.stroke_path(
                &path.finish().unwrap(),
                &paint,
                &stroke,
                c.transform(),
                None,
            );
        }
        if empty && !a.dragging_files {
            hits.push(Hit {
                bounds: b,
                action: PickFiles,
            });
        }
        let initial = self.count.is_none();
        moving |= fade(
            &mut self.hint,
            empty as u8 as f32,
            if initial { None } else { dt },
            0.2,
            0.2,
        );
        if self.hint > 0. {
            let alpha = c.alpha;
            c.alpha *= self.hint;
            c.menu_icon(b.cx(), 62., '\u{e8b7}', 22., DIM, -1.);
            c.center(
                b.cx(),
                88.,
                if a.dragging_files {
                    "Отпустите, чтобы положить"
                } else {
                    "Перетащите сюда файлы"
                },
                12.,
                DIM,
                b.w,
            );
            if !a.dragging_files {
                c.label(
                    b.cx(),
                    105.,
                    "или нажмите, чтобы выбрать",
                    11.,
                    Face::Regular,
                    MUTED,
                    b.w,
                    0.5,
                );
            }
            c.alpha = alpha;
        }
        let limit = (a.cfg.shelf.len() as f32 * PITCH - (PITCH - TILE) - STRIP.w).max(0.);
        let target = (a.shelf_start() as f32 * PITCH).min(limit);
        if let Some(dt) = dt.filter(|_| !initial) {
            moving |= self.scroll.step(target, dt, 260., 30.);
        } else {
            self.scroll = Spring::at(target);
        }
        let offset = self.scroll.value.max(0.);
        moving |= self.layout(&a.cfg.shelf, a.now, dt, offset);
        if self.tiles.is_empty() {
            return moving;
        }
        let w = (STRIP.w * c.scale).round().max(1.) as u32;
        let h = (STRIP.h * c.scale).round().max(1.) as u32;
        let pix = if let Some(mut pix) = self
            .layer
            .take()
            .filter(|p| p.width() == w && p.height() == h)
        {
            pix.data_mut().fill(0);
            pix
        } else {
            Pixmap::new(w, h).unwrap()
        };
        let mut strip = Canvas {
            pix,
            fonts: c.fonts,
            scale: c.scale,
            x: -STRIP.x,
            y: -STRIP.y,
            alpha: 1.,
            accent: c.accent,
            clip: None,
            fade: (0., 0.),
        };
        for tile in &mut self.tiles {
            let x = STRIP.x + tile.slot.value - offset;
            if x + TILE < STRIP.x || x >= STRIP.x + STRIP.w {
                continue;
            }
            if tile.picture.is_none()
                && let Some(Some(picture)) = thumbs.get(&tile.path)
            {
                let at = if dt.is_none() || initial {
                    a.now - 1.
                } else {
                    a.now
                };
                tile.picture = Some((at, picture.clone()));
            }
            moving |= tile.draw(&mut strip, a, input, x, hits);
        }
        let mut pix = strip.pix;
        let span = (EDGE * c.scale).round() as usize;
        for (left, past) in [(true, offset), (false, limit - offset)] {
            if past <= 0. {
                continue;
            }
            let depth = (past / EDGE).min(1.);
            for row in pix.data_mut().chunks_exact_mut(w as usize * 4) {
                let pixels = row.as_chunks_mut::<4>().0;
                for j in 0..span {
                    let x = if left { j } else { pixels.len() - 1 - j };
                    let opacity = 1. - depth * (1. - (j as f32 + 0.5) / span as f32);
                    for ch in &mut pixels[x] {
                        *ch = (*ch as f32 * opacity).round() as u8;
                    }
                }
            }
        }
        c.pix.draw_pixmap(
            ((c.x + STRIP.x) * c.scale).round() as i32,
            ((c.y + STRIP.y) * c.scale).round() as i32,
            pix.as_ref(),
            &PixmapPaint {
                opacity: c.alpha,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
        self.layer = Some(pix);
        moving
    }
}

fn clipped(b: Rect) -> Option<Rect> {
    let left = b.x.max(STRIP.x);
    let right = (b.x + b.w).min(STRIP.x + STRIP.w);
    (right > left).then_some(rect(left, b.y, right - left, b.h))
}
impl Tile {
    fn draw(
        &mut self,
        c: &mut Canvas<'_>,
        a: &App,
        input: Input,
        x: f32,
        hits: &mut Vec<Hit>,
    ) -> bool {
        let age = ((a.now - self.added) as f32).max(0.);
        let gone = self.removed.map_or(0., |t| (a.now - t) as f32);
        let appearing = (age / 0.42).min(1.) - 1.;
        let leaving = (gone / 0.3).clamp(0., 1.);
        let zoom =
            (1. + 0.5 * appearing.powi(2) * (1.5 * appearing + 0.5)) * (1. - 0.5 * leaving.powi(2));
        let file = clipped(rect(x, 40., TILE, 81.));
        let cross = clipped(rect(x + 46., 38., 20., 20.));
        let active = self.removed.is_none() && !a.dragging_files && input.carried.is_none();
        let hot = active
            && input.pointer.is_some_and(|(px, py)| {
                file.is_some_and(|b| b.contains(px, py))
                    || cross.is_some_and(|b| b.contains(px, py))
            });
        if active && let Some(bounds) = file {
            hits.push(Hit {
                bounds,
                action: File(self.index),
            });
        }
        if hot && let Some(bounds) = cross {
            hits.push(Hit {
                bounds,
                action: Remove(self.index),
            });
        }
        let mut moving = age < 0.42 || self.removed.is_some();
        moving |= fade(&mut self.hover, hot as u8 as f32, input.dt, 0.16, 0.26);
        if input.carried == Some(self.index) {
            self.opacity = 0.35;
        } else {
            moving |= fade(&mut self.opacity, 1., input.dt, 0.3, 0.12);
        }
        c.alpha = self.opacity * (age / 0.24).min(1.) * (1. - gone / 0.18).max(0.);
        if c.alpha <= 0. {
            return moving;
        }
        let size = 56. * zoom * (1. + 0.06 * (1. - (1. - self.hover).powi(3)));
        let cx = x + TILE * 0.5;
        let b = rect(cx - size * 0.5, 72. - size * 0.5, size, size);
        c.rounded(b, 13. * zoom, WHITE, 0.12);
        if let Some((at, picture)) = &self.picture {
            let reveal = if input.dt.is_none() {
                1.
            } else {
                ((a.now - *at) as f32 / 0.22).clamp(0., 1.)
            };
            moving |= reveal < 1.;
            picture.paint(c, b, reveal);
        } else {
            c.icon(cx, b.cy() - 5., '\u{e8a5}', 22. * zoom, WHITE);
            if let Some(ext) = self.path.extension() {
                c.center(
                    cx,
                    b.cy() + 15. * zoom,
                    &ext.to_string_lossy().to_uppercase(),
                    9. * zoom,
                    SECOND,
                    48. * zoom,
                );
            }
        }
        let name = self
            .path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy();
        c.label(
            cx,
            72. + 40. * zoom,
            &name,
            10.5 * zoom,
            Face::Regular,
            DIM,
            TILE * zoom,
            0.5,
        );
        if self.hover > 0. {
            c.alpha *= self.hover;
            c.dot(x + 56., 48., 10., 0, 1.);
            c.dot(x + 56., 48., 8., 0x48484a, 1.);
            c.icon(x + 56., 48., '\u{e711}', 9., WHITE);
        }
        moving
    }
}
impl Ui<'_, '_> {
    pub(super) fn shelf(&mut self) {
        self.header("ПОЛКА");
        let empty = self.a.cfg.shelf.is_empty();
        let x = if empty { self.w - 38. } else { self.w - 119. };
        let b = rect(x, 12., 22., 22.);
        self.c.rounded(b, 11., CHIP, 1.);
        self.icon_button(b, '\u{e710}', 12., SECOND, PickFiles);
        if !empty {
            self.button(
                rect(self.w - 91., 12., 75., 22.),
                "Очистить",
                CHIP,
                SECOND,
                11.,
                Clear,
            );
        }
        self.m.active |=
            self.m
                .shelf
                .draw(self.c, self.a, self.input, self.hits, &self.assets.thumbs);
    }
}

impl Renderer {
    #[cfg(windows)]
    pub(crate) fn request_thumbnails(&mut self, a: &App, mut queue: impl FnMut(&std::path::Path)) {
        let start = a.shelf_start().saturating_sub(2);
        let paths = &a.cfg.shelf[start..(start + SHELF_COLUMNS + 4).min(a.cfg.shelf.len())];
        let cache = &mut self.assets.thumbs;
        if cache.len() >= 100 {
            cache.retain(|path, _| paths.contains(path));
        }
        for path in paths {
            if !cache.contains_key(path) {
                cache.insert(path.clone(), None);
                queue(path);
            }
        }
    }
    #[cfg(windows)]
    pub(crate) fn thumbnail(&mut self, path: &std::path::Path, image: ShelfPicture) {
        if let Some(slot) = self.assets.thumbs.get_mut(path) {
            *slot = Some(Arc::new(image));
        }
    }
    #[cfg(windows)]
    pub(crate) fn retain_shelf(&mut self, files: &[PathBuf]) {
        self.assets.thumbs.retain(|path, _| files.contains(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wide_photo_keeps_the_centre_and_a_transparent_thumbnail_needs_an_icon() {
        let mut img = Pixmap::new(8, 4).unwrap();
        img.fill(rgba(RED, 1.));
        let mut paint = Paint::default();
        paint.set_color(rgba(BLUE, 1.));
        img.fill_rect(
            tiny_skia::Rect::from_xywh(2., 0., 4., 4.).unwrap(),
            &paint,
            Transform::identity(),
            None,
        );
        let Some(ShelfPicture::Photo(mut square)) = ShelfPicture::photo(img) else {
            panic!("opaque photo rejected")
        };
        assert_eq!((square.width(), square.height()), (4, 4));
        assert!(square.pixels().iter().all(|p| p.blue() > p.red()));
        square.data_mut()[..4].fill(0);
        assert!(ShelfPicture::photo(square).is_none());
    }
    #[cfg(windows)]
    #[test]
    fn scrolling_and_closing_tiles_keep_clicks_on_visible_files() {
        let mut a = preview::sample(View::Shelf);
        a.cfg.shelf.push("Последний.txt".into());
        let mut r = Renderer::new().unwrap();
        let mut input = Input::default();
        let first = r.render(&a, 1.25, input);
        assert_eq!(first.hit((50., 65.)).unwrap().action, File(0));
        a.scroll = 1;
        input.dt = Some(0.04);
        let mid = r.render(&a, 1.25, input);
        assert!(mid.moving && mid.hit((16., 55.)).is_none());
        let first_file = mid.hits.iter().find(|hit| hit.action == File(0)).unwrap();
        assert!(first_file.bounds.w < TILE && first_file.bounds.x >= STRIP.x);
        for _ in 0..24 {
            a.tick(a.now + 0.04);
            r.render(&a, 1.25, input);
        }
        input.pointer = Some((354., 48.));
        let end = r.render(&a, 1.25, input);
        assert_eq!(end.hit((50., 65.)).unwrap().action, File(1));
        let close = end.hit(input.pointer.unwrap()).unwrap();
        assert_eq!(close.action, Remove(5));
        a.apply(close.action);
        let closing = r.render(&a, 1.25, input);
        assert!(closing.moving);
        assert!(
            !closing
                .hits
                .iter()
                .any(|h| matches!(h.action, File(5) | Remove(5)))
        );
        assert_eq!(a.scroll, 0);
        a.dragging_files = true;
        let drop = r.render(&a, 1.25, input);
        assert!(
            drop.hits
                .iter()
                .all(|h| !matches!(h.action, File(_) | Remove(_)))
        );
        a.dragging_files = false;
        a.apply(Clear);
        let empty = r.render(&a, 1.25, Input::default());
        assert_eq!(empty.hit((190., 85.)).unwrap().action, PickFiles);
    }
}
