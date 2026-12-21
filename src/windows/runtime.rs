use super::{
    audio, clipboard,
    glass::Glass,
    graphics,
    instance::{self, Instance},
    qr,
    services::{Output, Services},
    settings,
    shelf::{self, DropEvent},
    system,
    window::{self, Event, Window},
};
use crate::{
    app::{Action, App, Gadget, Headset, NoticeKind, NoticeTarget, Slider, Transport, View},
    config::{Flag, Mode, Settings, choose_monitor},
    motion::{Gesture, Grab, Spring},
    ui::{Frame, Hit, Input, Renderer, preview},
    update::Stage,
};
use std::{
    ffi::OsString,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::Instant,
};
use windows::Win32::{
    Foundation::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Clone, Copy)]
struct SliderGrab {
    kind: Slider,
    share: f32,
    start: i32,
    travel: f32,
}
impl SliderGrab {
    fn start(a: &App, hit: Hit, local: f32, start: i32, scale: f32) -> Option<Self> {
        let Action::Slide(kind) = hit.action else {
            return None;
        };
        let x = local - hit.bounds.x;
        let inset = if kind == Slider::Seek { 0. } else { 11. };
        let travel = (hit.bounds.w - 2. * inset).max(1.);
        let share = a
            .slider_value(kind)
            .filter(|value| (x - inset - value * travel).abs() <= 14.)
            .unwrap_or_else(|| ((x - inset) / travel).clamp(0., 1.));
        Some(Self {
            kind,
            share,
            start,
            travel: travel * scale,
        })
    }
    fn fraction(self, x: i32) -> f32 {
        // Base every update on the original screen-space travel, even when the slider
        // itself is resizing or moving the overlay under a stationary cursor.
        (self.share + (x - self.start) as f32 / self.travel).clamp(0., 1.)
    }
}
struct Press {
    first: POINT,
    last: POINT,
    at: f64,
    speed: (f32, f32),
    hit: Option<Hit>,
    slider: Option<SliderGrab>,
    edge: bool,
    compact: bool,
    grab: Grab,
    scale: f32,
}
impl Press {
    fn delta(&self, p: POINT) -> (f32, f32) {
        (
            (p.x - self.first.x) as f32 / self.scale,
            (p.y - self.first.y) as f32 / self.scale,
        )
    }
    fn sample(&mut self, p: POINT, now: f64) {
        let dt = (now - self.at) as f32;
        if dt < 0.004 || p == self.last {
            return;
        }
        let k = 1. - (-dt / 0.03).exp();
        self.speed.0 += (((p.x - self.last.x) as f32 / self.scale / dt) - self.speed.0) * k;
        self.speed.1 += (((p.y - self.last.y) as f32 / self.scale / dt) - self.speed.1) * k;
        self.at = now;
        self.last = p;
    }
}

