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
            bar_percent: None,
            live_without_timeline: false,
            cover: Some(album()),
            color: 0xffbc77,
        },
        signal: crate::spectrum::Signal::Peak(0.46),
        notice: Notice {
            title: "Подключено к Wi-Fi".into(),
            detail: "Домашняя сеть".into(),
            kind: crate::app::NoticeKind::Wifi(true),
            target: None,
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
        update::Stage::Downloading(32 << 20, Arc::new(update::ReleaseInfo {
            version: "1.0.0".into(),
            size: 100 << 20,
            notes: vec![
                "Кот Бас кивает в такт музыке и засыпает на паузе. Наведите на него курсор, чтобы увидеть часы.".into(),
                "Выбор фона плеера и анимации строк с предварительным просмотром в меню оформления.".into(),
                "Прокручивайте текст песни вручную и возвращайтесь к текущей строке одним нажатием.".into(),
                "В новом микшере общая громкость закреплена сверху, а приложения можно узнать по их значкам.".into(),
                "Выбирайте монитор в настройках или перемещайте остров вслед за активным окном.".into(),
                "Открывайте файлы с полки и перетаскивайте их в другие приложения, не перемещая оригиналы.".into(),
            ],
        }))
    } else {
        update::Stage::Current
    };
    a
}

/// Use the offline landscape as a photo; the other tiles have no shell metadata.
pub fn shelf_sample(renderer: &mut Renderer) -> App {
    let mut app = sample(View::Shelf);
    let photo = Arc::unwrap_or_clone(app.media.cover.take().unwrap());
    renderer.assets.thumbs.insert(
        app.cfg.shelf[0].clone(),
        Some(Arc::new(ShelfPicture::Photo(photo))),
    );
    app
}
pub fn render_all(dir: &Path, scale: f32) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut renderer = Renderer::new()?;
    for &view in View::ALL {
        let app = if view == View::Shelf {
            shelf_sample(&mut renderer)
        } else {
            sample(view)
        };
        let frame = renderer.render(&app, scale, Input::default());
        frame
            .pix
            .save_png(dir.join(format!("{view:?}.png")))
            .map_err(|e| e.to_string())?;
    }
    let mut cat = App::default();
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
    fn hovering_a_track_title_keeps_its_letter_spacing_and_settles_without_bounce() {
        let mut a = sample(View::Media);
        a.lines.clear();
        a.timer = Default::default();
        a.media.playing = false;
        a.cfg.set(Flag::LyricParting, true);
        for scale in [1., 1.25, 1.5, 2.] {
            let mut r = Renderer::new().unwrap();
            let rest = r.render(&a, scale, Input::default());
            let mut previous = rest.scale;
            let mut draw = |x| {
                a.now += 1. / 60.;
                r.render(
                    &a,
                    scale,
                    Input {
                        dt: Some(1. / 60.),
                        pointer: Some((x, 17.)),
                        ..Default::default()
                    },
                )
            };
            for _ in 0..45 {
                let frame = draw(12.);
                assert!(frame.scale >= previous && frame.scale <= scale * 1.07);
                previous = frame.scale;
            }
            let before = draw(12.);
            let mut after = draw(100.);
            for _ in 0..18 {
                after = draw(100.);
            }
            let text = |f: &Frame| {
                let l = (f.center as f32 + (f.left + 38.) * f.scale).ceil() as usize;
                let r = (f.center as f32 + (f.left + f.width - 42.) * f.scale).floor() as usize;
                f.pix
                    .data()
                    .chunks_exact(f.pix.width() as usize * 4)
                    .flat_map(|row| row[l * 4..r * 4].iter().copied())
                    .collect::<Vec<_>>()
            };
            assert!(
                text(&before) == text(&after),
                "moving across a title must not scatter its letters"
            );
        }
    }
    #[test]
    fn clocks_fill_their_rows_and_leave_clearance_for_bass_and_the_date() {
        let mut r = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            for (view, bass) in [
                (View::Idle, false),
                (View::Idle, true),
                (View::IdleBig, false),
            ] {
                let mut a = sample(view);
                a.clock = "08:58".into();
                a.cfg.set(Flag::Bass, bass);
                let f = r.render(
                    &a,
                    scale,
                    Input {
                        pointer: bass.then_some((80., 17.)),
                        ..Default::default()
                    },
                );
                let big = view == View::IdleBig;
                let right = if big {
                    205.
                } else if bass {
                    62.
                } else {
                    118.
                };
                let mut top = 100.;
                let mut bottom = 0.;
                for (i, p) in f.pix.data().as_chunks::<4>().0.iter().enumerate() {
                    if p[0] < 140 || p[1] < 140 || p[2] < 140 {
                        continue;
                    }
                    let w = f.pix.width() as usize;
                    let (x, y) = f.local((i % w) as i32, (i / w) as i32);
                    if x > 0. && x < right && y > 1. && y < if big { 80. } else { 33. } {
                        top = f32::min(top, y);
                        bottom = f32::max(bottom, y);
                    }
                }
                assert!(
                    bottom - top + 1. / f.scale >= if big { 35. } else { 10.5 },
                    "{view:?} {scale}: {top}..{bottom}"
                );
                assert!(bottom < if big { 76. } else { 28. });
            }
        }
    }
    #[test]
    fn transparent_corners_and_pixels_beyond_the_window_do_not_wake_bass() {
        let mut a = sample(View::Idle);
        a.cfg.set(Flag::Bass, true);
        let mut r = Renderer::new().unwrap();
        let f = r.render(&a, 1.25, Input::default());
        assert!(f.contains((f.width / 2., 17.)));
        assert!(!f.contains((0., 0.)));
        assert!(!f.contains((f.width - 1., 1.)));
        assert!(!f.contains(f.local(f.pix.width() as i32 + f.center, f.top + 5)));
    }

    #[test]
    fn late_lyrics_slide_controls_down_without_shrinking_the_cover_or_exposing_a_hidden_link() {
        let mut r = Renderer::new().unwrap();
        let mut a = sample(View::MediaBig);
        let lyrics = std::mem::take(&mut a.lines);
        let ready = r.render(&a, 1.25, Input::default());
        let bounds = |frame: &Frame, action| {
            frame
                .hits
                .iter()
                .find(|h| h.action == action)
                .map(|h| h.bounds)
        };
        let art = Action::Player(crate::app::Transport::Open);
        let play = Action::Player(crate::app::Transport::Toggle);
        let words = Action::Open(View::Karaoke);
        a.lines = lyrics;
        let tick = Input {
            dt: Some(1. / 60.),
            ..Input::default()
        };
        let start = r.render(&a, 1.25, tick);
        assert_eq!(bounds(&start, art), bounds(&ready, art));
        assert!(bounds(&start, words).is_none());
        assert!(bounds(&start, play).unwrap().y > bounds(&ready, play).unwrap().y);
        let full = r.render(&a, 1.25, Input::default());
        assert!(bounds(&full, words).is_some());
        assert_eq!(
            bounds(&full, play).unwrap().y - bounds(&ready, play).unwrap().y,
            74.
        );
    }

    #[test]
    fn cover_scrolls_both_ways_without_a_seam_and_releases_the_outgoing_image() {
        let mut r = Renderer::new().unwrap();
        let mut a = sample(View::MediaBig);
        let solid = |color| {
            let mut img = Pixmap::new(160, 160).unwrap();
            img.fill(color);
            Some(Arc::new(img))
        };
        for direction in [-1, 1] {
            a.media.cover = solid(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
            r.render(&a, 1.5, Input::default());
            a.direction = direction;
            a.skip_at = a.now;
            a.media.cover = solid(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
            let tick = Input {
                dt: Some(1. / 60.),
                ..Input::default()
            };
            r.render(&a, 1.5, tick);
            a.tick(a.now + 0.46 * (1. - 0.5f64.powf(0.25)));
            let middle = r.render(&a, 1.5, tick);
            let pixel = |f: &Frame, i: i32| {
                f.pix
                    .pixel(
                        (f.center + ((f.left + 52.) * f.scale) as i32 + i) as u32,
                        (f.top + 78) as u32,
                    )
                    .unwrap()
            };
            assert_eq!(pixel(&middle, -24 * direction).red(), 255);
            assert_eq!(pixel(&middle, 24 * direction).blue(), 255);
            for i in -40..40 {
                let p = pixel(&middle, i);
                assert!(u16::from(p.red()) + u16::from(p.blue()) >= 254);
            }
            a.tick(a.now + 0.5);
            let end = r.render(&a, 1.5, tick);
            assert!((-40..40).all(|x| pixel(&end, x).blue() == 255));
        }
    }

    #[test]
    fn pointer_text_requires_live_playback_and_enabled_setting() {
        let mut a = sample(View::Media);
        let mut r = Renderer::new().unwrap();
        a.reduced_motion = true;
        let screen = (0, 0, 1280, 720);
        let cursor = (1240, 700);
        assert!(r.pointer_lyric(&a, 1., cursor, screen, false).is_none());
        a.cfg.set(Flag::PointerLyric, true);
        let (x, y, img) = r.pointer_lyric(&a, 1., cursor, screen, false).unwrap();
        assert!(
            x >= 0 && y >= 0 && x + img.width() as i32 <= 1280 && y + img.height() as i32 <= 720
        );
        assert!(img.data().iter().any(|c| *c != 0));
        a.media.playing = false;
        assert!(r.pointer_lyric(&a, 1., cursor, screen, false).is_none());
    }

    #[test]
    fn appearance_tiles_choose_independently_and_leave_swatches_reachable() {
        use crate::app::Choice;
        let mut r = Renderer::new().unwrap();
        let mut a = sample(View::Look);
        for (which, n) in [(Choice::Backdrop, 3), (Choice::Change, 2)] {
            let row = Action::Preview(which);
            let f = r.render(&a, 1., Input::default());
            assert!(f.hits.iter().any(|h| h.action == row));
            a.apply(row);
            let f = r.render(&a, 1., Input::default());
            let tile = f
                .hits
                .iter()
                .find(|h| h.action == Action::Choose(which, n))
                .unwrap();
            assert!(tile.bounds.y + tile.bounds.h <= f.height);
            let action = f.hit((tile.bounds.cx(), tile.bounds.cy())).unwrap().action;
            a.apply(action);
            a.scroll = 72;
            let f = r.render(&a, 1., Input::default());
            assert!(
                f.hits
                    .iter()
                    .any(|h| h.action == Action::Choose(Choice::Accent, 0))
            );
            assert!(
                f.hits
                    .iter()
                    .all(|h| h.bounds.y >= 0. && h.bounds.y + h.bounds.h <= f.height)
            );
        }
        assert_eq!((a.cfg.backdrop, a.cfg.lyric_change), (3, 2));
    }
    #[test]
    fn karaoke_manual_scroll_does_not_follow_new_lines_until_released() {
        let mut r = Renderer::new().unwrap();
        let mut a = sample(View::Karaoke);
        a.karaoke_offset = 130.;
        a.karaoke_resume = a.now + 5.;
        let first = |f: Frame| {
            f.hits
                .into_iter()
                .find(|h| matches!(h.action, Action::Player(crate::app::Transport::Seek(_))))
                .unwrap()
                .action
        };
        let manual = first(r.render(&a, 1., Input::default()));
        a.tick(54.9);
        assert_eq!(manual, first(r.render(&a, 1., Input::default())));
        a.apply(Action::FollowLyrics);
        assert_ne!(manual, first(r.render(&a, 1., Input::default())));
        a.media.seekable = false;
        let f = r.render(&a, 1., Input::default());
        assert!(
            !f.hits
                .iter()
                .any(|h| matches!(h.action, Action::Player(crate::app::Transport::Seek(_))))
        );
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
        assert_eq!(alpha(&glass), 153);
        assert_eq!(
            glass
                .pix
                .pixel(glass.center as u32 - 50, glass.top as u32 + 19)
                .unwrap()
                .red(),
            0
        );
        a.cfg.mode = Mode::Game;
        let solid = r.render(&a, 1.25, Input::default());
        assert_eq!(alpha(&solid), 255);
        assert!(!r.glass_visible());
    }
    #[test]
    fn glass_and_rim_reverse_from_the_visible_frame_without_leaving_a_backdrop() {
        let mut r = Renderer::new().unwrap();
        let mut a = sample(View::Idle);
        a.cfg.accent = 0xff0000;
        let sample = |f: Frame| {
            let x = f.center as u32 - 46;
            let y = f.top as u32;
            let rim = f.pix.pixel(x, y).unwrap();
            (
                rim.red(),
                rim.blue(),
                f.pix.pixel(x, y + 28).unwrap().alpha(),
            )
        };
        let frame = Input {
            dt: Some(0.02),
            ..Default::default()
        };
        let rest = sample(r.render(&a, 2., Input::default()));
        a.cfg.accent = 0x0000ff;
        a.cfg.set(Flag::Glass, true);
        assert_eq!(sample(r.render(&a, 2., frame)), rest);
        a.now += 0.15;
        let mid = sample(r.render(&a, 2., frame));
        assert!(mid.0 < rest.0 && mid.1 > rest.1 && mid.2 < rest.2);
        a.cfg.set(Flag::Glass, false);
        assert_eq!(sample(r.render(&a, 2., frame)), mid);
        assert!(r.glass_visible());
        a.now += 0.5;
        let end = sample(r.render(&a, 2., frame));
        assert_eq!(end.2, 255);
        assert!(end.1 > end.0 && !r.glass_visible());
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
    fn mode_rows_slide_independently_and_rapid_display_changes_end_on_the_last_selection() {
        use crate::{app::Choice, config::Monitor};
        let mut r = Renderer::new().unwrap();
        let mut a = sample(View::Settings);
        a.displays.push(Monitor {
            id: "HDMI2".into(),
            name: "Экран 12 · 3840×2160".into(),
            ..Default::default()
        });
        let settings = r.render(&a, 1.25, Input::default());
        a.forced = Some(View::Modes);
        r.leave(settings, View::Modes);
        let tick = Input {
            dt: Some(0.04),
            ..Default::default()
        };
        let mut f = r.render(&a, 1.25, tick);
        assert!(f.hits.is_empty());
        for _ in 0..2 {
            f = r.render(&a, 1.25, tick);
        }
        assert!(f.hits.iter().any(|h| h.action == Action::Monitor));
        assert!(
            !f.hits
                .iter()
                .any(|h| h.action == Action::Choose(Choice::Mode, 2))
        );
        for _ in 0..46 {
            f = r.render(&a, 1.25, tick);
        }
        let b = f
            .hits
            .iter()
            .find(|h| h.action == Action::Monitor)
            .unwrap()
            .bounds;
        let pos = (b.cx(), b.cy());
        let switch = f.hit(pos).unwrap().action;
        a.apply(switch);
        let first = r.render(&a, 1.25, tick);
        a.tick(a.now + 0.02);
        a.apply(switch);
        r.render(&a, 1.25, tick);
        assert_eq!(a.cfg.monitor, "HDMI2");
        a.tick(a.now + 0.3);
        let last = r.render(&a, 1.25, tick);
        let steady = r.render(&a, 1.25, Input::default());
        assert_ne!(first.pix.data(), last.pix.data());
        assert_eq!(last.pix.data(), steady.pix.data());
        a.displays.clear();
        a.apply(switch);
        assert!(a.cfg.monitor.is_empty());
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
