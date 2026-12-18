//! Deterministic, offline inputs for reviewing layouts without changing user settings or playback.
use super::*;
use crate::{
    activity,
    app::{Audio, Channel, Headset, Media, Notice},
    lyrics, obs, update,
    weather::{Forecast, Hour, Place, Sky},
};
use std::path::Path;

fn album() -> Arc<Pixmap> {
    let mut p = Pixmap::new(160, 160).unwrap();
    for (i, pixel) in p.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (i % 160) as f32;
        let y = (i / 160) as f32;
        let mut color = mix(0x382766, 0xff9364, y / 95.);
        if (x - 103.).hypot(y - 60.) < 29. {
            color = 0xffdf9b;
        }
        for (j, c) in [0x824777, 0x492b64, 0x201638, 0x100929]
            .into_iter()
            .enumerate()
        {
            let ridge = 84.
                + j as f32 * 18.
                + (x * 0.052 + j as f32 * 2.7).sin() * 13.
                + (x * 0.14).cos() * 2.8;
            if y > ridge {
                color = c;
            }
        }
        pixel.copy_from_slice(&[(color >> 16) as u8, (color >> 8) as u8, color as u8, 255]);
    }
    Arc::new(p)
}
pub fn sample(v: View) -> App {
    let mut a = App {
        forced: Some(v),
        now: 50.,
        clock: "17:23".into(),
        date: "среда, 7 октября".into(),
        battery: Some((78, true)),
        focus: true,
        headset: Some(Headset {
            name: "Наушники".into(),
            charge: 74,
            kind: Gadget::Headphones,
        }),
        audio: Audio {
            master: Channel {
                label: "Динамики".into(),
                level: 0.46,
                ..Default::default()
            },
            apps: ["Браузер", "Медиаплеер", "Видеосвязь"]
                .iter()
                .enumerate()
                .map(|(i, s)| Channel {
                    id: (i + 1) as u32,
                    label: s.to_string(),
                    level: [0.85, 0.63, 0.37][i],
                    muted: i == 2,
                })
                .collect(),
            ..Default::default()
        },
        media: Media {
            title: "Вечерний эфир".into(),
            artist: "Студия «Горизонт»".into(),
            source_name: "Плеер".into(),
            source: "Example".into(),
            position: 79.,
            stamp: 50.,
            duration: 218.,
            playing: true,
            rate: 1.,
            seekable: true,
            cover: Some(album()),
            color: 0xffbc77,
        },
        levels: [0.32, 0.78, 0.56, 0.95, 0.45, 0.61, 0.19, 0.43],
        notice: Notice {
            title: "Подключено к Wi-Fi".into(),
            detail: "Домашняя сеть".into(),
            icon: '\u{e701}',
            folder: None,
        },
        obs: obs::Status {
            link: obs::Link::Ready,
            scene: "Камера".into(),
            recording: matches!(v, View::Record | View::RecordBig),
            seconds: 86.,
            bytes: 72400000,
            ..Default::default()
        },
        obs_stamp: 50.,
        ..Default::default()
    };
    if matches!(v, View::Timer | View::TimerBig | View::Media) {
        a.timer.start(900., -104.);
    }
    a.cfg.set(Flag::Dots, true);
    a.cfg.backdrop = 2;
    let verse = [
        "Свет в окне на том берегу",
        "Тёплый ветер гуляет по крышам",
        "Вечер рисует на стёклах волну",
        "Город становится тише",
        "Где-то внизу зажигают огни",
        "Мимо плывут электрички",
        "Голос в эфире просит — звони",
        "И шелестят страницы",
    ];
    a.lines = (0..48)
        .map(|i| lyrics::Line {
            at: i as f64 * 4.5,
            text: verse[i % verse.len()].into(),
        })
        .collect();
    if matches!(v, View::Activity | View::Activities) {
        a.cfg.set(Flag::Activities, true);
        a.activities
            .push(activity::caption("explorer", "Выполнено 37%").unwrap());
        a.activities
            .push(activity::caption("7zg", "82 % · Распаковка архива").unwrap());
    }
    if v == View::Shelf {
        a.cfg.shelf = [
            "Фото.jpg",
            "Проект.zip",
            "Отчёт.pdf",
            "Заметки.txt",
            "README.md",
        ]
        .map(PathBuf::from)
        .to_vec();
    }
    let now = Hour {
        at: 17,
        degrees: 12,
        sky: Sky::Cloudy,
        night: false,
    };
    a.forecast = Some(Forecast {
        now,
        feels: 10,
        wind: 3,
        hours: [
            Sky::Cloudy,
            Sky::Overcast,
            Sky::Rain,
            Sky::Clear,
            Sky::Clear,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, sky)| Hour {
            at: 18 + i as u8,
            degrees: 12 - i as i32,
            sky,
            night: i > 2,
        })
        .collect(),
    });
    let p = Place {
        name: "Алматы".into(),
        region: "Казахстан".into(),
        lat: 43.24,
        lon: 76.92,
    };
    a.cfg.place = Some(p.clone());
    a.search = "Алма".into();
    a.results = vec![p];
    a.update = if v == View::Loading {
        update::Stage::Downloading(32, 100)
    } else {
        update::Stage::Current
    };
    a
}

