use crate::{
    activity::Activity,
    config::{Flag, Mode, Monitor, Settings},
    lyrics::{self, Line},
    obs, update,
    weather::{Forecast, Place},
};
use std::{path::PathBuf, sync::Arc};
use tiny_skia::Pixmap;

macro_rules! views {
    ($($view:ident),* $(,)?) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
        pub enum View {$($view),*}
        impl View {
            pub const ALL:&'static [View]=&[$(Self::$view),*];
            pub fn parse(s:&str)->Option<View> {
                Self::ALL.iter().copied().find(|v|format!("{v:?}").eq_ignore_ascii_case(s))
            }
        }
    }
}
views!(
    Idle, Activity, Activities, Mixer, Modes, Karaoke, Media, Timer, Record, Volume, Charge,
    Headset, Focus, Toast, Notice, MediaBig, IdleBig, TimerBig, TimerSet, RecordBig, RecordSet,
    Menu, Settings, Look, Shelf, Weather, Place, Qr, Update, Lyrics, Loading
);
impl View {
    pub fn compact(self) -> bool {
        matches!(
            self,
            Self::Idle
                | Self::Media
                | Self::Activity
                | Self::Timer
                | Self::Record
                | Self::Volume
                | Self::Charge
                | Self::Focus
                | Self::Loading
        )
    }
    pub fn parent(self) -> Option<Self> {
        use View::*;
        match self {
            Activities | Modes | Update | Lyrics => Some(Settings),
            Place => Some(Weather),
            Karaoke => Some(MediaBig),
            Settings | Mixer | Look | Shelf | Weather | Qr | TimerSet | RecordSet => Some(Menu),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Timer {
    pub total: f64,
    rest: f64,
    started: Option<f64>,
}
impl Timer {
    pub fn start(&mut self, seconds: f64, now: f64) {
        if seconds > 0. && seconds.is_finite() {
            *self = Self {
                total: seconds,
                rest: seconds,
                started: Some(now),
            };
        }
    }
    pub fn running(&self) -> bool {
        self.started.is_some()
    }
    pub fn active(&self) -> bool {
        self.total > 0.
    }
    pub fn left(&self, now: f64) -> f64 {
        (self.rest - self.started.map_or(0., |t| (now - t).max(0.))).max(0.)
    }
    pub fn share(&self, now: f64) -> f32 {
        if self.active() {
            (self.left(now) / self.total) as f32
        } else {
            0.
        }
    }
    pub fn toggle(&mut self, now: f64) {
        if self.running() {
            self.rest = self.left(now);
            self.started = None;
        } else if self.active() {
            self.started = Some(now);
        }
    }
}

pub fn time(seconds: f64) -> String {
    let s = seconds.max(0.) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
pub fn timer_time(seconds: f64) -> String {
    let s = seconds.ceil().max(0.) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[derive(Clone, Debug, Default)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub source: String,
    pub source_name: String,
    pub playing: bool,
    pub duration: f64,
    pub position: f64,
    pub stamp: f64,
    pub rate: f64,
    pub seekable: bool,
    pub cover: Option<Arc<Pixmap>>,
    pub color: u32,
}
impl Media {
    pub fn available(&self) -> bool {
        !self.title.is_empty()
    }
    pub fn at(&self, now: f64) -> f64 {
        let moving = if self.playing {
            (now - self.stamp).max(0.) * self.rate
        } else {
            0.
        };
        let position = (self.position + moving).max(0.);
        if self.duration > 0. {
            position.min(self.duration)
        } else {
            position
        }
    }
    pub fn key(&self, sources: u32) -> lyrics::Key {
        lyrics::Key {
            title: self.title.clone(),
            artist: self.artist.clone(),
            sources,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel {
    pub id: u32,
    pub label: String,
    pub level: f32,
    pub muted: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub master: Channel,
    pub apps: Vec<Channel>,
    pub device: String,
    pub app_id: Option<u32>,
}
impl Audio {
    pub fn channel(&self, id: u32) -> Option<&Channel> {
        if id == 0 {
            Some(&self.master)
        } else {
            self.apps.iter().find(|a| a.id == id)
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Gadget {
    #[default]
    Earbuds,
    Headphones,
    Speaker,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Headset {
    pub name: String,
    pub charge: u8,
    pub kind: Gadget,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transport {
    Toggle,
    Skip(i32),
    Switch(i32),
    Seek(f64),
    SeekFraction(f64),
    Open,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slider {
    Scale,
    Gap,
    Volume(u32),
    Seek,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Pointer,
    SeekHover,
    Backdrop,
    Change,
    Accent,
    Dots,
    LineBar,
    Mode,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open(View),
    Back,
    Close,
    Toggle(Flag),
    Choose(Choice, u32),
    Monitor(i32),
    Autostart,
    Provider(u32),
    Exit,
    Minutes(i32),
    Preset(i32),
    Start,
    Pause,
    Stop,
    Obs(obs::Command),
    Player(Transport),
    Slide(Slider),
    Mute(u32),
    PickFiles,
    Remove(usize),
    Clear,
    File(usize),
    Qr(bool),
    SetPlace(Option<usize>),
    Search,
    RefreshWeather,
    Check,
    Install,
    Notice,
}
#[derive(Clone, Debug, Default)]
pub struct Notice {
    pub title: String,
    pub detail: String,
    pub icon: char,
    pub folder: Option<PathBuf>,
}

pub struct App {
    pub cfg: Settings,
    pub now: f64,
    pub clock: String,
    pub date: String,
    pub forced: Option<View>,
    pub panel: Option<View>,
    pub transient: Option<(View, f64)>,
    pub notice: Notice,
    pub timer: Timer,
    pub minutes: i32,
    pub alarm_until: f64,
    pub away_until: f64,
    pub media: Media,
    pub last_played: f64,
    pub lines: Vec<Line>,
    pub levels: [f32; 8],
    pub audio: Audio,
    pub volume_until: f64,
    pub volume_id: u32,
    pub obs: obs::Status,
    pub obs_stamp: f64,
    pub activities: Vec<Activity>,
    pub headset: Option<Headset>,
    pub battery: Option<(u8, bool)>,
    pub focus: bool,
    pub forecast: Option<Forecast>,
    pub weather_info: String,
    pub search: String,
    pub results: Vec<Place>,
    pub search_info: String,
    pub displays: Vec<Monitor>,
    pub update: update::Stage,
    pub autostart: bool,
    pub scroll: usize,
    pub karaoke_offset: f32,
    pub karaoke_resume: f64,
    pub cover_switch: f64,
    pub direction: i32,
    pub dragging_files: bool,
    pub reduced_motion: bool,
}
impl Default for App {
    fn default() -> Self {
        Self {
            cfg: Settings::default(),
            now: 0.,
            clock: "00:00".into(),
            date: String::new(),
            forced: None,
            panel: None,
            transient: None,
            notice: Notice::default(),
            timer: Timer::default(),
            minutes: 25,
            alarm_until: 0.,
            away_until: 0.,
            media: Media::default(),
            last_played: f64::NEG_INFINITY,
            lines: vec![],
            levels: [0.; 8],
            audio: Audio::default(),
            volume_until: 0.,
            volume_id: 0,
            obs: obs::Status::default(),
            obs_stamp: 0.,
            activities: vec![],
            headset: None,
            battery: None,
            focus: false,
            forecast: None,
            weather_info: "Уточняем погоду…".into(),
            search: String::new(),
            results: vec![],
            search_info: String::new(),
            displays: vec![],
            update: update::Stage::Idle,
            autostart: false,
            scroll: 0,
            karaoke_offset: 0.,
            karaoke_resume: 0.,
            cover_switch: -10.,
            direction: 1,
            dragging_files: false,
            reduced_motion: false,
        }
    }
}
impl App {
    pub fn ringing(&self) -> bool {
        self.now < self.alarm_until
    }
    pub fn active_media(&self) -> bool {
        self.media.available() && (self.media.playing || self.now - self.last_played < 30.)
    }
    pub fn show_activities(&self) -> bool {
        self.cfg.on(Flag::Activities) && self.cfg.mode != Mode::Game
    }
    pub fn position(&self) -> f64 {
        self.media.at(self.now)
    }
    pub fn recording_time(&self) -> f64 {
        self.obs.seconds
            + if self.obs.recording && !self.obs.paused {
                (self.now - self.obs_stamp).max(0.)
            } else {
                0.
            }
    }
    /// The visual cue slightly anticipates playback, independent of seeking and the clock.
    pub fn lyric_time(&self) -> f64 {
        self.position() + 0.2
    }
    pub fn line(&self) -> Option<usize> {
        lyrics::index(&self.lines, self.lyric_time())
    }
    pub fn accent(&self) -> u32 {
        if self.cfg.accent != 0 {
            self.cfg.accent
        } else if self.media.color != 0 {
            self.media.color
        } else {
            0x67d5ff
        }
    }
    pub fn view(&self) -> View {
        use View::*;
        if let Some(v) = self.forced {
            return v;
        }
        if self.ringing() {
            return Notice;
        }
        if let Some(v) = self.panel {
            return match v {
                MediaBig | Karaoke if !self.media.available() => IdleBig,
                TimerBig if !self.timer.active() => TimerSet,
                RecordBig | RecordSet if self.obs.recording => RecordBig,
                RecordBig => RecordSet,
                _ => v,
            };
        }
        if let Some((v, end)) = self.transient
            && end > self.now
            && (v != Toast || self.media.available())
        {
            return v;
        }
        if matches!(self.update, update::Stage::Downloading(..)) {
            Loading
        } else if self.active_media() {
            Media
        } else if self.show_activities() && !self.activities.is_empty() {
            Activity
        } else if self.obs.recording {
            Record
        } else if self.timer.active() {
            Timer
        } else {
            Idle
        }
    }
    pub fn open(&mut self, view: Option<View>) {
        self.transient = None;
        self.alarm_until = 0.;
        self.scroll = 0;
        self.karaoke_offset = 0.;
        self.karaoke_resume = 0.;
        self.panel = view;
        if view == Some(View::Place) {
            self.results.clear();
            self.search.clear();
            self.search_info.clear();
        }
    }
    pub fn toggle(&mut self) {
        let target = if self.ringing() || self.panel.is_some() {
            None
        } else if self.view() == View::Volume {
            Some(View::Mixer)
        } else if self.view() == View::Activity {
            Some(View::Activities)
        } else if self.active_media() {
            Some(View::MediaBig)
        } else if self.obs.recording {
            Some(View::RecordBig)
        } else if self.timer.active() {
            Some(View::TimerBig)
        } else if self.media.available() {
            Some(View::MediaBig)
        } else {
            Some(View::IdleBig)
        };
        self.open(target);
    }
    pub fn flash(&mut self, view: View, seconds: f64, force: bool) -> bool {
        if self.ringing()
            || (!force
                && (self.cfg.mode == Mode::Game
                    || self.panel.is_some()
                    || self.now < self.away_until))
        {
            return false;
        }
        if force {
            self.panel = None;
            self.away_until = 0.;
        }
        self.transient = Some((view, self.now + seconds));
        true
    }
    pub fn message(&mut self, icon: char, title: &str, detail: &str, force: bool) {
        if self.flash(View::Notice, 3.5, force) {
            self.notice = Notice {
                title: title.into(),
                detail: detail.into(),
                icon,
                folder: None,
            };
        }
    }
    pub fn tick(&mut self, now: f64) {
        self.now = now;
        if self.media.playing {
            self.last_played = now;
        }
        if self.transient.is_some_and(|(_, deadline)| deadline <= now) {
            self.transient = None;
        }
        if self.timer.running() && self.timer.left(now) <= 0. {
            let length = timer_time(self.timer.total);
            self.timer = Timer::default();
            self.open(None);
            self.away_until = 0.;
            self.alarm_until = now + 12.;
            self.notice = Notice {
                title: "Время вышло".into(),
                detail: format!("Таймер · {length}"),
                icon: '\u{e823}',
                folder: None,
            };
        }
        if self.karaoke_resume <= now {
            self.karaoke_offset = 0.;
        }
    }
    pub fn set_media(&mut self, track: Media) {
        let changed = self.media.title != track.title
            || self.media.artist != track.artist
            || self.media.source != track.source;
        if changed {
            self.cover_switch = self.now;
            self.lines.clear();
            if track.available() && self.media.available() && track.playing {
                self.flash(View::Toast, 3.2, false);
            }
            self.karaoke_offset = 0.;
        }
        self.media = track;
        if self.media.playing {
            self.last_played = self.now;
        }
    }
    pub fn monitor(&mut self, step: i32) {
        let names: Vec<_> = ["", "active"]
            .into_iter()
            .chain(self.displays.iter().map(|d| d.id.as_str()))
            .collect();
        let i = names
            .iter()
            .position(|s| *s == self.cfg.monitor)
            .unwrap_or(0);
        self.cfg.monitor = names[(i as i32 + step).rem_euclid(names.len() as i32) as usize].into();
    }
    pub fn choose(&mut self, key: Choice, n: u32) {
        use Choice::*;
        match key {
            Pointer => {
                self.cfg.set(Flag::PointerLyric, n != 0);
                self.cfg.pointer_shape = n.saturating_sub(1);
            }
            SeekHover => self.cfg.seek_hover = n,
            Backdrop => self.cfg.backdrop = n,
            Change => self.cfg.lyric_change = n,
            Accent => self.cfg.accent = n,
            Dots => self.cfg.set(Flag::Dots, n > 0),
            LineBar => self.cfg.set(Flag::LineBar, n > 0),
            Mode => self.cfg.mode = crate::config::Mode::resolve(Some(n), false, false),
        }
        self.cfg.normalize();
    }
    pub fn apply(&mut self, a: Action) -> bool {
        use Action::*;
        match a {
            Open(v) => self.open(Some(v)),
            Close => self.open(None),
            Back => self.open(self.view().parent()),
            Toggle(f) => self.cfg.toggle(f),
            Choose(c, n) => self.choose(c, n),
            Monitor(i) => self.monitor(i),
            Provider(n) => {
                let next = self.cfg.sources ^ (1 << n);
                if next != 0 {
                    self.cfg.sources = next;
                }
            }
            Minutes(n) => self.minutes = (self.minutes + n).clamp(1, 99),
            Preset(n) => self.minutes = n.clamp(1, 99),
            Start => {
                self.timer.start(f64::from(self.minutes * 60), self.now);
                self.open(None);
            }
            Stop => {
                self.timer = Timer::default();
                self.open(None);
            }
            Pause => self.timer.toggle(self.now),
            Clear => {
                self.cfg.shelf.clear();
                self.scroll = 0;
            }
            Remove(i) => {
                if i < self.cfg.shelf.len() {
                    self.cfg.shelf.remove(i);
                }
                self.scroll = self.scroll.min(self.cfg.shelf.len().saturating_sub(5));
            }
            SetPlace(index) => {
                self.cfg.place = index.and_then(|i| self.results.get(i)).cloned();
                self.cfg.set(Flag::Weather, true);
                self.forecast = None;
                self.open(Some(View::Weather));
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn countdown_keeps_paused_time_and_alarm_cannot_be_interrupted() {
        let mut a = App::default();
        a.timer.start(10., 0.);
        a.tick(4.);
        a.apply(Action::Pause);
        a.tick(44.);
        assert_eq!(a.timer.left(a.now), 6.);
        a.cfg.mode = Mode::Game;
        assert!(!a.flash(View::Volume, 1., false));
        a.apply(Action::Pause);
        a.tick(50.);
        assert!(a.ringing());
        assert!(!a.flash(View::Volume, 1., true));
        assert_eq!(a.view(), View::Notice);
        a.toggle();
        assert_eq!(a.view(), View::Idle);
    }
    #[test]
    fn player_lingers_then_reveals_other_activities() {
        let mut a = App::default();
        a.timer.start(80., 0.);
        a.obs.recording = true;
        a.media.title = "test".into();
        a.media.playing = true;
        a.tick(1.);
        assert_eq!(a.view(), View::Media);
        a.media.playing = false;
        a.tick(30.);
        assert_eq!(a.view(), View::Media);
        a.tick(32.);
        assert_eq!(a.view(), View::Record);
        a.obs.recording = false;
        assert_eq!(a.view(), View::Timer);
        a.open(Some(View::Menu));
        assert!(!a.flash(View::Volume, 1., false));
    }
    #[test]
    fn all_debug_views_round_trip_and_timer_has_bounds() {
        for &v in View::ALL {
            assert_eq!(View::parse(&format!("{v:?}")), Some(v));
        }
        let mut a = App::default();
        assert_eq!(a.minutes, 25);
        a.apply(Action::Minutes(-101));
        assert_eq!(a.minutes, 1);
        a.apply(Action::Minutes(200));
        a.apply(Action::Start);
        assert_eq!(timer_time(a.timer.left(0.)), "99:00");
    }

    #[test]
    fn position_can_advance_before_duration_is_known() {
        let mut a = App {
            media: Media {
                position: 3.,
                playing: true,
                rate: 1.25,
                stamp: 1.,
                ..Default::default()
            },
            ..Default::default()
        };
        a.lines.push(Line {
            at: 4.4,
            text: "test".into(),
        });
        a.tick(2.);
        assert_eq!(a.position(), 4.25);
        assert_eq!(a.line(), Some(0));
        a.media.duration = 4.;
        assert_eq!(a.position(), 4.);
        assert_eq!(a.line(), None);
    }
}
