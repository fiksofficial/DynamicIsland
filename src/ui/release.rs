use super::*;
use crate::update::{ReleaseInfo, Stage, VERSION};

pub(super) const WIDTH: f32 = 320.;
const STEP: f32 = 18.;
const MAX_HEIGHT: f32 = 216.;
const SIZE: f32 = 12.5;
const INSET: f32 = 22.;

#[derive(Default)]
pub(super) struct Progress {
    from: f32,
    target: f32,
    since: f64,
}
impl Progress {
    fn share(&self, now: f64) -> f32 {
        let t = ((now - self.since) / 0.2).clamp(0., 1.) as f32;
        self.from + (self.target - self.from) * t
    }
    pub fn advance(&mut self, a: &App, snap: bool) -> bool {
        let Stage::Downloading(done, info) = &a.update else {
            *self = Self::default();
            return false;
        };
        let target = info.percent(*done) as f32 * 0.01;
        if snap || self.target != target {
            self.from = if snap || target < self.target {
                target
            } else {
                self.share(a.now)
            };
            self.target = target;
            self.since = a.now;
        }
        matches!(a.view(), View::Loading | View::Update)
            && self.from != target
            && a.now - self.since < 0.2
    }
}

pub(super) struct Notes {
    info: Arc<ReleaseInfo>,
    scale: f32,
    rows: Vec<String>,
    height: f32,
    scroll: Spring,
}
impl Notes {
    pub fn prepare(cache: &mut Option<Self>, stage: &Stage, fonts: &mut Fonts, scale: f32) -> f32 {
        let Some(info) = stage.info().filter(|r| !r.notes.is_empty()) else {
            *cache = None;
            return 0.;
        };
        if let Some(notes) = cache
            && Arc::ptr_eq(&notes.info, info)
            && notes.scale == scale
        {
            return 28. + notes.height;
        }
        let mut rows = Vec::new();
        for text in &info.notes {
            rows.extend(fonts.wrap(
                &format!("·  {text}"),
                SIZE,
                Face::Regular,
                scale,
                WIDTH - INSET * 2. - 2.,
            ));
        }
        let height = (rows.len() as f32 * STEP).min(MAX_HEIGHT);
        *cache = Some(Self {
            info: info.clone(),
            scale,
            rows,
            height,
            scroll: Spring::default(),
        });
        28. + height
    }
    fn overflow(&self) -> f32 {
        self.rows.len() as f32 * STEP - self.height
    }
    fn draw(&mut self, c: &mut Canvas<'_>, target: usize, dt: Option<f32>) -> bool {
        let limit = self.overflow();
        let target = (target as f32).min(limit);
        let moving = if let Some(dt) = dt {
            self.scroll.step(target, dt, 260., 30.)
        } else {
            self.scroll = Spring::at(target);
            false
        };
        c.text(INSET, 94., "ЧТО НОВОГО", 10.5, DIM, WIDTH - 2. * INSET);
        let offset = self.scroll.value.clamp(0., limit);
        let top = 106.;
        let width = WIDTH - INSET * 2.;
        let alpha = c.alpha;
        c.clip = Some(rect(INSET, top, width, self.height));
        let first = (offset / STEP) as usize;
        for (index, row) in self.rows.iter().enumerate().skip(first) {
            let y = (index as f32 + 0.5) * STEP - offset;
            if y >= self.height + STEP * 0.5 {
                break;
            }
            let fade = |past: f32, distance: f32| {
                1. - (past / 16.).clamp(0., 1.)
                    * (1. - distance / (self.height * 0.1)).clamp(0., 1.)
            };
            c.alpha = alpha * fade(offset, y).min(fade(limit - offset, self.height - y));
            c.sub(INSET, top + y, row, SIZE, DIM, width);
        }
        c.alpha = alpha;
        c.clip = None;
        moving
    }
}

