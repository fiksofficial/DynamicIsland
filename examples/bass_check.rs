use dynamic_island::{
    app::{App, Choice, Media, View},
    config::Flag,
    spectrum::{Signal, Spectrum},
    ui::{Input, Renderer, preview},
};
use std::{f32::consts::TAU, path::PathBuf};
fn main() {
    let dir = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .expect("cargo run --example bass_check -- <output-directory>"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let mut r = Renderer::new().unwrap();
    let mut a = App {
        clock: "17:23".into(),
        ..App::default()
    };
    a.cfg.set(Flag::Bass, true);
    a.cfg.gap = 14;
    let mut audio = Spectrum::new(48000);
    for i in 0..300 {
        let now = i as f64 / 30.;
        a.tick(now);
        let pointer = (15..68).contains(&i).then_some((95., 17.));
        let pull = if (40..65).contains(&i) {
            (i - 40) as f32 * 5.
        } else {
            0.
        };
        if i == 90 {
            a.media = Media {
                title: "Свет в окне".into(),
                artist: "Эфир".into(),
                playing: true,
                color: 0x8fd4ff,
                cover: preview::sample(View::Media).media.cover,
                ..Default::default()
            };
        }
        if i == 163 {
            a.media.title = "Море".into();
            a.shake_until = now + 1.5;
        }
        if i == 185 {
            a.media.playing = false;
        }
        if a.media.playing {
            for j in 0..1600 {
                let t = (i * 1600 + j) as f32 / 48000.;
                audio.feed(
                    (t * 74. * TAU).sin() * (-11. * (t * 2.).fract()).exp() * 0.5
                        + (t * 6700. * TAU).sin() * (-12. * (t * 2. + 0.55).fract()).exp() * 0.2,
                );
            }
            a.signal = Signal::Bands(audio.analyze());
        }
        let f = r.render(
            &a,
            2.,
            Input {
                dt: (i > 0).then_some(1. / 30.),
                pointer,
                pull,
                ..Input::default()
            },
        );
        f.pix
            .save_png(dir.join(format!("frame{i:03}.png")))
            .unwrap();
        if i == 30 {
            assert!(f.scale > 2.12);
        }
        if i == 60 {
            assert!(f.height > 60.);
        }
    }
    for view in [
        View::Media,
        View::TimerSet,
        View::TimerBig,
        View::Notice,
        View::Headset,
    ] {
        let mut a = preview::sample(view);
        a.now = 0.;
        if view == View::Headset {
            a.headset.as_mut().unwrap().charge = 9;
        }
        if view == View::Notice {
            a.timer.start(0.02, 0.);
            a.tick(0.03);
        }
        if view == View::TimerBig {
            a.timer.start(10.4, 0.);
        }
        if view == View::TimerSet {
            a.minutes = 10;
        }
        if view == View::Media {
            a.timer = Default::default();
            a.lines.clear();
            a.obs.recording = false;
        }
        if view == View::Headset {
            r.render(&App::default(), 1., Input::default());
        }
        for j in 0..48 {
            let t = 0.03 + j as f64 / 30.;
            a.tick(t);
            if j == 6 {
                a.minutes = 9;
                if view == View::Media {
                    a.timer.start(730., t);
                }
            }
            if j == 18 {
                a.minutes = 25;
            }
            if j == 24 && view == View::Media {
                a.obs.recording = true;
                a.cfg.shelf.push("test.png".into());
            }
            if j == 35 && view == View::Media {
                a.forced = Some(View::TimerBig);
            }
            let frame = r.render(
                &a,
                1.5,
                Input {
                    dt: (j > 0 || view == View::Headset).then_some(1. / 30.),
                    ..Default::default()
                },
            );
            frame
                .pix
                .save_png(dir.join(format!("{view:?}-{j:02}.png")))
                .unwrap();
        }
    }
    let mut a = preview::shelf_sample(&mut r);
    a.cfg.shelf.push("Музыка.wav".into());
    for i in 0..50 {
        a.tick(a.now + 1. / 30.);
        match i {
            6 => a.scroll = 1,
            24 => {
                a.apply(dynamic_island::app::Action::Remove(5));
            }
            38 => {
                a.apply(dynamic_island::app::Action::Clear);
            }
            46 => a.dragging_files = true,
            _ => {}
        }
        let f = r.render(
            &a,
            1.5,
            Input {
                dt: (i != 0).then_some(1. / 30.),
                pointer: (12..24).contains(&i).then_some((354., 48.)),
                ..Default::default()
            },
        );
        f.pix
            .save_png(dir.join(format!("Shelf-{i:02}.png")))
            .unwrap();
    }
    let mut a = preview::sample(View::RecordSet);
    for link in [
        dynamic_island::obs::Link::Closed,
        dynamic_island::obs::Link::Disabled,
        dynamic_island::obs::Link::Refused,
        dynamic_island::obs::Link::Ready,
    ] {
        a.obs.link = link;
        a.obs.busy = true;
        let f = r.render(&a, 1.5, Input::default());
        assert!(
            !f.hits
                .iter()
                .any(|h| matches!(h.action, dynamic_island::app::Action::Obs(_)))
        );
        f.pix
            .save_png(dir.join(format!("OBS-{link:?}.png")))
            .unwrap();
    }
    a.forced = None;
    a.recording_saved("Вечерний эфир.mkv".into(), 3705.25);
    r.render(&a, 1.5, Input::default())
        .pix
        .save_png(dir.join("OBS-Saved.png"))
        .unwrap();
    let mut a = preview::sample(View::Settings);
    r.render(&a, 1.5, Input::default());
    a.forced = Some(View::Modes);
    for i in 0..30 {
        a.tick(a.now + 1. / 30.);
        let frame = r.render(
            &a,
            1.5,
            Input {
                dt: Some(1. / 30.),
                ..Default::default()
            },
        );
        frame
            .pix
            .save_png(dir.join(format!("Modes-{i:02}.png")))
            .unwrap();
    }
    let mut a = preview::sample(View::Loading);
    a.forced = Some(View::Update);
    for i in 0..2 {
        let frame = r.render(&a, 1.5, Input::default());
        a.scroll = frame.scroll_range.1 as usize;
        frame
            .pix
            .save_png(dir.join(format!("Update-{i}.png")))
            .unwrap();
    }
    a.forced = Some(View::Weather);
    a.forecast = None;
    a.weather_issue = Some(dynamic_island::weather::Issue::NoLocation);
    r.render(&a, 1.5, Input::default())
        .pix
        .save_png(dir.join("Location.png"))
        .unwrap();
    for pull in [0., 14., 28., 42.] {
        let frame = r.render(
            &a,
            2.,
            Input {
                edge: true,
                pressed: true,
                pull,
                ..Default::default()
            },
        );
        frame
            .pix
            .save_png(dir.join(format!("Strip-{pull}.png")))
            .unwrap();
    }
    for which in [Choice::Backdrop, Choice::Change] {
        let mut a = preview::sample(View::Look);
        a.preview = Some(which);
        let f = r.render(&a, 1.5, Input::default());
        f.pix.save_png(dir.join(format!("{which:?}.png"))).unwrap();
    }
    for k in 0..4 {
        let mut p = preview::sample(View::MediaBig);
        p.cfg.backdrop = k;
        let f = r.render(
            &p,
            1.5,
            Input {
                pointer: Some((158., 181.)),
                ..Input::default()
            },
        );
        f.pix.save_png(dir.join(format!("player{k}.png"))).unwrap();
    }
}