pub fn render_all(dir: &Path, scale: f32) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut renderer = Renderer::new()?;
    for &view in View::ALL {
        let app = sample(view);
        let frame = renderer.render(&app, scale, Input::default());
        frame
            .pix
            .save_png(dir.join(format!("{view:?}.png")))
            .map_err(|e| e.to_string())?;
    }
    let mut cat = sample(View::Idle);
    cat.cfg.set(Flag::Bass, true);
    cat.cfg.gap = 14;
    renderer
        .render(&cat, scale, Input::default())
        .pix
        .save_png(dir.join("Bass.png"))
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn all_views_render_and_controls_fit_at_three_scales() {
        let mut r = Renderer::new().unwrap();
        for &v in View::ALL {
            let a = sample(v);
            for scale in [0.85, 1.25, 2.] {
                let f = r.render(&a, scale, Input::default());
                assert!(
                    f.pix
                        .data()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|p| p[3] > 200 && p[0] > 100),
                    "{v:?}"
                );
                assert_eq!(f.pix.data()[3], 0, "transparent corner {v:?}");
                for hit in f.hits {
                    let b = hit.bounds;
                    assert!(
                        b.w > 0.
                            && b.h > 0.
                            && b.x >= 0.
                            && b.y >= 0.
                            && b.x + b.w <= f.pix.width() as f32 / scale + 1.
                            && b.y + b.h <= f.height + 1.,
                        "{v:?} {hit:?}"
                    );
                }
            }
        }
    }
    #[test]
    fn pointer_text_requires_live_playback_and_enabled_setting() {
        let mut a = sample(View::Media);
        let mut r = Renderer::new().unwrap();
        assert!(r.pointer_lyric(&a, 1., 0.).is_none());
        a.cfg.set(Flag::PointerLyric, true);
        assert!(
            r.pointer_lyric(&a, 1., 0.)
                .unwrap()
                .data()
                .iter()
                .any(|c| *c != 0)
        );
        a.media.playing = false;
        assert!(r.pointer_lyric(&a, 1., 0.).is_none());
    }

    #[test]
    fn cache_keeps_the_background_but_refreshes_glass_and_foreground() {
        let mut r = Renderer::new().unwrap();
        let mut a = sample(View::Idle);
        let original = r.render(&a, 1.25, Input::default());
        assert!(r.base.is_some());
        let stable = r.render(&a, 1.25, Input::default());
        assert_eq!(original.pix.data(), stable.pix.data());
        a.clock = "20:00".into();
        let different = r.render(&a, 1.25, Input::default());
        assert_ne!(original.pix.data(), different.pix.data());
        a.cfg.set(Flag::Glass, true);
        let glass = r.render(&a, 1.25, Input::default());
        let alpha = |f: &Frame| {
            f.pix
                .pixel(f.center as u32 - 50, f.top as u32 + 19)
                .unwrap()
                .alpha()
        };
        assert_eq!(alpha(&original), 255);
        assert!((140..210).contains(&alpha(&glass)));
    }
    #[test]
    fn round_trip_click_coordinates_and_adjacent_bubbles() {
        let mut r = Renderer::new().unwrap();
        let mut a = sample(View::Media);
        a.obs.recording = true;
        a.cfg.shelf.push("example.txt".into());
        for scale in [0.85, 1., 1.5, 2.6] {
            let f = r.render(&a, scale, Input::default());
            for v in [View::RecordBig, View::TimerBig, View::Shelf] {
                let target = f.hits.iter().find(|h| h.action == Action::Open(v)).unwrap();
                let x = f.center + ((target.bounds.cx() + f.left) * f.scale).round() as i32;
                let y = f.top + (target.bounds.cy() * f.scale).round() as i32;
                let hit = f.hit(f.local(x, y)).unwrap();
                assert_eq!(hit.action, Action::Open(v));
                assert!(f.pix.pixel(x as u32, y as u32).unwrap().alpha() > 120);
            }
        }
    }
    #[test]
    fn karaoke_wraps_long_lines_and_releases_layout_when_closed() {
        let mut r = Renderer::new().unwrap();
        let mut a = sample(View::Karaoke);
        let before = r.render(&a, 1., Input::default()).scroll_range;
        a.lines[17].text = "слово ".repeat(15);
        let f = r.render(&a, 1., Input::default());
        assert!(f.scroll_range.0 < 0. && f.scroll_range.1 > 0.);
        assert!(f.scroll_range.1 - f.scroll_range.0 > before.1 - before.0);
        a.forced = Some(View::Idle);
        r.render(&a, 1., Input::default());
        assert!(r.assets.karaoke.is_none());
    }
}