// Window-space animation is independent of the page springs. In particular a
// monitor DPI change must not alter the physical distance of an active drag.
struct Presentation {
    beside_live: bool,
    live_bounds: Option<RECT>,
    started: Option<f64>,
    closing: Option<f64>,
    zoom: Spring,
    offset: Spring,
    scale: Spring,
    gap: Spring,
    opacity: u8,
}
impl Presentation {
    fn new(a: &App, beside_live: bool) -> Self {
        Self {
            beside_live,
            live_bounds: None,
            started: None,
            closing: None,
            zoom: Spring::at(0.3),
            offset: Spring::at(-50.),
            scale: Spring::at(a.cfg.scale as f32 * 0.01),
            gap: Spring::at(a.cfg.gap as f32),
            opacity: 0,
        }
    }
    fn advance(&mut self, a: &App, dt: f32) -> bool {
        let start = *self.started.get_or_insert(a.now);
        let size = a.cfg.scale as f32 * 0.01;
        let gap = a.cfg.gap as f32;
        let away = a.now < a.away_until && !a.ringing();
        let offset = if away { -64. - gap / size } else { 0. };
        if a.reduced_motion {
            self.zoom = Spring::at(1.);
            self.offset = Spring::at(offset);
            self.scale = Spring::at(size);
            self.gap = Spring::at(gap);
            self.opacity = 255;
            return false;
        }
        let fade = if let Some(end) = self.closing {
            1. - (a.now - end) / 0.22
        } else {
            (a.now - start) / 0.26
        };
        self.opacity = (fade.clamp(0., 1.) * 255.).round() as u8;
        self.zoom
            .step(if self.closing.is_some() { 0.5 } else { 1. }, dt, 320., 20.)
            | self.offset.step(offset, dt, 260., 26.)
            | self.scale.step(size, dt, 240., 26.)
            | self.gap.step(gap, dt, 240., 26.)
            | (fade < 1.)
    }
    fn preview_area(&self, m: &crate::config::Monitor) -> (i32, i32, i32) {
        if !self.beside_live {
            return (m.left, m.width, 0);
        }
        let dpi = m.dpi as f32 / 96.;
        let inset = (96. * dpi).round().min(m.height as f32 * 0.15) as i32;
        let Some(r) = self.live_bounds else {
            return (m.left, m.width, inset);
        };
        if r.right <= m.left
            || r.left >= m.left + m.width
            || r.bottom <= m.top
            || r.top >= m.top + m.height
        {
            return (m.left, m.width, 0);
        }
        let bottom = r.bottom - m.top;
        if bottom <= inset + 1 {
            return (m.left, m.width, inset);
        }
        let gap = (10. * dpi).round() as i32;
        // The expanded WPF host has transparent gutters. Its widest panel is
        // 380 DIPs at up to 130% scale. Leave extra space for the spring and rim.
        let center = (r.left + r.right) / 2;
        let half = (270. * dpi).ceil() as i32;
        let left = r.left.max(center - half) - gap - m.left;
        let right = m.left + m.width - r.right.min(center + half) - gap;
        let below = m.height - bottom - gap;
        if below as f32 >= 510. * dpi || below as f32 / 510. > left.max(right) as f32 / 580. {
            (m.left, m.width, bottom + gap)
        } else if right >= left {
            (m.left + m.width - right, right, inset)
        } else {
            (m.left, left, inset)
        }
    }
}
struct Runtime {
    app: App,
    saved: Settings,
    start: Instant,
    primary: Window,
    glass: Glass,
    pointer: Option<Window>,
    renderer: Renderer,
    frame: Option<Frame>,
    services: Option<Services>,
    drops: Receiver<DropEvent>,
    _registration: Option<shelf::Registration>,
    gate: Option<Instance>,
    updated: Option<(String, u32)>,
    mouse: POINT,
    press: Option<Press>,
    input: Input,
    current_monitor: usize,
    presentation: Presentation,
    edge: bool,
    hover: bool,
    edge_at: f64,
    collapse_at: f64,
    read_at: f64,
    system_at: f64,
    draw_at: f64,
    last_draw: f64,
    pointer_used: f64,
    alarm: window::Alarm,
    drag_leave: f64,
    last_save: f64,
    dirty: bool,
    quit: bool,
    wheel: i32,
    hi_surrogate: Option<u16>,
    picker: Option<qr::Picker>,
    scanning_area: Option<bool>,
    focus_after: f64,
    interactive_demo: bool,
    smoke: bool,
    smoke_step: u8,
    smoke_at: f64,
}
impl Runtime {
    fn new(args: &[OsString], gate: Option<Instance>) -> Result<Self, String> {
        let value = |key: &str| {
            args.windows(2)
                .find(|p| p[0] == key)
                .and_then(|p| p[1].to_str())
        };
        let forced = value("--view").and_then(View::parse);
        let smoke = args.iter().any(|s| s == "--smoke-test");
        let interactive_demo = smoke || args.iter().any(|s| s == "--demo");
        let debug = forced.is_some() || interactive_demo;
        let start = Instant::now();
        let mut renderer = Renderer::new()?;
        let mut app = if forced == Some(View::Shelf) {
            preview::shelf_sample(&mut renderer)
        } else if debug {
            preview::sample(forced.unwrap_or(View::Idle))
        } else {
            App::default()
        };
        if !debug {
            app.cfg = settings::load();
            app.autostart = settings::autostart();
        }
        if interactive_demo {
            app.forced = None;
            app.media.stamp = 0.;
            app.obs_stamp = 0.;
            app.cover_switch = -2.;
        }
        if smoke {
            app = App::default();
        }
        if debug && args.iter().any(|arg| arg == "--bass") {
            app.cfg.set(Flag::Bass, true);
            if forced == Some(View::Idle) {
                app.media = Default::default();
            }
            if forced == Some(View::Media) {
                app.timer = Default::default();
            }
        }
        app.now = 0.;
        app.displays = system::monitors();
        app.reduced_motion = system::reduce_motion() || smoke;
        if !debug {
            (app.clock, app.date) = system::clock();
            app.focus = system::focus().unwrap_or(false);
            app.battery = system::battery();
        }
        if let Some(n) = value("--timer")
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|s| *s > 0)
        {
            app.timer.start(n as f64, 0.);
        }
        if let Some(charge) = value("--headset").and_then(|v| v.parse::<u8>().ok()) {
            let kind = match value("--gadget")
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "speaker" => Gadget::Speaker,
                "headphones" => Gadget::Headphones,
                _ => Gadget::Earbuds,
            };
            app.headset = Some(Headset {
                name: if kind == Gadget::Speaker {
                    "Колонка"
                } else {
                    "Наушники"
                }
                .into(),
                charge: charge.min(100),
                kind,
            });
            app.flash(View::Headset, 3.6, true);
        }
        let updated = if args.len() == 3 && args[0] == "--updated" {
            args[2]
                .to_string_lossy()
                .parse::<u32>()
                .ok()
                .map(|pid| (args[1].to_string_lossy().into_owned(), pid))
        } else {
            None
        };
        let primary = Window::new(false).map_err(|e| e.to_string())?;
        if !debug {
            primary.watch_media_keys();
        }
        let (tx, drops) = mpsc::channel();
        let registration = if !debug || smoke {
            Some(shelf::register(primary.hwnd, tx).map_err(|e| e.to_string())?)
        } else {
            None
        };
        let services = (!debug).then(|| Services::start(start));
        let saved = app.cfg.clone();
        let presentation = Presentation::new(&app, debug && Instance::running());
        Ok(Self {
            app,
            saved,
            start,
            primary,
            glass: Glass::default(),
            pointer: None,
            renderer,
            frame: None,
            services,
            drops,
            _registration: registration,
            gate,
            updated,
            mouse: window::mouse(),
            press: None,
            input: Input::default(),
            current_monitor: 0,
            presentation,
            edge: false,
            hover: false,
            edge_at: 2.,
            collapse_at: f64::INFINITY,
            read_at: 0.,
            system_at: 0.,
            draw_at: 0.,
            last_draw: 0.,
            pointer_used: f64::NEG_INFINITY,
            alarm: window::Alarm::default(),
            drag_leave: f64::INFINITY,
            last_save: 0.,
            dirty: true,
            quit: false,
            wheel: 0,
            hi_surrogate: None,
            picker: None,
            scanning_area: None,
            focus_after: 0.,
            interactive_demo,
            smoke,
            smoke_step: 0,
            smoke_at: 0.,
        })
    }
    fn local(&self, p: POINT) -> (f32, f32) {
        self.frame
            .as_ref()
            .map_or((-1000., -1000.), |f| window::local(self.primary.hwnd, f, p))
    }
    fn hit(&self, p: POINT) -> Option<Hit> {
        self.frame.as_ref()?.hit(self.local(p))
    }
    fn save(&mut self) {
        if self.services.is_some() && self.saved != self.app.cfg {
            if settings::save(&self.saved, &self.app.cfg).is_ok() {
                self.saved = self.app.cfg.clone();
            } else {
                self.app.message(
                    NoticeKind::Warning,
                    "Настройки не сохранены",
                    "Нет доступа к реестру Windows",
                    false,
                );
            }
        }
        self.last_save = self.app.now;
    }
    fn view_changed(&mut self) {
        self.edge = false;
        self.dirty = true;
        self.edge_at = self.app.now + 2.;
        self.collapse_at = self.app.now + 2.5;
        self.hi_surrogate = None;
        self.primary
            .typing(self.app.view() == View::Place && !self.smoke);
        if let Some(services) = &mut self.services {
            match self.app.view() {
                View::Settings | View::Update => services.check(&mut self.app, false),
                View::Mixer => {
                    let _ = services.mixer.send(audio::Command::Refresh);
                }
                _ => {}
            }
        }
    }
    fn send(&mut self, cmd: Transport) {
        // Only a successful session change can label a source or reverse the
        // next cover. The worker acknowledges one after checking the live list.
        if let Transport::Switch(_) = cmd {
            if let Some(s) = &self.services {
                s.player.send(cmd);
                return;
            }
            if self.app.now - self.app.switch_at < 0.25 {
                return;
            }
            self.app.switch_at = self.app.now;
        }
        if let Transport::Skip(n) | Transport::Switch(n) = cmd {
            self.app.direction = n;
            self.app.skip_at = self.app.now;
        }
        if matches!(cmd, Transport::Seek(_) | Transport::SeekFraction(_)) {
            self.app.apply(Action::FollowLyrics);
        }
        if let Some(s) = &self.services {
            let cmd = match cmd {
                Transport::Seek(seconds) if self.app.media.duration > 0. => {
                    Transport::SeekFraction((seconds / self.app.media.duration).clamp(0., 1.))
                }
                _ => cmd,
            };
            s.player.send(cmd);
        } else if self.interactive_demo {
            match cmd {
                Transport::SeekFraction(fraction) => {
                    if self.app.media.duration < 1. {
                        self.app.media.bar_percent = Some((fraction * 100.).round() as u8);
                    }
                    self.app.media.position = fraction * self.app.media.duration;
                    self.app.media.stamp = self.app.now;
                }
                Transport::Seek(pos) => {
                    self.app.media.position = pos;
                    self.app.media.stamp = self.app.now;
                }
                Transport::Toggle => {
                    self.app.media.position = self.app.position();
                    self.app.media.stamp = self.app.now;
                    self.app.media.playing = !self.app.media.playing;
                }
                Transport::Skip(_) | Transport::Switch(_) => {
                    self.app.media.title = if self.app.media.title == "Вечерний эфир" {
                        "Город у моря"
                    } else {
                        "Вечерний эфир"
                    }
                    .into();
                    self.app.media.position = 0.;
                    self.app.media.stamp = self.app.now;
                    self.app.cover_switch = self.app.now;
                    if self.app.bass_enabled() && self.app.cfg.mode == Mode::Normal {
                        self.app.shake_until = self.app.now + 4.7;
                    }
                    self.app.flash(View::Toast, 3.2, false);
                }
                Transport::Open => {}
            }
        }
        self.dirty = true;
    }
    fn audio(&mut self, id: u32, level: Option<audio::Volume>) {
        let cmd = if let Some(v) = level {
            if id != 0 && self.app.view() == View::MediaBig && self.app.audio.app_id == Some(id) {
                audio::Command::AppLevel(id, v)
            } else {
                audio::Command::Level(id, v)
            }
        } else {
            audio::Command::Mute(id)
        };
        if let Some(s) = &self.services {
            let _ = s.mixer.send(cmd);
        }
        let channel = if id == 0 {
            Some(&mut self.app.audio.master)
        } else {
            self.app.audio.apps.iter_mut().find(|c| c.id == id)
        };
        if let Some(c) = channel {
            if let Some(v) = level {
                v.preview(c);
            } else {
                c.muted = !c.muted;
            }
        }
        self.app.show_volume(id);
        self.dirty = true;
    }
    fn add_files(&mut self, files: Vec<PathBuf>) {
        if self.app.cfg.add_files(files) {
            self.app.open(Some(View::Shelf));
            self.app.scroll = self
                .app
                .cfg
                .shelf
                .len()
                .saturating_sub(crate::app::SHELF_COLUMNS);
            self.view_changed();
        }
    }
    fn action(&mut self, act: Action) {
        use Action::*;
        self.dirty = true;
        if self.app.ringing() {
            self.app.open(None);
            self.view_changed();
            return;
        }
        let previous = self.app.view();
        if let SetPlace(Some(_)) = act
            && self
                .services
                .as_ref()
                .is_some_and(|s| !s.search_matches(&self.app))
        {
            return;
        }
        if !self.app.apply(act) {
            match act {
                Exit => {
                    if self.app.reduced_motion {
                        self.quit = true;
                    } else {
                        self.presentation.closing = Some(self.app.now);
                        self.alarm.set(false);
                        self.glass.hide();
                        if let Some(pointer) = &mut self.pointer {
                            pointer.hide();
                        }
                    }
                }
                Player(cmd) => self.send(cmd),
                Mute(id) => self.audio(id, None),
                Obs(cmd) => {
                    if let Some(s) = &self.services
                        && self.app.obs.link == crate::obs::Link::Ready
                    {
                        let _ = s.recorder.send(cmd);
                    }
                    if self.interactive_demo {
                        use crate::obs::Command;
                        self.app.obs.seconds = self.app.recording_time();
                        self.app.obs_stamp = self.app.now;
                        self.app.obs.paused = cmd == Command::Pause;
                        self.app.obs.recording = cmd != Command::Stop;
                        if cmd == Command::Start {
                            self.app.obs.seconds = 0.;
                        }
                    }
                }
                PickFiles if self.services.is_some() => {
                    if let Ok(files) = shelf::choose(self.primary.hwnd) {
                        self.add_files(files);
                    }
                    self.collapse_at = self.start.elapsed().as_secs_f64() + 2.5;
                }
                File(i) if self.services.is_some() => {
                    if let Some(path) = self.app.cfg.shelf.get(i) {
                        if matches!(path.try_exists(), Ok(false)) {
                            self.app.apply(Remove(i));
                        } else if path.is_absolute() && system::open(path) {
                            self.app.open(None);
                        }
                    }
                }
                Qr(area) if self.services.is_some() && self.scanning_area.is_none() => {
                    if area {
                        if let Some(picker) = qr::Picker::open() {
                            self.picker = Some(picker);
                            self.primary.order(HWND_TOPMOST);
                            self.app.open(Some(View::Notice));
                            self.app.notice = crate::app::Notice {
                                kind: NoticeKind::Picking,
                                title: "Обведите QR-код".into(),
                                detail: "Esc или правая кнопка — отмена".into(),
                                target: None,
                            };
                        } else {
                            self.app.message(
                                NoticeKind::Warning,
                                "Область недоступна",
                                "Не удалось открыть выделение",
                                true,
                            );
                        }
                    } else {
                        self.scan(graphics::desktop(), false);
                    }
                }
                Autostart => {
                    let on = !self.app.autostart;
                    if self.services.is_none() || settings::set_autostart(on).is_ok() {
                        self.app.autostart = on;
                    } else {
                        self.app.message(
                            NoticeKind::Warning,
                            "Автозапуск недоступен",
                            "Не удалось изменить запись Windows",
                            true,
                        );
                    }
                }
                RefreshWeather => {
                    if let Some(s) = &mut self.services {
                        if self.app.weather_issue == Some(crate::weather::Issue::NoLocation) {
                            system::open("ms-settings:privacy-location");
                        }
                        s.weather(&mut self.app);
                    }
                }
                Check => {
                    if let Some(s) = &mut self.services {
                        s.check(&mut self.app, true);
                    }
                }
                Install => {
                    if let Some(s) = &self.services {
                        s.install(&mut self.app);
                    }
                }
                Notice => {
                    if let Some(target) = self.app.notice.target.take() {
                        match target {
                            NoticeTarget::Recording(path) => system::open_folder(&path),
                            NoticeTarget::Link(url) => {
                                system::open(url);
                            }
                        }
                        self.app.open(None);
                    } else {
                        self.app.toggle();
                    }
                }
                _ => {}
            }
        }
        if act == Open(View::Weather)
            && self.app.forecast.is_none()
            && let Some(s) = &mut self.services
        {
            s.weather(&mut self.app);
        }
        if matches!(act, Monitor) {
            self.system_at = 0.;
        }
        if previous != self.app.view() || matches!(act, Open(_) | Back | Close) {
            self.view_changed();
        }
        if matches!(act, Clear | Remove(_) | File(_)) {
            self.renderer.retain_shelf(&self.app.cfg.shelf);
        }
        if self.saved != self.app.cfg {
            self.save();
        }
    }
    fn scan(&mut self, region: RECT, area: bool) {
        self.app.open(None);
        self.glass.hide();
        self.primary.hide();
        if let Some(p) = &mut self.pointer {
            p.hide();
        }
        if let Some(s) = &self.services {
            self.scanning_area = Some(area);
            s.scan(region);
        }
    }
    fn finish_picker(&mut self, selection: Option<RECT>) {
        if self.picker.is_none() {
            return;
        }
        self.picker = None;
        self.focus_after = self.app.now + 3.;
        self.system_at = 0.;
        if self.app.ringing() {
            return;
        }
        if let Some(region) = selection {
            self.scan(region, true);
        } else {
            self.app.open(None);
        }
        self.view_changed();
    }
    fn output(&mut self, out: Output) {
        match out {
            Output::Thumbnail(path, pic) => self.renderer.thumbnail(&path, pic),
            Output::ChannelsChanged => self.renderer.retain_channels(&self.app.audio),
            Output::MixerIcon(id, name, pic) => {
                if self
                    .app
                    .audio
                    .channel(id)
                    .is_some_and(|ch| ch.label == name)
                {
                    self.renderer.mixer_icon(id, name, pic);
                }
            }
            Output::Qr(result) => {
                if let Some(area) = self.scanning_area.take() {
                    let hwnd = self.primary.hwnd;
                    qr::report(&mut self.app, result.as_deref(), area, |text| {
                        clipboard::copy(hwnd, text).is_ok()
                    });
                }
            }
            Output::Staged(path) => {
                if let Some(g) = &mut self.gate {
                    if g.replace(&path).is_ok() {
                        self.quit = true;
                    } else {
                        self.app.update = Stage::Failed("Не удалось запустить новую версию".into());
                        self.app.open(Some(View::Update));
                    }
                }
            }
        }
        self.dirty = true;
    }
    fn slide(&mut self, grab: SliderGrab, p: POINT, finish: bool) {
        let ratio = grab.fraction(p.x);
        match grab.kind {
            Slider::Seek => {
                self.input.drag_seek = (!finish).then_some(ratio);
                if finish {
                    self.renderer.hold_seek(ratio, self.app.now);
                    self.send(Transport::SeekFraction(f64::from(ratio)));
                }
            }
            Slider::Volume(id) => {
                let level = (ratio * 100.).round() / 100.;
                if self
                    .app
                    .audio
                    .channel(id)
                    .is_some_and(|c| (c.level * 100.).round() != (level * 100.).round())
                {
                    self.audio(id, Some(audio::Volume::slider(level)));
                }
            }
            Slider::Scale => self.app.cfg.scale = 85 + 5 * (ratio * 9.).round() as u32,
            Slider::Gap => self.app.cfg.gap = 2 * (ratio * 12.).round() as u32,
        }
        if finish {
            self.save();
        }
        self.dirty = true;
    }
    fn scroll(&mut self, n: i32, ctrl: bool, p: POINT) {
        if self.edge || self.app.ringing() || self.input.slider.is_some() || self.app.dragging_files
        {
            return;
        }
        if ctrl {
            self.send(Transport::Switch(-n.signum()));
            return;
        }
        let a = &mut self.app;
        let limit = match a.view() {
            View::Shelf => Some(a.cfg.shelf.len().saturating_sub(crate::app::SHELF_COLUMNS)),
            View::Mixer => Some(a.audio.apps.len().saturating_sub(crate::app::MIXER_ROWS)),
            View::Activities => Some(a.activities.len().saturating_sub(crate::app::ACTIVITY_ROWS)),
            _ => None,
        };
        if let Some(max) = limit {
            a.scroll = a.scroll.saturating_add_signed(-n as isize).min(max);
        } else {
            match a.view() {
                View::Karaoke => {
                    let (lo, hi) = self
                        .frame
                        .as_ref()
                        .map(|f| f.scroll_range)
                        .unwrap_or_default();
                    let current = if a.karaoke_resume > a.now {
                        a.karaoke_offset
                    } else {
                        -lo
                    };
                    let target = (current - 90. * n as f32).clamp(0., hi - lo);
                    if target != current {
                        a.karaoke_offset = target;
                        a.karaoke_resume = a.now + 5.;
                    }
                }
                View::TimerSet => {
                    a.apply(Action::Minutes(n));
                }
                View::Update => {
                    let overflow = self.frame.as_ref().map_or(0, |f| f.scroll_range.1 as usize);
                    a.scroll = a
                        .scroll
                        .saturating_add_signed(-54 * n as isize)
                        .min(overflow);
                }
                View::Look => {
                    let y = self.local(p).1;
                    let row = self.frame.as_ref().and_then(|f| {
                        f.hits.iter().find(|hit| {
                            matches!(hit.action, Action::Slide(Slider::Scale | Slider::Gap))
                                && (hit.bounds.cy() - y).abs() < 20.
                        })
                    });
                    match row.map(|hit| hit.action) {
                        Some(Action::Slide(Slider::Scale)) => {
                            self.app.cfg.scale =
                                (self.app.cfg.scale as i32 + 5 * n).clamp(85, 130) as u32
                        }
                        Some(Action::Slide(Slider::Gap)) => {
                            self.app.cfg.gap = (self.app.cfg.gap as i32 + 2 * n).clamp(0, 24) as u32
                        }
                        _ if self.app.preview.is_some() => {
                            self.app.scroll = self
                                .app
                                .scroll
                                .saturating_add_signed(-80 * n as isize)
                                .min(72)
                        }
                        _ => (),
                    }
                    self.save();
                }
                _ => {
                    let id = if a.view() == View::MediaBig && a.cfg.on(Flag::AppVolume) {
                        a.audio.app_id.unwrap_or(0)
                    } else {
                        0
                    };
                    let level = a.audio.channel(id).map_or(0., |c| c.level);
                    if id != 0 || !a.volume_limit(n > 0) {
                        self.audio(id, Some(audio::Volume::wheel(level, n, id != 0)));
                    }
                }
            }
        }
        self.dirty = true;
    }
    fn cancel(&mut self) {
        if self.press.take().is_some() {
            window::release();
        }
        self.input.pressed = false;
        self.input.drag_seek = None;
        self.input.slider = None;
        self.input.pull = 0.;
        self.input.lean = 0.;
        self.dirty = true;
    }
    fn point_city(&mut self, p: POINT, extend: bool) {
        if self.app.view() != View::Place {
            return;
        }
        let Some(f) = &self.frame else {
            return;
        };
        let Some(field) = f.hits.iter().find(|h| h.action == Action::Search) else {
            return;
        };
        let x = window::local(self.primary.hwnd, f, p).0;
        self.renderer
            .point_city(&mut self.app.search, field.bounds, x, f.scale, extend);
        self.dirty = true;
    }
    fn edit_city(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        let query = &mut self.app.search;
        let clipboard_active = !self.smoke && self.primary.focused();
        match key {
            VK_RETURN if !query.needle().is_empty() && !self.app.results.is_empty() => {
                self.action(Action::SetPlace(Some(0)))
            }
            VK_LEFT | VK_RIGHT => query.walk(key == VK_RIGHT, shift),
            VK_HOME => query.home(shift),
            VK_END => query.end(shift),
            VK_BACK | VK_DELETE => {
                query.delete(key == VK_DELETE);
            }
            VK_A if ctrl => query.select_all(),
            VK_C | VK_X if ctrl && clipboard_active && !query.selection().is_empty() => {
                if clipboard::copy(self.primary.hwnd, &query.text()[query.selection()]).is_ok()
                    && key == VK_X
                {
                    query.delete(false);
                }
            }
            VK_V if ctrl && clipboard_active => {
                if let Some(text) = clipboard::paste(self.primary.hwnd)
                    && !text.is_empty()
                {
                    query.insert(&text);
                }
            }
            _ => return,
        }
        self.dirty = true;
    }
    fn handle(&mut self, e: Event) -> Result<(), String> {
        if self.picker.is_some() && !matches!(e, Event::Pick(_) | Event::Display | Event::Quit) {
            return Ok(());
        }
        match e {
            Event::Pick(area) => self.finish_picker(area),
            Event::Quit => self.quit = true,
            Event::TrackKey(direction) => {
                self.app.direction = direction;
                self.app.skip_at = self.app.now;
                self.dirty = true;
            }
            Event::VolumeKey(up) => self.dirty |= self.app.volume_limit(up),
            Event::Display => {
                self.finish_picker(None);
                self.app.displays = system::monitors();
                self.app.reduced_motion = system::reduce_motion() || self.smoke;
                self.current_monitor = 0;
                self.system_at = 0.;
                self.dirty = true;
            }
            Event::Right => {
                self.cancel();
                if self.app.forced.is_some() {
                    self.app.forced = None;
                }
                let menu = (self.app.panel != Some(View::Menu)).then_some(View::Menu);
                self.app.open(menu);
                self.view_changed();
            }
            Event::Middle => {
                self.cancel();
                self.app.open(None);
                self.app.away_until = self.app.now + 5.;
                self.view_changed();
            }
            Event::Wheel(delta, ctrl, p) => {
                self.wheel += delta;
                let step = self.wheel / 120;
                self.wheel %= 120;
                if step != 0 {
                    self.scroll(step, ctrl, p);
                }
            }
            Event::Cancel => {
                if self.press.is_some() {
                    self.cancel();
                }
            }
            Event::Blur => {
                self.hi_surrogate = None;
                if self.app.view() == View::Place && !self.hover {
                    self.collapse_at = self.app.now + 0.55;
                }
            }
            Event::Key(VK_ESCAPE, _, _) => {
                self.cancel();
                if self.app.forced.is_some() {
                    self.quit = true;
                } else {
                    self.action(Action::Back);
                }
            }
            Event::Key(k, ctrl, shift) if self.app.view() == View::Place => {
                self.edit_city(k, ctrl, shift)
            }
            Event::Char(unit) if self.app.view() == View::Place && unit >= 32 => {
                if (0xd800..=0xdbff).contains(&unit) {
                    self.hi_surrogate = Some(unit);
                } else {
                    for ch in char::decode_utf16(self.hi_surrogate.take().into_iter().chain([unit]))
                        .flatten()
                    {
                        if !ch.is_control() {
                            self.dirty |= self.app.search.insert(ch.encode_utf8(&mut [0; 4]));
                        }
                    }
                }
            }
            Event::Key(..) | Event::Char(_) => {}
            Event::Down(p) => {
                if self.app.forced.is_some() {
                    self.app.forced = None;
                    self.quit = true;
                    return Ok(());
                }
                let hit = self.hit(p);
                let scale = self.frame.as_ref().map_or(1., |f| f.scale);
                let slider =
                    hit.and_then(|h| SliderGrab::start(&self.app, h, self.local(p).0, p.x, scale));
                self.input.slider = slider.map(|g| g.kind);
                self.press = Some(Press {
                    first: p,
                    last: p,
                    at: self.app.now,
                    speed: (0., 0.),
                    hit,
                    slider,
                    edge: self.edge,
                    compact: self.app.view().compact(),
                    grab: Grab::Held,
                    scale,
                });
                let search = hit.is_some_and(|h| h.action == Action::Search);
                self.input.pressed = !search;
                self.dirty = true;
                if search {
                    self.primary.typing(!self.smoke);
                    self.point_city(
                        p,
                        !self.smoke && unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 },
                    );
                }
                window::capture(self.primary.hwnd);
                if let Some(grab) = slider {
                    self.slide(grab, p, false);
                }
            }
            Event::Move(p) => {
                let local = self.local(p);
                if p == self.mouse && self.input.pointer == Some(local) {
                    return Ok(());
                }
                self.mouse = p;
                self.input.pointer = Some(local);
                self.dirty = true;
                if let Some(press) = self.press.as_mut() {
                    press.sample(p, self.app.now);
                    let (dx, dy) = press.delta(p);
                    if let Some(hit) = press.hit {
                        if let Action::File(i) = hit.action
                            && self.services.is_some()
                            && ((p.x - press.first.x).abs()
                                >= unsafe { GetSystemMetrics(SM_CXDRAG) }
                                || (p.y - press.first.y).abs()
                                    >= unsafe { GetSystemMetrics(SM_CYDRAG) })
                        {
                            self.cancel();
                            if i < self.app.cfg.shelf.len() {
                                // SHDoDragDrop owns the message pump until the drop or Escape.
                                self.input.carried = Some(i);
                                self.paint()?;
                                let copied = shelf::drag(self.primary.hwnd, &self.app.cfg.shelf[i]);
                                self.input.carried = None;
                                self.dirty = true;
                                if copied {
                                    self.action(Action::Remove(i));
                                }
                            }
                            self.collapse_at = self.start.elapsed().as_secs_f64() + 0.55;
                        } else if hit.action == Action::Search {
                            self.point_city(p, true);
                        } else if let Some(grab) = press.slider {
                            self.slide(grab, p, false);
                        }
                    } else if press.compact || press.edge {
                        if press.edge {
                            if dx.hypot(dy) >= 5. {
                                press.grab = Grab::Pull;
                            }
                        } else {
                            press.grab.update(dx, dy);
                        }
                        if press.edge || press.grab == Grab::Pull {
                            self.input.pull = dy.max(0.);
                        } else if press.grab == Grab::Lean {
                            self.input.lean = dx;
                        }
                    }
                }
            }
            Event::Up(p) => {
                let Some(mut down) = self.press.take() else {
                    return Ok(());
                };
                window::release();
                if down.hit.is_none() {
                    down.sample(p, self.app.now);
                }
                let (dx, dy) = down.delta(p);
                self.cancel();
                if down.edge {
                    match crate::ui::edge::release(dx, dy, down.grab != Grab::Held) {
                        Gesture::Pull => {
                            self.app.open(Some(View::Menu));
                            self.view_changed();
                        }
                        Gesture::Tap => {
                            self.edge = false;
                            self.edge_at = self.app.now + 2.;
                        }
                        _ => {}
                    }
                    return Ok(());
                }
                if let Some(h) = down.hit {
                    if h.action == Action::Search {
                        self.point_city(p, true);
                    } else if let Some(grab) = down.slider {
                        self.slide(grab, p, true);
                    } else if self.hit(p).is_some_and(|now| now.action == h.action) {
                        self.action(h.action);
                    }
                    return Ok(());
                }
                let (vx, vy) = if self.app.now - down.at < 0.09 {
                    down.speed
                } else {
                    (0., 0.)
                };
                match down.grab.release(dx, dy, vx, vy) {
                    gesture @ (Gesture::Tap | Gesture::Pull) => {
                        self.app.toggle();
                        if gesture == Gesture::Pull {
                            self.renderer.throw_open(vy);
                        }
                        self.view_changed();
                    }
                    Gesture::Skip(n) if down.compact && self.app.active_media() => {
                        self.renderer.throw_lean(vx);
                        self.send(Transport::Skip(n))
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
    fn status(&mut self) {
        let now = self.app.now;
        if self.system_at <= now {
            self.system_at = now + 0.5;
            if self.presentation.beside_live && self.press.is_none() {
                let bounds = system::live_island();
                if self.presentation.live_bounds != bounds {
                    self.presentation.live_bounds = bounds;
                    self.dirty = true;
                }
            }
            let (active, full) = system::foreground(self.primary.hwnd);
            let last = &self.app.displays[self.current_monitor].id;
            let follow = if self.app.panel.is_some()
                || self.hover
                || self.press.is_some()
                || self.app.dragging_files
            {
                ""
            } else {
                &active
            };
            let chosen = choose_monitor(&self.app.displays, &self.app.cfg.monitor, follow, last);
            let hide = self.services.is_some()
                && self.picker.is_none()
                && self.app.cfg.on(Flag::HideFullscreen)
                && full
                && self.app.displays[chosen].id == active;
            if self.app.hidden_fullscreen != hide || chosen != self.current_monitor {
                self.current_monitor = chosen;
                self.app.hidden_fullscreen = hide;
                self.dirty = true;
            }
        }
        if self.app.forced.is_some() || self.read_at > now {
            return;
        }
        self.read_at = now + 1.;
        if self.services.is_some() && self.primary.is_shown() && !self.app.hidden_fullscreen {
            self.primary.order(HWND_TOPMOST);
            let back = self.glass.order(self.primary.hwnd);
            if let Some(pointer) = &self.pointer {
                pointer.order(back);
            }
        }
        let (clock, date) = system::clock();
        if self.app.clock != clock || self.app.date != date {
            self.app.clock = clock;
            self.app.date = date;
            self.dirty = true;
        }
        if self.services.is_none() {
            return;
        }
        if self.picker.is_none()
            && now >= self.focus_after
            && let Some(focus) = system::focus()
            && focus != self.app.focus
        {
            self.app.focus = focus;
            self.app.flash(View::Focus, 2.2, false);
            self.dirty = true;
        }
        let battery = system::battery();
        if battery != self.app.battery {
            if battery
                .zip(self.app.battery)
                .is_some_and(|((_, x), (_, y))| x && !y)
            {
                self.app.flash(View::Charge, 3., false);
            }
            self.app.battery = battery;
            self.dirty = true;
        }
    }
    fn track_hover(&mut self) {
        if self.picker.is_some() || self.scanning_area.is_some() {
            self.input.pointer = None;
            self.hover = false;
            self.input.edge = false;
            if let Some(p) = &mut self.pointer {
                p.hide();
            }
            return;
        }
        let now = self.app.now;
        let mouse = window::mouse();
        let pos = self.local(mouse);
        let over = self.primary.is_shown() && self.frame.as_ref().is_some_and(|f| f.contains(pos));
        if over != self.hover {
            self.hover = over;
            self.dirty = true;
            self.input.pointer = over.then_some(pos);
            if over && !self.edge {
                self.collapse_at = f64::INFINITY;
                self.edge_at = now + 2.;
            } else if self.app.panel.is_some() {
                self.collapse_at = now + 0.55;
            }
        }
        if over && self.input.pointer != Some(pos) {
            self.input.pointer = Some(pos);
            self.dirty = true;
        }
        let action = if let Some(press) = &self.press {
            press.hit.map(|h| h.action)
        } else if over {
            self.frame
                .as_ref()
                .and_then(|f| f.hit(pos))
                .map(|h| h.action)
        } else {
            None
        };
        window::cursor(self.primary.hwnd, mouse, action, self.edge && over);
        if !over && self.press.is_none() {
            self.input.pointer = None;
        }
        if self.app.panel.is_some()
            && !over
            && self.press.is_none()
            && !self.app.dragging_files
            && self.app.view() != View::Karaoke
            && (self.app.view() != View::Place || !(self.smoke || self.primary.focused()))
            && self.collapse_at <= now
        {
            self.app.open(None);
            self.view_changed();
        }
        let allow_edge = self.app.cfg.on(Flag::AutoHide)
            && self.app.panel.is_none()
            && self.app.transient.is_none()
            && !self.app.ringing()
            && self.app.forced.is_none()
            && !self.app.dragging_files
            && self.app.view() != View::Loading;
        if !allow_edge && self.press.as_ref().is_some_and(|p| p.edge) {
            self.cancel();
        }
        if !allow_edge || (!self.edge && (over || self.press.is_some())) {
            if self.edge {
                self.dirty = true;
            }
            self.edge = false;
            self.edge_at = now + 2.;
        } else if !self.edge && self.edge_at <= now {
            self.edge = true;
            self.dirty = true;
        }
        self.input.edge = self.edge;
        let enabled = self.app.cfg.on(Flag::PointerLyric)
            && self.app.cfg.on(Flag::Lyrics)
            && self.app.media.playing
            && self.app.cfg.mode != Mode::Game;
        if self.app.hidden_fullscreen || now < self.app.away_until {
            self.renderer.hide_pointer();
            if let Some(p) = &mut self.pointer {
                p.hide();
            }
        } else if enabled || self.pointer.is_some() {
            let d = self
                .app
                .displays
                .iter()
                .find(|m| {
                    mouse.x >= m.left
                        && mouse.x < m.left + m.width
                        && mouse.y >= m.top
                        && mouse.y < m.top + m.height
                })
                .unwrap_or(&self.app.displays[self.current_monitor]);
            if let Some((x, y, img)) = self.renderer.pointer_lyric(
                &self.app,
                d.dpi as f32 / 96.,
                (mouse.x, mouse.y),
                d.work_area,
                over,
            ) {
                if self.pointer.is_none() {
                    self.pointer = Window::new(true).ok();
                }
                if let Some(p) = &mut self.pointer {
                    let fresh = !p.is_shown();
                    let _ = p.show(x, y, img, false, 255);
                    if fresh {
                        p.order(self.glass.order(self.primary.hwnd));
                    }
                    self.pointer_used = now;
                }
            } else if let Some(p) = &mut self.pointer {
                p.hide();
            }
        }
        if self.pointer.is_some() && now - self.pointer_used >= 30. {
            self.pointer = None;
            self.renderer.hide_pointer();
        }
        self.mouse = mouse;
    }
    fn paint(&mut self) -> Result<(), String> {
        let now = self.app.now;
        let dt = if self.presentation.started.is_none() {
            0.
        } else {
            ((now - self.last_draw) as f32).clamp(0.001, 0.05)
        };
        let presenting = self.presentation.advance(&self.app, dt);
        let away = now < self.app.away_until;
        if (self.scanning_area.is_some()
            || self.app.hidden_fullscreen
            || (away && (!presenting || self.edge || self.presentation.beside_live)))
            && !self.app.ringing()
        {
            self.glass.hide();
            self.primary.hide();
            self.frame = None;
            self.last_draw = now;
            self.dirty = false;
            self.draw_at = now + 0.1;
            return Ok(());
        }
        let a = &self.app;
        let m = &a.displays[self.current_monitor];
        let dpi = m.dpi as f32 / 96.;
        let pose = &self.presentation;
        let (left, width, inset) = pose.preview_area(m);
        let scale = if self.edge {
            dpi
        } else {
            (dpi * pose.scale.value)
                .min((m.height - inset) as f32 / 510.)
                .min(width as f32 / 580.)
                .clamp(0.45, 5.)
                * pose.zoom.value
        };
        self.input.dt = self.frame.as_ref().map(|_| dt);
        if let Some(old) = self.frame.take() {
            self.renderer.leave(old, a.view());
        }
        if a.view() == View::Shelf
            && let Some(s) = &self.services
        {
            self.renderer
                .request_thumbnails(a, |path| s.request_thumbnail(path));
        }
        let frame = self.renderer.render(a, scale, self.input);
        let mut x = left + width / 2 - frame.center;
        let y = m.top
            + inset
            + frame.edge_y.unwrap_or_else(|| {
                ((pose.gap.value + pose.offset.value * pose.scale.value) * dpi).round() as i32
            })
            - frame.top;
        x = x.clamp(left, (left + width - frame.pix.width() as i32).max(left));
        self.primary
            .show(x, y, &frame.pix, self.edge, pose.opacity)
            .map_err(|e| e.to_string())?;
        self.glass.sync(
            self.primary.hwnd,
            &frame,
            x,
            y,
            !self.edge
                && pose.opacity == 255
                && pose.closing.is_none()
                && self.renderer.glass_visible(),
        );
        self.last_draw = now;
        self.dirty = presenting || frame.moving;
        let cadence = if self.dirty || self.press.is_some() {
            if a.cfg.mode == Mode::Normal {
                0.016
            } else {
                0.032
            }
        } else if self.edge {
            0.5
        } else if self.renderer.breathing() {
            0.05
        } else if matches!(a.view(), View::Headset | View::Activity | View::Activities)
            || a.ringing()
            || (a.media.playing
                && matches!(
                    a.view(),
                    View::Media | View::MediaBig | View::Toast | View::Karaoke
                ))
            || a.activity_ring()
            || a.view() == View::Look && a.preview.is_some()
        {
            0.033
        } else if a.timer.running()
            || a.obs.recording
            || a.view() == View::Place
            || a.bass_enabled() && matches!(a.view(), View::Idle | View::Media)
        {
            0.1
        } else {
            0.5
        };
        self.draw_at = now + cadence;
        self.frame = Some(frame);
        if let Some((id, pid)) = self.updated.take() {
            instance::ready(&id, pid);
        }
        Ok(())
    }
    fn step(&mut self) -> Result<(), String> {
        let before = self.app.view();
        let now = self.start.elapsed().as_secs_f64();
        if let Some(at) = self.presentation.closing {
            if now - at >= 0.22 {
                self.quit = true;
                return Ok(());
            }
            self.app.now = now;
            return self.paint();
        }
        self.app.tick(now);
        if self.app.ringing() {
            self.finish_picker(None);
        }
        if self.services.is_none() && self.app.bass_enabled() && self.app.media.playing {
            // The offline demo has no loopback stream; drive the real meter with timed kicks.
            let phase = (self.app.now * 2.).fract() as f32;
            self.app.signal = crate::spectrum::Signal::Bands(std::array::from_fn(|i| {
                let beat = if i < 8 {
                    phase
                } else {
                    (phase + i as f32 * 0.19).fract()
                };
                0.01 * (-beat * 10.).exp()
            }));
        }
        self.status();
        for e in window::events() {
            self.handle(e)?;
            if self.presentation.closing.is_some() {
                return self.paint();
            }
        }
        while let Ok(event) = self.drops.try_recv() {
            match event {
                DropEvent::Hover(true) if !self.app.ringing() => {
                    self.app.dragging_files = true;
                    self.drag_leave = f64::INFINITY;
                }
                DropEvent::Hover(false) if self.app.dragging_files => {
                    self.drag_leave = self.app.now + 0.15
                }
                DropEvent::Files(files) if !self.app.ringing() => {
                    self.app.dragging_files = false;
                    self.drag_leave = f64::INFINITY;
                    self.app.open(Some(View::Shelf));
                    self.add_files(files);
                    self.collapse_at = self.app.now + 2.5;
                }
                _ => {}
            }
            self.dirty = true;
        }
        if self.app.dragging_files && (self.app.now >= self.drag_leave || self.app.ringing()) {
            self.app.dragging_files = false;
            self.dirty = true;
        }
        if let Some(s) = &mut self.services {
            let visible =
                !self.edge && !self.app.hidden_fullscreen && self.app.now >= self.app.away_until;
            let (changed, items) = s.poll(&mut self.app, visible);
            self.dirty |= changed;
            for item in items {
                self.output(item);
            }
        }
        self.alarm
            .set(self.services.is_some() && self.app.ringing());
        if before != self.app.view() {
            if self.input.slider.is_some() {
                self.cancel();
            }
            self.view_changed();
        }
        self.track_hover();
        if self.app.now - self.last_save > 1. && self.saved != self.app.cfg && self.press.is_none()
        {
            self.save();
        }
        if !self.quit && (self.dirty || self.draw_at <= self.app.now || !self.primary.is_shown()) {
            self.paint()?;
        }
        if self.smoke {
            self.smoke_step()?;
        }
        Ok(())
    }
    /// Inject messages into this demo window only. No real input, network, registry or audio changes.
    fn smoke_step(&mut self) -> Result<(), String> {
        if self.app.now < self.smoke_at {
            return Ok(());
        }
        let Some(frame) = &self.frame else {
            return Err("Нет кадра".into());
        };
        let hwnd = self.primary.hwnd;
        let send = |msg: u32, w: usize, l: isize| unsafe {
            PostMessageW(Some(hwnd), msg, WPARAM(w), LPARAM(l)).map_err(|e| e.to_string())
        };
        let click = |action: Action| -> Result<(), String> {
            let h = frame
                .hits
                .iter()
                .find(|h| h.action == action)
                .ok_or_else(|| format!("Нет кнопки {action:?}"))?;
            let x = frame.center + ((h.bounds.cx() + frame.left) * frame.scale).round() as i32;
            let y = frame.top + (h.bounds.cy() * frame.scale).round() as i32;
            let l = ((y << 16) | (x & 65535)) as isize;
            send(WM_LBUTTONDOWN, 1, l)?;
            send(WM_LBUTTONUP, 0, l)
        };
        let view = self.app.view();
        match self.smoke_step {
            0 if view == View::Idle => send(WM_RBUTTONUP, 0, 0)?,
            1 if view == View::Menu => click(Action::Open(View::TimerSet))?,
            2 if view == View::TimerSet => click(Action::Preset(5))?,
            3 if self.app.minutes == 5 => click(Action::Start)?,
            4 if view == View::Timer && self.app.timer.running() => {
                self.app.toggle();
                self.dirty = true;
            }
            5 if view == View::TimerBig => click(Action::Pause)?,
            6 if !self.app.timer.running() => click(Action::Stop)?,
            7 if view == View::Idle => send(WM_RBUTTONUP, 0, 0)?,
            8 if view == View::Menu => click(Action::Open(View::Look))?,
            9 if view == View::Look => click(Action::Toggle(Flag::Glass))?,
            10 if self.app.cfg.on(Flag::Glass) => click(Action::Back)?,
            11 if view == View::Menu => click(Action::Open(View::Settings))?,
            12 if view == View::Settings => click(Action::Open(View::Lyrics))?,
            13 if view == View::Lyrics => click(Action::Back)?,
            14 if view == View::Settings => click(Action::Back)?,
            15 if view == View::Menu => click(Action::Open(View::Weather))?,
            16 if view == View::Weather => click(Action::Open(View::Place))?,
            17 if view == View::Place => {
                send(WM_CHAR, 'Я' as usize, 0)?;
                send(WM_CHAR, 'к' as usize, 0)?;
                send(WM_KEYDOWN, VK_HOME.0 as usize, 0)?;
                send(WM_KEYDOWN, VK_DELETE.0 as usize, 0)?;
                send(WM_CHAR, 'О' as usize, 0)?;
            }
            18 if self.app.search.text() == "Ок" => {
                let field = frame
                    .hits
                    .iter()
                    .find(|h| h.action == Action::Search)
                    .ok_or("Нет поля поиска")?
                    .bounds;
                let at = |x: f32| {
                    let x = frame.center + ((x + frame.left) * frame.scale).round() as i32;
                    let y = frame.top + (field.cy() * frame.scale).round() as i32;
                    ((y << 16) | (x & 65535)) as isize
                };
                send(WM_LBUTTONDOWN, 1, at(field.cx()))?;
                send(WM_MOUSEMOVE, 1, at(field.x + 18.))?;
                send(WM_LBUTTONUP, 0, at(field.x + 18.))?;
                send(WM_CHAR, 'У' as usize, 0)?;
                send(WM_CHAR, 'ф' as usize, 0)?;
                send(WM_CHAR, 'а' as usize, 0)?;
                send(WM_KEYDOWN, VK_ESCAPE.0 as usize, 0)?;
            }
            19 if view == View::Weather && self.app.search.text() == "Уфа" => {
                click(Action::Back)?
            }
            20 if view == View::Menu => click(Action::Open(View::Look))?,
            21 if view == View::Look => click(Action::Preview(crate::app::Choice::Backdrop))?,
            22 if view == View::Look => click(Action::Choose(crate::app::Choice::Backdrop, 3))?,
            23 if self.app.cfg.backdrop == 3 => click(Action::Preview(crate::app::Choice::Change))?,
            24 if view == View::Look => click(Action::Choose(crate::app::Choice::Change, 2))?,
            25 if self.app.cfg.lyric_change == 2 => click(Action::Toggle(Flag::Bass))?,
            26 if self.app.bass_enabled() => click(Action::Back)?,
            27 if view == View::Menu => send(WM_RBUTTONUP, 0, 0)?,
            28 if view == View::Idle => {
                self.app.timer.start(0.04, self.app.now);
                self.dirty = true;
            }
            29 if view == View::Notice && self.app.ringing() => click(Action::Notice)?,
            30 if view == View::Idle && !self.app.ringing() => {
                self.app.audio = preview::sample(View::Mixer).audio;
                self.app
                    .audio
                    .apps
                    .extend((4..=8).map(|id| crate::app::Channel {
                        id,
                        label: id.to_string(),
                        level: 0.5,
                        ..Default::default()
                    }));
                self.app.open(Some(View::Mixer));
                self.view_changed();
            }
            31 if view == View::Mixer => {
                let slider = frame
                    .hits
                    .iter()
                    .find(|hit| hit.action == Action::Slide(Slider::Volume(1)))
                    .ok_or("Нет канала в микшере")?;
                let mut pt = POINT {
                    x: frame.center
                        + ((slider.bounds.cx() + frame.left) * frame.scale).round() as i32,
                    y: frame.top + (slider.bounds.cy() * frame.scale).round() as i32,
                };
                unsafe {
                    windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt)
                        .ok()
                        .map_err(|e| e.to_string())?;
                }
                send(
                    WM_MOUSEWHEEL,
                    usize::from((-120i16) as u16) << 16,
                    ((pt.y << 16) | (pt.x & 0xffff)) as isize,
                )?;
            }
            32 if self.app.scroll == 1 && self.app.audio.apps[0].level == 0.85 => {
                click(Action::Mute(2))?
            }
            33 if self.app.audio.apps[1].muted => {
                self.app.update = preview::sample(View::Loading).update;
                self.app.open(Some(View::Update));
                self.view_changed();
            }
            34 if view == View::Update && frame.scroll_range.1 >= 54. => {
                send(WM_MOUSEWHEEL, usize::from((-120i16) as u16) << 16, 0)?;
            }
            35 if view == View::Update
                && self.app.scroll == 54
                && self.app.audio.master.level == 0.46 =>
            {
                click(Action::Back)?
            }
            36 if view == View::Settings => click(Action::Open(View::Modes))?,
            37 if view == View::Modes => click(Action::Monitor)?,
            38 if self.app.cfg.monitor == "active" => {
                self.app.update = Stage::Current;
                self.app.open(None);
                self.app.cfg.set(Flag::AutoHide, true);
                self.view_changed();
                self.edge = true;
            }
            39 if self.edge && frame.edge_y == Some(0) => {
                let point = ((8 * frame.scale as i32) << 16) | frame.center;
                send(WM_LBUTTONDOWN, 1, point as isize)?;
                send(
                    WM_MOUSEMOVE,
                    1,
                    (point + (((14. * frame.scale).round() as i32) << 16)) as isize,
                )?;
            }
            40 if self.edge && frame.edge_y.is_some_and(|y| y > 0) => send(WM_CANCELMODE, 0, 0)?,
            41 if self.edge && self.press.is_none() && frame.edge_y == Some(0) => {
                let point = (4 << 16) | frame.center;
                send(WM_LBUTTONDOWN, 1, point as isize)?;
                send(
                    WM_LBUTTONUP,
                    0,
                    (point + (((35. * frame.scale).round() as i32) << 16)) as isize,
                )?;
            }
            42 if view == View::Menu && !self.edge => {
                self.app.cfg.shelf = preview::sample(View::Shelf).cfg.shelf;
                self.app.cfg.shelf.push("test.png".into());
                click(Action::Open(View::Shelf))?;
            }
            43 if view == View::Shelf => {
                send(WM_MOUSEWHEEL, usize::from((-120i16) as u16) << 16, 0)?
            }
            44 if self.app.scroll == 1
                && frame
                    .hit((50., 65.))
                    .is_some_and(|h| h.action == Action::File(1)) =>
            {
                click(Action::Clear)?
            }
            45 if self.app.cfg.shelf.is_empty()
                && frame
                    .hit((190., 85.))
                    .is_some_and(|h| h.action == Action::PickFiles) =>
            {
                click(Action::Back)?
            }
            46 if view == View::Menu => {
                self.app.obs.link = crate::obs::Link::Ready;
                click(Action::Open(View::RecordSet))?;
            }
            47 if view == View::RecordSet => click(Action::Obs(crate::obs::Command::Start))?,
            48 if view == View::RecordBig => click(Action::Obs(crate::obs::Command::Pause))?,
            49 if self.app.obs.paused && self.app.recording_time() == self.app.obs.seconds => {
                click(Action::Obs(crate::obs::Command::Resume))?
            }
            50 if !self.app.obs.paused && self.app.recording_time() > self.app.obs.seconds => {
                click(Action::Obs(crate::obs::Command::Stop))?
            }
            51 if view == View::RecordSet && !self.app.obs.recording => {
                self.app.media = preview::sample(View::MediaBig).media;
                self.app.media.duration = 0.;
                self.app.media.live_without_timeline = true;
                self.app.media.bar_percent = Some(9);
                self.app.media.playing = false;
                self.app.open(Some(View::MediaBig));
                self.view_changed();
            }
            52 if view == View::MediaBig && self.app.media.progress(self.app.now) == 0.09 => {
                click(Action::Slide(Slider::Seek))?;
            }
            53 if self.app.media.bar_percent == Some(50) && self.app.media.duration == 0. => {
                self.quit = true
            }
            _ => return Err(format!("Проверка окна, шаг {} · {view:?}", self.smoke_step)),
        }
        self.smoke_step += 1;
        self.smoke_at = self.app.now + 0.12;
        Ok(())
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        self.save();
        self._registration.take();
    }
}
#[cfg(test)]
#[test]
fn preview_stays_clear_of_a_live_island_and_returns_from_away() {
    let mut a = App::default();
    let mut p = Presentation::new(&a, true);
    let m = crate::config::Monitor {
        width: 1920,
        height: 1080,
        dpi: 120,
        ..Default::default()
    };
    assert_eq!(p.preview_area(&m), (0, 1920, 120));
    assert_eq!(Presentation::new(&a, false).preview_area(&m), (0, 1920, 0));
    let mut live = RECT {
        left: 407,
        top: 0,
        right: 1512,
        bottom: 120,
    };
    p.live_bounds = Some(live);
    assert_eq!(p.preview_area(&m), (0, 1920, 120));
    live.bottom = 1041;
    p.live_bounds = Some(live);
    let (x, width, y) = p.preview_area(&m);
    assert!(x >= 960 + 309 && x + width <= 1920 && width >= 420 && y >= 120);
    live.bottom = 320;
    p.live_bounds = Some(live);
    let (x, width, y) = p.preview_area(&m);
    assert!(x == 0 && width == m.width && y > live.bottom);
    assert_eq!(
        p.preview_area(&crate::config::Monitor { left: -1920, ..m }),
        (-1920, 1920, 0)
    );
    p.advance(&a, 0.);
    assert_eq!(p.opacity, 0);
    for i in 1..=60 {
        a.tick(i as f64 / 60.);
        p.advance(&a, 1. / 60.);
    }
    assert_eq!(p.opacity, 255);
    assert_eq!((p.zoom.value, p.offset.value), (1., 0.));
    a.away_until = a.now + 5.;
    for i in 1..=60 {
        a.tick(1. + i as f64 / 60.);
        p.advance(&a, 1. / 60.);
    }
    assert!(p.offset.value + p.gap.value < -34.);
    a.tick(6.);
    assert!(p.advance(&a, 0.016));
    a.reduced_motion = true;
    assert!(!p.advance(&a, 0.016));
    assert_eq!(p.offset.value, 0.);
    a.reduced_motion = false;
    p.closing = Some(a.now);
    a.tick(6.11);
    p.advance(&a, 0.05);
    assert!((127..=128).contains(&p.opacity) && p.zoom.value < 1.);
}
#[cfg(test)]
#[test]
fn scale_drag_keeps_grab_offset_and_dpi_even_as_the_window_resizes() {
    let mut a = App::default();
    let hit = Hit {
        action: Action::Slide(Slider::Scale),
        bounds: crate::ui::Rect {
            x: 178.,
            y: 46.,
            w: 96.,
            h: 32.,
        },
    };
    let grab = SliderGrab::start(&a, hit, 178. + 11. + 74. / 3. + 8., -450, 1.5).unwrap();
    assert_eq!(grab.fraction(-450), 1. / 3.);
    a.cfg.scale = 130;
    assert!((grab.fraction(-413) - 2. / 3.).abs() < 0.001);
    assert_eq!(grab.fraction(-450), 1. / 3.);
    assert_eq!((grab.fraction(-650), grab.fraction(-250)), (0., 1.));
    let seek = SliderGrab::start(
        &a,
        Hit {
            action: Action::Slide(Slider::Seek),
            ..hit
        },
        226.,
        250,
        2.,
    )
    .unwrap();
    assert_eq!(
        (seek.fraction(154), seek.fraction(250), seek.fraction(346)),
        (0., 0.5, 1.)
    );
}
pub fn run(args: &[OsString], gate: Option<Instance>) -> Result<(), String> {
    let mut island = Runtime::new(args, gate)?;
    while !island.quit {
        let begin = Instant::now();
        island.step()?;
        let delay = if island.dirty
            || island.press.is_some()
            || island.pointer.as_ref().is_some_and(Window::is_shown)
        {
            if island.app.cfg.mode == Mode::Normal {
                16
            } else {
                32
            }
        } else {
            ((island.draw_at - island.app.now) * 1000.)
                .ceil()
                .clamp(16., 100.) as u32
        };
        let spent = begin.elapsed().as_millis() as u32;
        let wait = if island.primary.is_shown() {
            delay.saturating_sub(spent)
        } else {
            120
        };
        window::pump(wait);
    }
    Ok(())
}
