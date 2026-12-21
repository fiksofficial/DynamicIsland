use crate::{
    activity::Activity,
    config::{Flag, Mode, Monitor, Settings},
    lyrics::{self, Line},
    obs,
    spectrum::Signal,
    update,
    weather::{Forecast, Issue, Place},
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
    pub fn description(&self) -> String {
        if self.total >= 60. {
            format!("{} мин", (self.total / 60.).round())
        } else {
            format!("{} с", self.total as u32)
        }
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
    // A player can expose a percentage through its UI before it publishes a duration.
    pub bar_percent: Option<u8>,
    pub live_without_timeline: bool,
    pub cover: Option<Arc<Pixmap>>,
    pub color: u32,
}
impl Media {
    pub fn available(&self) -> bool {
        !self.title.is_empty() || self.live_without_timeline
    }
    pub fn name(&self) -> &str {
        if !self.title.is_empty() || !self.live_without_timeline {
            &self.title
        } else if self.source_name.is_empty() {
            "Без названия"
        } else {
            &self.source_name
        }
    }
    pub fn progress(&self, now: f64) -> f32 {
        if self.duration >= 1. {
            (self.at(now) / self.duration).clamp(0., 1.) as f32
        } else {
            f32::from(self.bar_percent.unwrap_or_default()) / 100.
        }
    }
    pub fn at(&self, now: f64) -> f64 {
        let moving = if self.playing && (self.duration > 0. || self.seekable || self.position > 0.)
        {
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
pub(crate) const MIXER_ROWS: usize = 6;
pub(crate) const ACTIVITY_ROWS: usize = 5;
pub(crate) const SHELF_COLUMNS: usize = 5;
pub(crate) const SYSTEM_SOUNDS: u32 = u32::MAX;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub master: Channel,
    pub apps: Vec<Channel>,
    pub device_id: String,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    Preview(Choice),
    FollowLyrics,
    Monitor,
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoticeKind {
    #[default]
    Warning,
    Bell,
    Wifi(bool),
    Wired(bool),
    Mobile(bool),
    Offline,
    Vpn(bool),
    Headphones,
    Speaker,
    Recording,
    RecordError,
    Picking,
    Qr,
    NoQr,
}
#[derive(Clone, Debug)]
pub enum NoticeTarget {
    Recording(PathBuf),
    Link(String),
}
#[derive(Clone, Debug, Default)]
pub struct Notice {
    pub title: String,
    pub detail: String,
    pub kind: NoticeKind,
    pub target: Option<NoticeTarget>,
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
    pub hidden_fullscreen: bool,
    pub media: Media,
    pub last_played: f64,
    pub lines: Vec<Line>,
    pub signal: Signal,
    pub lyrics_pending: bool,
    pub preview: Option<Choice>,
    pub audio: Audio,
    pub volume_until: f64,
    pub push_until: f64,
    pub volume_id: u32,
    pub obs: obs::Status,
    pub obs_stamp: f64,
    pub activities: Vec<Activity>,
    pub headset: Option<Headset>,
    pub battery: Option<(u8, bool)>,
    pub focus: bool,
    pub forecast: Option<Forecast>,
    pub weather_issue: Option<Issue>,
    pub search: crate::weather::Query,
    pub results: Vec<Place>,
    pub search_info: String,
    pub displays: Vec<Monitor>,
    pub update: update::Stage,
    pub autostart: bool,
    pub scroll: usize,
    pub karaoke_offset: f32,
    pub karaoke_resume: f64,
    pub cover_switch: f64,
    pub shake_until: f64,
    pub switch_at: f64,
    pub skip_at: f64,
    pub show_source: bool,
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
            hidden_fullscreen: false,
            media: Media::default(),
            last_played: f64::NEG_INFINITY,
            lines: vec![],
            signal: Signal::default(),
            lyrics_pending: false,
            preview: None,
            audio: Audio::default(),
            volume_until: 0.,
            push_until: 0.,
            volume_id: 0,
            obs: obs::Status::default(),
            obs_stamp: 0.,
            activities: vec![],
            headset: None,
            battery: None,
            focus: false,
            forecast: None,
            weather_issue: None,
            search: Default::default(),
            results: vec![],
            search_info: String::new(),
            displays: vec![],
            update: update::Stage::Idle,
            autostart: false,
            scroll: 0,
            karaoke_offset: 0.,
            karaoke_resume: 0.,
            cover_switch: -10.,
            shake_until: 0.,
            switch_at: f64::NEG_INFINITY,
            skip_at: f64::NEG_INFINITY,
            show_source: false,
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
    pub(crate) fn alarm_phase(&self) -> f32 {
        (self.now - self.alarm_until).rem_euclid(1.5) as f32
    }
    #[cfg(any(windows, test))]
    pub(crate) fn show_volume(&mut self, id: u32) {
        if self.view() == View::MediaBig {
            self.volume_id = id;
            self.volume_until = self.now + 1.9;
        } else if self.panel.is_none() {
            self.flash(View::Volume, 1.6, false);
        }
    }
    #[cfg(any(windows, test))]
    pub(crate) fn volume_limit(&mut self, up: bool) -> bool {
        let c = &self.audio.master;
        if (up && (c.muted || c.level < 0.999)) || (!up && c.level > 0.001) {
            return false;
        }
        self.push_until = self.now + 0.14;
        self.show_volume(0);
        true
    }
    #[cfg(windows)]
    pub(crate) fn slider_value(&self, slider: Slider) -> Option<f32> {
        match slider {
            Slider::Scale => Some((self.cfg.scale as f32 - 85.) / 45.),
            Slider::Gap => Some(self.cfg.gap as f32 / 24.),
            Slider::Volume(id) => self.audio.channel(id).map(|ch| ch.level),
            Slider::Seek => None,
        }
    }
    pub fn active_media(&self) -> bool {
        self.media.available() && (self.media.playing || self.now - self.last_played < 30.)
    }
    pub fn show_activities(&self) -> bool {
        self.cfg.on(Flag::Activities) && self.cfg.mode != Mode::Game
    }
    pub fn activity_ring(&self) -> bool {
        self.show_activities() && !self.activities.is_empty() && self.view() == View::Media
    }
    pub fn bass_enabled(&self) -> bool {
        self.cfg.on(Flag::Bass) && self.cfg.mode != Mode::Game
    }
    pub fn eq_visible(&self) -> bool {
        self.cfg.mode != Mode::Game
            && matches!(self.view(), View::Toast | View::MediaBig | View::Media)
            && !self.activity_ring()
    }
    pub fn position(&self) -> f64 {
        self.media.at(self.now)
    }
    pub fn recording_time(&self) -> f64 {
        self.obs.elapsed(self.now - self.obs_stamp)
    }
    pub fn recording_saved(&mut self, path: PathBuf, seconds: f64) {
        if matches!(self.panel, Some(View::RecordBig | View::RecordSet)) {
            self.panel = None;
        }
        self.notify(
            Notice {
                kind: NoticeKind::Recording,
                title: format!("Запись сохранена · {}", time(seconds)),
                detail: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                target: Some(NoticeTarget::Recording(path)),
            },
            5.,
            false,
        );
    }
    pub(crate) fn shelf_start(&self) -> usize {
        if self.dragging_files && self.panel != Some(View::Shelf) {
            return 0;
        }
        self.scroll
            .min(self.cfg.shelf.len().saturating_sub(SHELF_COLUMNS))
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
            0xffffff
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
        if self.dragging_files {
            return Shelf;
        }
        if let Some(v) = self.panel {
            return match v {
                IdleBig | MediaBig => self.player_view(),
                Karaoke if !self.media.available() => IdleBig,
                TimerBig if !self.timer.active() => self.player_view(),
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
        self.preview = None;
        if view == Some(View::Place) {
            self.results.clear();
            self.search = Default::default();
            self.search_info.clear();
        }
    }
    pub(crate) fn cities(&self) -> &[Place] {
        if self.search.needle().is_empty() {
            self.cfg.place.as_slice()
        } else {
            &self.results
        }
    }
    fn player_view(&self) -> View {
        if self.media.available() {
            View::MediaBig
        } else {
            View::IdleBig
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
        } else {
            Some(self.player_view())
        };
        self.open(target);
    }
    pub fn flash(&mut self, view: View, seconds: f64, force: bool) -> bool {
        if self.ringing()
            || self.panel == Some(View::Notice)
            || (!force
                && (self.cfg.mode == Mode::Game
                    || self.hidden_fullscreen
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
    pub fn message(&mut self, kind: NoticeKind, title: &str, detail: &str, force: bool) {
        self.notify(
            Notice {
                kind,
                title: title.into(),
                detail: detail.into(),
                target: None,
            },
            3.2,
            force,
        );
    }
    pub(crate) fn notify(&mut self, notice: Notice, seconds: f64, force: bool) {
        if self.flash(View::Notice, seconds, force) {
            self.notice = notice;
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
            let length = self.timer.description();
            self.timer = Timer::default();
            self.open(None);
            self.away_until = 0.;
            self.alarm_until = now + 12.;
            self.notice = Notice {
                title: "Таймер".into(),
                detail: format!("Время вышло · {length}"),
                kind: NoticeKind::Bell,
                target: None,
            };
        }
        if self.karaoke_resume <= now {
            self.karaoke_offset = 0.;
        }
    }
    pub fn set_media(&mut self, track: Media) {
        const TOAST: f64 = 3.2;
        let title = self.media.name() != track.name();
        let source = self.media.source != track.source;
        let requested = self.now - self.switch_at < 3.;
        let turned = source && requested && track.available();
        if source {
            self.show_source = turned;
        } else if title && !requested {
            self.show_source = false;
        }
        if title || self.media.artist != track.artist || source {
            self.cover_switch = self.now;
            if self.now - self.skip_at >= 3. {
                self.direction = 1;
            }
            self.shake_until = if track.available()
                && self.media.available()
                && self.bass_enabled()
                && self.cfg.mode == Mode::Normal
            {
                self.now + TOAST + 1.5
            } else {
                0.
            };
            // Changing only the source doesn't invalidate a matching lyric search.
            if title || self.media.artist != track.artist {
                self.lines.clear();
            }
            if turned || (title && track.available() && track.playing) {
                self.flash(View::Toast, TOAST, false);
            }
            self.karaoke_offset = 0.;
            self.karaoke_resume = 0.;
        }
        self.media = track;
        if self.media.playing || turned {
            self.last_played = self.now;
        }
    }
    fn next_monitor(&mut self) {
        let mut names = ["", "active"]
            .into_iter()
            .chain(self.displays.iter().map(|d| d.id.as_str()));
        let _ = names.find(|s| *s == self.cfg.monitor);
        self.cfg.monitor = names.next().unwrap_or_default().into();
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
            Preview(which) => {
                self.preview = (self.preview != Some(which)).then_some(which);
                self.scroll = 0;
            }
            FollowLyrics => {
                self.karaoke_offset = 0.;
                self.karaoke_resume = 0.;
            }
            Monitor => self.next_monitor(),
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
                self.scroll = self.shelf_start();
            }
            SetPlace(index) => {
                let selected = match index {
                    Some(i) => {
                        let Some(place) = self.cities().get(i) else {
                            return true;
                        };
                        Some(place)
                    }
                    None => None,
                };
                if self.cfg.place.as_ref() != selected {
                    self.cfg.place = selected.cloned();
                    self.forecast = None;
                    self.weather_issue = None;
                }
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
    fn saved_city_stays_selectable_and_does_not_enable_disabled_weather() {
        let mut a = App::default();
        a.cfg.set(Flag::Weather, false);
        let city = Place {
            name: "Минск".into(),
            region: "Беларусь".into(),
            lat: 53.9,
            lon: 27.56,
        };
        a.cfg.place = Some(city.clone());
        a.open(Some(View::Place));
        a.search = " Б ".into();
        assert_eq!(a.cities(), std::slice::from_ref(&city));
        a.search = "Ба".into();
        assert!(a.cities().is_empty());
        a.apply(Action::SetPlace(Some(0)));
        assert_eq!(a.view(), View::Place);
        a.results.push(Place {
            name: "Баку".into(),
            region: "Азербайджан".into(),
            lat: 40.4,
            lon: 49.8,
        });
        a.apply(Action::SetPlace(Some(0)));
        assert_eq!(a.view(), View::Weather);
        assert_eq!(a.cfg.place.as_ref().unwrap().name, "Баку");
        assert!(!a.cfg.on(Flag::Weather));
        a.apply(Action::SetPlace(None));
        assert!(a.cfg.place.is_none());
    }
    #[test]
    fn fullscreen_suppresses_new_popups_not_playback_or_an_alarm() {
        let mut a = App {
            hidden_fullscreen: true,
            ..Default::default()
        };
        a.set_media(Media {
            title: "Песня".into(),
            playing: true,
            ..Default::default()
        });
        a.show_volume(0);
        a.message(NoticeKind::Wifi(true), "Сеть", "Wi-Fi", false);
        a.hidden_fullscreen = false;
        assert_eq!(a.view(), View::Media);
        a.hidden_fullscreen = true;
        a.timer.start(1., 0.);
        a.tick(1.);
        assert!(a.ringing() && a.view() == View::Notice);
    }
    #[test]
    fn open_clock_turns_into_the_player_and_back_as_tracks_appear() {
        let mut a = App::default();
        a.toggle();
        assert_eq!(a.view(), View::IdleBig);
        a.set_media(Media {
            title: "Утро".into(),
            playing: true,
            ..Default::default()
        });
        assert_eq!(a.view(), View::MediaBig);
        a.set_media(Media::default());
        assert_eq!(a.view(), View::IdleBig);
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
    fn track_toast_defers_a_single_shake_and_explicit_source_switch_can_be_paused() {
        let mut a = App::default();
        a.cfg.set(Flag::Bass, true);
        let mut song = Media {
            title: "One".into(),
            source: "First".into(),
            playing: true,
            ..Media::default()
        };
        a.set_media(song.clone());
        assert_eq!(a.view(), View::Toast);
        assert_eq!(a.shake_until, 0.);
        a.tick(5.);
        song.artist = "Duet".into();
        a.set_media(song.clone());
        assert_eq!(a.view(), View::Media);
        assert!(a.shake_until > a.now);
        a.tick(65.);
        a.switch_at = a.now;
        song.source = "Second".into();
        song.playing = false;
        a.set_media(song.clone());
        assert!(a.show_source);
        assert_eq!(a.view(), View::Toast);
        a.tick(68.3);
        assert!(a.shake_until > a.now);
        assert_eq!(a.view(), View::Media);
        a.tick(95.);
        assert_eq!(a.view(), View::Idle);
        song.title = "Two".into();
        a.set_media(song);
        assert!(!a.show_source);
    }
    #[test]
    fn saved_recording_keeps_its_length_and_never_dismisses_unrelated_controls() {
        let mut a = App::default();
        let clip = PathBuf::from("video/clip.mkv");
        a.open(Some(View::RecordSet));
        a.recording_saved(clip.clone(), 3705.25);
        assert_eq!(a.view(), View::Notice);
        assert_eq!(a.notice.title, "Запись сохранена · 1:01:45");
        assert_eq!(a.notice.detail, "clip.mkv");
        assert!(matches!(&a.notice.target,Some(NoticeTarget::Recording(p)) if p == &clip));
        a.tick(4.9);
        assert_eq!(a.view(), View::Notice);
        a.tick(5.);
        assert_eq!(a.view(), View::Idle);
        a.open(Some(View::Look));
        a.recording_saved(clip.clone(), 1.);
        assert_eq!(a.view(), View::Look);
        a.open(Some(View::RecordBig));
        a.hidden_fullscreen = true;
        a.recording_saved(clip.clone(), 1.);
        assert_eq!(a.view(), View::Idle);
        a.hidden_fullscreen = false;
        a.cfg.mode = Mode::Game;
        a.recording_saved(clip.clone(), 1.);
        assert_eq!(a.view(), View::Idle);
        a.cfg.mode = Mode::Normal;
        a.timer.start(1., a.now);
        a.tick(6.);
        a.recording_saved(clip, 7.);
        assert!(a.ringing() && a.notice.target.is_none());
        assert_eq!(a.notice.title, "Таймер");
    }
    #[test]
    fn cancelled_drop_restores_the_page_and_never_hides_a_ringing_timer() {
        let mut a = App::default();
        a.open(Some(View::Karaoke));
        a.media.title = "Song".into();
        a.karaoke_offset = 87.;
        a.dragging_files = true;
        assert_eq!(a.view(), View::Shelf);
        a.dragging_files = false;
        assert_eq!(a.view(), View::Karaoke);
        assert_eq!(a.karaoke_offset, 87.);
        a.dragging_files = true;
        a.timer.start(1., 0.);
        a.tick(1.);
        assert_eq!(a.view(), View::Notice);
    }
    #[test]
    fn volume_keys_at_the_limit_leave_the_player_open_and_do_not_change_volume() {
        let mut a = App::default();
        a.audio.master.level = 1.;
        a.audio.master.muted = true;
        assert!(!a.volume_limit(true));
        a.audio.master.muted = false;
        a.media.title = "Music".into();
        a.open(Some(View::MediaBig));
        assert!(a.volume_limit(true));
        assert_eq!(a.view(), View::MediaBig);
        assert!(a.volume_until > a.now);
        assert_eq!(a.audio.master.level, 1.);
        a.open(None);
        a.audio.master.level = 0.;
        assert!(a.volume_limit(false));
        assert_eq!(a.view(), View::Volume);
        assert_eq!(a.audio.master.level, 0.);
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