impl Ui<'_, '_> {
    pub(super) fn download_ring(&mut self, x: f32, y: f32, r: f32, thickness: f32) {
        self.c.arc(
            x,
            y,
            r,
            self.m.download.share(self.a.now),
            thickness,
            ORANGE,
        );
    }
    pub(super) fn update(&mut self) {
        self.header("ОБНОВЛЕНИЕ");
        let stage = &self.a.update;
        let info = stage.info();
        let version = info.map_or(VERSION, |r| r.version.as_str());
        let width = self.c.measure(version, 30., Face::Bold).min(136.);
        self.c.text(INSET, 59., version, 30., WHITE, width);
        let (detail, label) = match stage {
            Stage::Idle => ("", "Проверить"),
            Stage::Checking => ("проверяю…", "Проверяю…"),
            Stage::Failed(_) => ("не получилось", "Попробовать ещё раз"),
            Stage::Current => ("последняя версия", "Проверить ещё раз"),
            Stage::Available(_) | Stage::Downloading(..) => (
                concat!("вместо ", env!("CARGO_PKG_VERSION")),
                "Обновить и перезапустить",
            ),
        };
        let x = INSET + width + 9.;
        self.c.sub(x, 65., detail, 13.5, DIM, self.w - INSET - x);
        if let Some(notes) = &mut self.assets.notes {
            self.assets.scroll_range = (0., notes.overflow());
            self.m.active |= notes.draw(self.c, self.a.scroll, self.input.dt);
        }
        let button = rect(14., self.h - 50., self.w - 28., 36.);
        match stage {
            Stage::Downloading(done, info) => {
                self.download_ring(33., button.cy(), 9.5, 3.);
                self.c.text(56., button.cy(), "Скачиваю", 13.5, WHITE, 105.);
                let bytes = format!("{} из {} МБ", done >> 20, info.size >> 20);
                self.c
                    .right(self.w - INSET, button.cy(), &bytes, 13.5, DIM, 132.);
            }
            Stage::Available(_) => self.button(button, label, ORANGE, 0, 13.5, Action::Install),
            Stage::Checking => {
                self.c.rounded(button, 14., CHIP, 1.);
                self.c
                    .center(button.cx(), button.cy(), label, 13.5, SECOND, button.w);
            }
            _ => {
                if let Stage::Failed(reason) = stage {
                    self.c
                        .sub(INSET, 86., reason, 11.5, DIM, self.w - 2. * INSET);
                }
                self.button(button, label, CHIP, WHITE, 13.5, Action::Check);
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn notes_scroll_under_fixed_controls_and_download_survives_closing_the_page() {
        let mut r = Renderer::new().unwrap();
        let mut a = preview::sample(View::Loading);
        a.forced = None;
        a.open(Some(View::Update));
        let top = r.render(&a, 1., Input::default());
        assert!(top.scroll_range.1 >= 54.);
        assert!(top.hits.iter().all(|h| h.action != Action::Install));
        a.scroll = top.scroll_range.1 as usize;
        let end = r.render(&a, 1., Input::default());
        let stride = top.pix.width() as usize * 4;
        let header = (top.top as usize + 106) * stride;
        let footer = header + MAX_HEIGHT as usize * stride;
        assert_eq!(top.pix.data()[..header], end.pix.data()[..header]);
        assert_ne!(
            top.pix.data()[header..footer],
            end.pix.data()[header..footer]
        );
        assert_eq!(top.pix.data()[footer..], end.pix.data()[footer..]);
        a.open(None);
        assert_eq!(a.view(), View::Loading);
        let early = r.render(&a, 1., Input::default());
        if let Stage::Downloading(n, info) = &mut a.update {
            *n = info.size;
        }
        let step = Input {
            dt: Some(1. / 60.),
            ..Default::default()
        };
        r.render(&a, 1., step);
        a.tick(a.now + 0.1);
        let mid = r.render(&a, 1., step);
        a.tick(a.now + 0.4);
        let full = r.render(&a, 1., step);
        let ring = |frame: &Frame| {
            frame
                .pix
                .data()
                .chunks_exact(frame.pix.width() as usize * 4)
                .map(|row| {
                    row[..32 * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|pixel| pixel[0] > 160)
                        .count()
                })
                .sum::<usize>()
        };
        assert!(ring(&early) < ring(&mid) && ring(&mid) < ring(&full));
    }
}
