use super::{
    audio,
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
    app::{Action, App, Gadget, Headset, Slider, Transport, View},
    config::{Flag, Mode, Settings, choose_monitor},
    motion::{Gesture, gesture},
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

struct Press {
    first: POINT,
    last: POINT,
    at: f64,
    speed: (f32, f32),
    hit: Option<Hit>,
    edge: bool,
    compact: bool,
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
    hidden_full: bool,
    edge: bool,
    hover: bool,
    edge_at: f64,
    collapse_at: f64,
    read_at: f64,
    system_at: f64,
    draw_at: f64,
    last_draw: f64,
    last_pointer: f64,
    last_alert: f64,
    last_save: f64,
    dirty: bool,
    quit: bool,
    wheel: i32,
    hi_surrogate: Option<u16>,
    link: Option<String>,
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
        let mut app = if debug {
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
            app.flash(View::Headset, 5., true);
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
        let (tx, drops) = mpsc::channel();
        let registration = if !debug || smoke {
            Some(shelf::register(primary.hwnd, tx).map_err(|e| e.to_string())?)
        } else {
            None
        };
        let renderer = Renderer::new()?;
        let services = (!debug).then(|| Services::start(start));
        let saved = app.cfg.clone();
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
            hidden_full: false,
            edge: false,
            hover: false,
            edge_at: 2.,
            collapse_at: f64::INFINITY,
            read_at: 0.,
            system_at: 0.,
            draw_at: 0.,
            last_draw: 0.,
            last_pointer: -1.,
            last_alert: -3.,
            last_save: 0.,
            dirty: true,
            quit: false,
            wheel: 0,
            hi_surrogate: None,
            link: None,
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
                    '\u{e7ba}',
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
        if let Transport::Skip(n) = cmd {
            self.app.direction = n;
        }
        if let Some(s) = &self.services {
            let cmd = match cmd {
                Transport::Seek(seconds) if self.app.media.duration > 0. => {
                    Transport::SeekFraction((seconds / self.app.media.duration).clamp(0., 1.))
                }
                _ => cmd,
            };
            let _ = s.player.send(cmd);
        } else if self.interactive_demo {
            match cmd {
                Transport::SeekFraction(fraction) => {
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
                }
                Transport::Open => {}
            }
        }
        self.dirty = true;
    }
    fn audio(&mut self, id: u32, level: Option<f32>) {
        let cmd = if let Some(v) = level {
            if id != 0 && self.app.view() == View::MediaBig && self.app.audio.app_id == Some(id) {
                audio::Command::AppLevel(id, v.clamp(0., 1.))
            } else {
                audio::Command::Level(id, v.clamp(0., 1.))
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
                c.level = v.clamp(0., 1.);
                if v > 0. {
                    c.muted = false;
                }
            } else {
                c.muted = !c.muted;
            }
        }
        if self.app.view() == View::MediaBig {
            self.app.volume_id = id;
            self.app.volume_until = self.app.now + 1.8;
        } else if self.app.panel.is_none() {
            self.app.flash(View::Volume, 1.6, false);
        }
        self.dirty = true;
    }
    fn add_files(&mut self, files: Vec<PathBuf>) {
        if self.app.cfg.add_files(files) {
            self.app.open(Some(View::Shelf));
            self.app.scroll = self.app.cfg.shelf.len().saturating_sub(5);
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
        if !self.app.apply(act) {
            match act {
                Exit => self.quit = true,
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
                    self.collapse_at = self.app.now + 2.5;
                }
                File(i) => {
                    if self.app.cfg.shelf.get(i).is_some_and(|p| !p.exists())
                        && self.services.is_some()
                    {
                        self.app.apply(Remove(i));
                    }
                }
                Qr(area) if self.services.is_some() => self.scan(area),
                Autostart => {
                    let on = !self.app.autostart;
                    if self.services.is_none() || settings::set_autostart(on).is_ok() {
                        self.app.autostart = on;
                    } else {
                        self.app.message(
                            '\u{e7ba}',
                            "Автозапуск недоступен",
                            "Не удалось изменить запись Windows",
                            true,
                        );
                    }
                }
                Search => self.primary.typing(true),
                RefreshWeather => {
                    if let Some(s) = &mut self.services {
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
                    if let Some(path) = self.app.notice.folder.take() {
                        system::open_folder(&path);
                    } else if self.app.notice.icon == '\u{ed14}'
                        && let Some(url) = self.link.take()
                    {
                        system::open(&url);
                    }
                    self.app.open(None);
                }
                _ => {}
            }
        }
        if matches!(act, Monitor(_)) {
            self.system_at = 0.;
        }
        if previous != self.app.view() || matches!(act, Open(_) | Back | Close) {
            self.view_changed();
        }
        if self.saved != self.app.cfg {
            self.save();
        }
    }
    fn scan(&mut self, area: bool) {
        self.app.open(None);
        self.glass.hide();
        self.primary.hide();
        if let Some(p) = &mut self.pointer {
            p.hide();
        }
        unsafe {
            let _ = windows::Win32::Graphics::Dwm::DwmFlush();
        }
        let regions = if area {
            qr::pick().into_iter().collect::<Vec<_>>()
        } else {
            self.app.displays.iter().map(graphics::bounds).collect()
        };
        if regions.is_empty() {
            return;
        }
        self.link = None;
        if let Some(s) = &self.services {
            s.scan(regions);
        }
        self.app.message(
            '\u{ed14}',
            "Ищу QR-код",
            "Обработка на этом компьютере",
            true,
        );
    }
    fn output(&mut self, out: Output) {
        match out {
            Output::Thumbnail(path, pic) => self.renderer.thumbnail(path, pic),
            Output::Qr(result) => {
                if let Some(text) = result {
                    let copied = qr::copy(self.primary.hwnd, &text).is_ok();
                    let url = text.trim();
                    self.link = ((url.starts_with("https://") || url.starts_with("http://"))
                        && !url.contains(['\r', '\n', '\0']))
                    .then(|| url.to_owned());
                    self.app.message(
                        '\u{ed14}',
                        if copied {
                            "QR-код скопирован"
                        } else {
                            "Не удалось скопировать"
                        },
                        &text.replace(['\r', '\n'], " "),
                        true,
                    );
                } else {
                    self.app.message(
                        '\u{ed14}',
                        "QR-код не найден",
                        "Попробуйте выделить область точнее",
                        true,
                    );
                }
                if !self.app.ringing() {
                    self.app.transient = Some((View::Notice, self.app.now + 7.));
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
    fn slide(&mut self, hit: Hit, p: POINT, finish: bool) {
        let Action::Slide(kind) = hit.action else {
            return;
        };
        let x = self.local(p).0;
        let ratio = ((x - hit.bounds.x) / hit.bounds.w.max(1.)).clamp(0., 1.);
        match kind {
            Slider::Seek => {
                self.input.drag_seek = (!finish).then_some(ratio);
                if finish {
                    self.send(Transport::Seek(self.app.media.duration * ratio as f64));
                }
            }
            Slider::Volume(id) => self.audio(id, Some(ratio)),
            Slider::Scale => self.app.cfg.scale = 85 + (ratio * 45.).round() as u32,
            Slider::Gap => self.app.cfg.gap = (ratio * 24.).round() as u32,
        }
        if finish {
            self.save();
        }
        self.dirty = true;
    }
    fn scroll(&mut self, n: i32, ctrl: bool, p: POINT) {
        if self.edge || self.app.ringing() {
            return;
        }
        if ctrl {
            self.send(Transport::Switch(-n.signum()));
            return;
        }
        let kind = self.hit(p).map(|h| h.action);
        if let Some(Action::Slide(Slider::Volume(id)) | Action::Mute(id)) = kind {
            if let Some(c) = self.app.audio.channel(id) {
                self.audio(id, Some(c.level + n as f32 * 0.02));
            }
            return;
        }
        let a = &mut self.app;
        let limit = match a.view() {
            View::Shelf => Some(a.cfg.shelf.len().saturating_sub(5)),
            View::Mixer => Some(a.audio.apps.len().saturating_sub(7)),
            View::Activities => Some(a.activities.len().saturating_sub(6)),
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
                    a.karaoke_offset = (a.karaoke_offset - 90. * n as f32).clamp(lo, hi);
                    a.karaoke_resume = a.now + 4.;
                }
                View::TimerSet => {
                    a.apply(Action::Minutes(n));
                }
                View::Look => {
                    let y = self.local(p).1;
                    if y < 76. {
                        self.app.cfg.scale =
                            (self.app.cfg.scale as i32 + 5 * n).clamp(85, 130) as u32;
                    } else if y < 116. {
                        self.app.cfg.gap = (self.app.cfg.gap as i32 + 2 * n).clamp(0, 24) as u32;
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
                    self.audio(id, Some(level + 0.02 * n as f32));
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
        self.input.pull = 0.;
        self.input.lean = 0.;
        self.dirty = true;
    }
    fn handle(&mut self, e: Event) {
        match e {
            Event::Quit => self.quit = true,
            Event::Display => {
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
            Event::Key(k) if k == VK_ESCAPE.0 => {
                self.cancel();
                if self.app.forced.is_some() {
                    self.quit = true;
                } else {
                    self.action(Action::Back);
                }
            }
            Event::Key(k) if self.app.view() == View::Place => {
                if k == VK_RETURN.0 && !self.app.results.is_empty() {
                    self.action(Action::SetPlace(Some(0)));
                }
                if k == VK_BACK.0 {
                    self.app.search.pop();
                    self.dirty = true;
                }
                if k == VK_DELETE.0 {
                    self.app.search.clear();
                    self.dirty = true;
                }
            }
            Event::Char(unit)
                if self.app.view() == View::Place
                    && unit >= 32
                    && self.app.search.chars().count() < 80 =>
            {
                if (0xd800..=0xdbff).contains(&unit) {
                    self.hi_surrogate = Some(unit);
                } else {
                    for ch in char::decode_utf16(self.hi_surrogate.take().into_iter().chain([unit]))
                        .flatten()
                    {
                        if !ch.is_control() {
                            self.app.search.push(ch);
                        }
                    }
                    self.dirty = true;
                }
            }
            Event::Key(_) | Event::Char(_) => {}
            Event::Down(p) => {
                if self.app.forced.is_some() {
                    self.app.forced = None;
                    self.quit = true;
                    return;
                }
                let hit = self.hit(p);
                let scale = self.frame.as_ref().map_or(1., |f| f.scale);
                self.press = Some(Press {
                    first: p,
                    last: p,
                    at: self.app.now,
                    speed: (0., 0.),
                    hit,
                    edge: self.edge,
                    compact: self.app.view().compact(),
                    scale,
                });
                self.input.pressed = true;
                self.dirty = true;
                window::capture(self.primary.hwnd);
                if let Some(h) = hit {
                    self.slide(h, p, false);
                }
            }
            Event::Move(p) => {
                let local = self.local(p);
                if p == self.mouse && self.input.pointer == Some(local) {
                    return;
                }
                self.mouse = p;
                self.input.pointer = Some(local);
                self.dirty = true;
                if let Some(press) = self.press.as_mut() {
                    press.sample(p, self.app.now);
                    let (dx, dy) = press.delta(p);
                    if let Some(hit) = press.hit {
                        if let Action::File(i) = hit.action
                            && dx.hypot(dy) > 5.
                            && self.services.is_some()
                        {
                            self.cancel();
                            if let Some(path) = self.app.cfg.shelf.get(i).cloned()
                                && shelf::drag(self.primary.hwnd, &path)
                            {
                                self.action(Action::Remove(i));
                            }
                            self.collapse_at = self.app.now + 2.5;
                        } else if matches!(hit.action, Action::Slide(_)) {
                            self.slide(hit, p, false);
                        }
                    } else if press.compact || press.edge {
                        if dx.abs() > dy.abs() && !press.edge {
                            self.input.lean = dx;
                            self.input.pull = 0.;
                        } else {
                            self.input.pull = dy.max(0.);
                            self.input.lean = 0.;
                        }
                    }
                }
            }
            Event::Up(p) => {
                let Some(mut down) = self.press.take() else {
                    return;
                };
                window::release();
                down.sample(p, self.app.now);
                let (dx, dy) = down.delta(p);
                self.cancel();
                if down.edge {
                    if dy >= 28. {
                        self.app.open(Some(View::Menu));
                        self.view_changed();
                    } else if dx.hypot(dy) < 5. {
                        self.edge = false;
                        self.edge_at = self.app.now + 2.;
                    }
                    return;
                }
                if let Some(h) = down.hit {
                    if matches!(h.action, Action::Slide(_)) {
                        self.slide(h, p, true);
                    } else if self.hit(p).is_some_and(|now| now.action == h.action) {
                        self.action(h.action);
                    }
                    return;
                }
                let (vx, vy) = if self.app.now - down.at < 0.09 {
                    down.speed
                } else {
                    (0., 0.)
                };
                match gesture(dx, dy, vx, vy) {
                    Gesture::Tap | Gesture::Pull => {
                        self.app.toggle();
                        self.view_changed();
                    }
                    Gesture::Skip(n) if down.compact && self.app.active_media() => {
                        self.send(Transport::Skip(n))
                    }
                    _ => {}
                }
            }
        }
    }
    fn status(&mut self) {
        let now = self.app.now;
        if self.system_at <= now {
            self.system_at = now + 0.5;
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
                && self.app.cfg.on(Flag::HideFullscreen)
                && full
                && self.app.displays[chosen].id == active;
            if self.hidden_full != hide || chosen != self.current_monitor {
                self.current_monitor = chosen;
                self.hidden_full = hide;
                self.dirty = true;
            }
        }
        if self.app.forced.is_some() || self.read_at > now {
            return;
        }
        self.read_at = now + 1.;
        let (clock, date) = system::clock();
        if self.app.clock != clock || self.app.date != date {
            self.app.clock = clock;
            self.app.date = date;
            self.dirty = true;
        }
        if self.services.is_none() {
            return;
        }
        if let Some(focus) = system::focus()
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
                .is_some_and(|((_, x), (_, y))| x != y)
            {
                self.app.flash(View::Charge, 3., false);
            }
            self.app.battery = battery;
            self.dirty = true;
        }
    }
    fn track_hover(&mut self) {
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
        if over && mouse != self.mouse {
            self.input.pointer = Some(pos);
            self.dirty = true;
        }
        if !over && self.press.is_none() {
            self.input.pointer = None;
        }
        if self.app.panel.is_some()
            && !over
            && self.press.is_none()
            && !self.app.dragging_files
            && !matches!(self.app.view(), View::Place | View::Karaoke)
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
        let visible = !self.edge && !self.hidden_full && now >= self.app.away_until && !over;
        let pointer_enabled = visible
            && self.app.cfg.on(Flag::PointerLyric)
            && self.app.media.playing
            && !self.app.lines.is_empty()
            && self.app.cfg.mode == Mode::Normal;
        if pointer_enabled && (mouse != self.mouse || self.last_pointer + 0.075 <= now) {
            let v = (mouse.x - self.mouse.x) as f32 / 55.;
            self.last_pointer = now;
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
            let scale = d.dpi as f32 / 96.;
            if let Some(img) = self.renderer.pointer_lyric(&self.app, scale, v) {
                if self.pointer.is_none() {
                    self.pointer = Window::new(true).ok();
                }
                let right = d.left + d.width - img.width() as i32 - 4;
                let bottom = d.top + d.height - img.height() as i32 - 4;
                let x = if mouse.x + 19 > right {
                    mouse.x - img.width() as i32 - 12
                } else {
                    mouse.x + 19
                };
                let y = if mouse.y + 18 > bottom {
                    mouse.y - img.height() as i32 - 10
                } else {
                    mouse.y + 18
                };
                if let Some(p) = &mut self.pointer {
                    let _ = p.show(x.max(d.left), y.max(d.top), &img);
                }
            } else if let Some(p) = &mut self.pointer {
                p.hide();
            }
        } else if !pointer_enabled && let Some(p) = &mut self.pointer {
            p.hide();
        }
        self.mouse = mouse;
    }
    fn paint(&mut self) -> Result<(), String> {
        let now = self.app.now;
        if (self.hidden_full || now < self.app.away_until) && !self.app.ringing() {
            self.glass.hide();
            self.primary.hide();
            self.frame = None;
            return Ok(());
        }
        let a = &self.app;
        let m = &a.displays[self.current_monitor];
        let scale = (m.dpi as f32 / 96. * a.cfg.scale as f32 / 100.)
            .min(m.height as f32 / 510.)
            .min(m.width as f32 / 580.)
            .clamp(0.45, 5.);
        self.input.dt = self
            .frame
            .as_ref()
            .map(|_| ((now - self.last_draw) as f32).clamp(0.001, 0.05));
        let frame = self.renderer.render(a, scale, self.input);
        let mut x = m.left + m.width / 2 - frame.center;
        let y = m.top
            + if self.edge {
                0
            } else {
                (a.cfg.gap as f32 * m.dpi as f32 / 96.).round() as i32
            }
            - frame.top;
        x = x.clamp(
            m.left,
            (m.left + m.width - frame.pix.width() as i32).max(m.left),
        );
        self.primary
            .show(x, y, &frame.pix)
            .map_err(|e| e.to_string())?;
        self.glass.sync(
            self.primary.hwnd,
            &frame,
            x,
            y,
            !self.edge && a.cfg.on(Flag::Glass) && a.cfg.mode == Mode::Normal,
        );
        self.last_draw = now;
        self.dirty = frame.moving;
        let cadence = if self.dirty || self.press.is_some() {
            0.016
        } else if a.cfg.mode != Mode::Normal {
            0.25
        } else if matches!(
            a.view(),
            View::Media
                | View::MediaBig
                | View::Toast
                | View::Karaoke
                | View::Headset
                | View::Activity
        ) || a.ringing()
            || a.cfg.on(Flag::Bass)
        {
            0.033
        } else if a.timer.running() || a.obs.recording || a.view() == View::Place {
            0.16
        } else {
            1.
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
        let ringing = self.app.ringing();
        self.app.tick(self.start.elapsed().as_secs_f64());
        if self.app.ringing()
            && (!ringing || self.app.now - self.last_alert >= 1.5)
            && self.services.is_some()
        {
            window::alert();
            self.last_alert = self.app.now;
        }
        self.status();
        for e in window::events() {
            self.handle(e);
        }
        while let Ok(event) = self.drops.try_recv() {
            match event {
                DropEvent::Hover(over) => {
                    self.app.dragging_files = over;
                    if over {
                        self.app.open(Some(View::Shelf));
                        self.view_changed();
                    } else {
                        self.collapse_at = self.app.now + 1.;
                    }
                }
                DropEvent::Files(files) => self.add_files(files),
            }
            self.dirty = true;
        }
        if let Some(s) = &mut self.services {
            let visible = !self.edge && !self.hidden_full && self.app.now >= self.app.away_until;
            let (changed, items) = s.poll(&mut self.app, visible);
            self.dirty |= changed;
            for item in items {
                self.output(item);
            }
        }
        if before != self.app.view() {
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
            17 if view == View::Place => send(WM_CHAR, 'Я' as usize, 0)?,
            18 if self.app.search == "Я" => send(WM_KEYDOWN, VK_ESCAPE.0 as usize, 0)?,
            19 if view == View::Weather => self.quit = true,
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
pub fn run(args: &[OsString], gate: Option<Instance>) -> Result<(), String> {
    let mut island = Runtime::new(args, gate)?;
    while !island.quit {
        let begin = Instant::now();
        island.step()?;
        let delay = if island.dirty || island.press.is_some() {
            16
        } else if island.app.cfg.on(Flag::PointerLyric) && island.app.media.playing {
            22
        } else if island.app.view().compact()
            && !island.app.media.playing
            && !island.app.timer.running()
            && !island.app.cfg.on(Flag::Bass)
        {
            100
        } else {
            ((island.draw_at - island.app.now) * 1000.).clamp(16., 100.) as u32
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
