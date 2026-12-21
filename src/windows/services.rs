//! The UI polls non-blocking receivers. Workers never borrow UI state or invoke window code.
use super::{Apartment, audio, downloads::Folder, graphics, http, media, qr, shelf, system};
use crate::{
    app::{App, NoticeKind, View},
    config::{Flag, Mode},
    lyrics::{self, Cache, Candidate, Key, Matches, Request},
    obs,
    update::{self, Stage},
    weather::{self, Forecast, Issue, Place},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Devices::Geolocation::{GeolocationAccessStatus, Geolocator},
    Foundation::{IReference, PropertyValue, TimeSpan},
    Win32::Foundation::RECT,
    core::Interface,
};

enum ImageRequest {
    File(PathBuf),
    Mixer(u32, String),
}
pub enum Output {
    Thumbnail(PathBuf, crate::ui::ShelfPicture),
    MixerIcon(u32, String, Arc<tiny_skia::Pixmap>),
    ChannelsChanged,
    Qr(Option<String>),
    Staged(PathBuf),
}
enum Reply {
    Output(Output),
    Lyrics(u64, usize, Vec<Candidate>),
    Forecast(u64, Result<Forecast, Issue>),
    Search(u64, Option<Vec<Place>>),
    Update(Stage),
    Downloaded(u64),
    Activities(Vec<crate::activity::Activity>),
    Network(system::Network),
}

struct LyricsState {
    generation: Arc<AtomicU64>,
    key: Option<Key>,
    found: Matches,
    pending: u32,
    cache: Cache,
    duration: f64,
    tasks: Vec<Sender<(u64, Key)>>,
    assumed: bool,
}
impl LyricsState {
    fn new(tx: &Sender<Reply>) -> Self {
        let generation = Arc::new(AtomicU64::new(0));
        let mut tasks = vec![];
        for rank in 0..6 {
            let (send, recv) = mpsc::channel::<(u64, Key)>();
            let tx = tx.clone();
            let generation = generation.clone();
            // One bounded-concurrency lane per provider. Rapid skips invalidate all older work.
            thread::spawn(move || {
                while let Ok((id, key)) = recv.recv() {
                    let cancelled = || generation.load(Ordering::Acquire) != id;
                    if cancelled() {
                        continue;
                    }
                    let candidates = lyrics::lookup(&key, rank, &|r| http::request(r, &cancelled));
                    if !cancelled() && tx.send(Reply::Lyrics(id, rank, candidates)).is_err() {
                        break;
                    }
                }
            });
            tasks.push(send);
        }
        Self {
            generation,
            key: None,
            found: Matches::default(),
            pending: 0,
            cache: Cache::default(),
            duration: 0.,
            tasks,
            assumed: false,
        }
    }
    fn refresh(&mut self, a: &mut App) {
        // An application name shown for an untitled session is not a song to look up.
        let active = a.cfg.on(Flag::Lyrics) && !a.media.title.trim().is_empty();
        let changed = match &self.key {
            Some(k) => {
                !active
                    || k.sources != a.cfg.sources
                    || k.title != a.media.title
                    || k.artist != a.media.artist
            }
            None => active,
        };
        if changed {
            let next = active.then(|| a.media.key(a.cfg.sources));
            let id = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
            self.pending = 0;
            self.found = Matches::default();
            self.key = next;
            self.duration = f64::NEG_INFINITY;
            a.lines.clear();
            if let Some(key) = &self.key {
                if let Some(cached) = self.cache.get(key) {
                    self.found = cached.clone();
                } else {
                    self.pending = key.sources.count_ones();
                    for (rank, queue) in self.tasks.iter().enumerate() {
                        if key.sources & (1 << rank) != 0 && queue.send((id, key.clone())).is_err()
                        {
                            self.pending = self.pending.saturating_sub(1);
                        }
                    }
                }
            }
        }
        if (self.duration - a.media.duration).abs() > 0.5 {
            self.select(a);
        }
    }
    fn select(&mut self, a: &mut App) {
        // Only a player with a real position/seek control can use an estimate.
        // A live stream with no timeline must keep its indeterminate progress.
        if self.assumed || a.media.seekable && a.media.duration < 1. {
            let estimate = lyrics::usual_length(&self.found, &a.media.title).filter(|length| {
                a.media.position <= length + 1.
                    && a.media.bar_percent.is_none_or(|p| {
                        (a.media.position * 100. - f64::from(p) * length).abs()
                            <= 1.5 * length + 150.
                    })
            });
            a.media.duration = estimate.unwrap_or_default();
            self.assumed = estimate.is_some();
        }
        self.duration = a.media.duration;
        a.lines = lyrics::choose(&self.found, self.duration, &a.media.title);
    }
    fn receive(&mut self, a: &mut App, id: u64, rank: usize, items: Vec<Candidate>) {
        if id != self.generation.load(Ordering::Acquire) {
            return;
        }
        self.found[rank] = items;
        self.pending = self.pending.saturating_sub(1);
        if self.pending == 0
            && let Some(key) = &self.key
        {
            self.cache.put(key.clone(), self.found.clone());
        }
        self.select(a);
    }
}
impl Drop for LyricsState {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
}

fn location() -> Option<Place> {
    let _apt = Apartment::mta().ok()?;
    if Geolocator::RequestAccessAsync().ok()?.join().ok()? != GeolocationAccessStatus::Allowed {
        return None;
    }
    let locator = Geolocator::new().ok()?;
    if let Ok(accuracy) =
        PropertyValue::CreateUInt32(5000).and_then(|v| v.cast::<IReference<u32>>())
    {
        let _ = locator.SetDesiredAccuracyInMeters(&accuracy);
    }
    let geo = locator
        .GetGeopositionAsyncWithAgeAndTimeout(
            TimeSpan {
                Duration: 36_000_000_000,
            },
            TimeSpan {
                Duration: 200_000_000,
            },
        )
        .ok()?
        .join()
        .ok()?;
    let p = geo.Coordinate().ok()?.Point().ok()?.Position().ok()?;
    Some(Place {
        name: "Моё местоположение".into(),
        region: String::new(),
        lat: p.Latitude,
        lon: p.Longitude,
    })
}
fn forecast(place: Option<Place>, cancelled: &dyn Fn() -> bool) -> Result<Forecast, Issue> {
    let p = place
        .or_else(location)
        .filter(Place::valid)
        .ok_or(Issue::NoLocation)?;
    let url = p.url();
    let req = Request {
        url: &url,
        referer: "",
        jwt: "",
        body: None,
    };
    http::request(req, cancelled)
        .as_ref()
        .and_then(Forecast::parse)
        .ok_or(Issue::Unavailable)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Watch {
    network: bool,
    activities: bool,
    economy: bool,
}
fn watch(rx: Receiver<Watch>, tx: Sender<Reply>) {
    let Ok(_apt) = Apartment::mta() else { return };
    let mut flags = Watch::default();
    let mut last = None;
    let mut data = Folder::default();
    let mut network_at = Instant::now();
    let mut scan_at = network_at;
    loop {
        let timeout = match (flags.activities, flags.network) {
            (true, true) => scan_at
                .min(network_at)
                .saturating_duration_since(Instant::now()),
            (true, false) => scan_at.saturating_duration_since(Instant::now()),
            (false, true) => network_at.saturating_duration_since(Instant::now()),
            (false, false) => Duration::from_secs(3600),
        };
        // A bounded kernel wait also lets a settings change stop tracking promptly.
        let timeout = if data.subscribed() {
            if data.wait(timeout.min(Duration::from_millis(250))) {
                scan_at = Instant::now();
            }
            Duration::ZERO
        } else {
            timeout
        };
        match rx.recv_timeout(timeout) {
            Ok(f) => {
                if f.activities != flags.activities || f.economy != flags.economy {
                    scan_at = Instant::now();
                }
                if f.network != flags.network {
                    network_at = Instant::now();
                }
                flags = f;
                if !flags.activities {
                    data = Folder::default();
                }
                if !flags.network {
                    last = None;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if flags.network && network_at <= Instant::now() {
            let now = system::network();
            if last.as_ref() != Some(&now) && tx.send(Reply::Network(now.clone())).is_err() {
                return;
            }
            last = Some(now);
            network_at = Instant::now() + Duration::from_secs(3);
        }
        if flags.activities && scan_at <= Instant::now() {
            let mut tasks = system::operations();
            tasks.extend(data.read());
            let ms = if flags.economy {
                4500
            } else if tasks.is_empty() {
                1800
            } else {
                800
            };
            scan_at = Instant::now() + Duration::from_millis(ms);
            if tx.send(Reply::Activities(tasks)).is_err() {
                break;
            }
        }
    }
}

fn network_notice(a: &mut App, was: &system::Network, next: &system::Network) {
    use system::Link;
    if was.vpn != next.vpn {
        if let Some(name) = next.vpn.iter().find(|n| !was.vpn.contains(n)) {
            a.message(NoticeKind::Vpn(true), "VPN включён", name, false);
        } else if let Some(name) = was.vpn.iter().find(|n| !next.vpn.contains(n)) {
            a.message(NoticeKind::Vpn(false), "VPN отключён", name, false);
        }
        return;
    }
    let (title, icon) = match next.link {
        Link::Disconnected => {
            a.message(
                NoticeKind::Offline,
                "Нет сети",
                "Подключение потеряно",
                false,
            );
            return;
        }
        Link::Wired => ("Ethernet", NoticeKind::Wired(next.online)),
        Link::Mobile => (
            if next.name.is_empty() {
                "Мобильная сеть"
            } else {
                &next.name[..]
            },
            NoticeKind::Mobile(next.online),
        ),
        Link::Wifi => (
            if next.name.is_empty() {
                "Wi-Fi"
            } else {
                &next.name[..]
            },
            NoticeKind::Wifi(next.online),
        ),
    };
    if next.online {
        a.message(
            icon,
            title,
            if next.link == Link::Wifi {
                "Wi-Fi подключён"
            } else {
                "Сеть подключена"
            },
            false,
        );
    } else {
        a.message(icon, title, "Без доступа к интернету", false);
    }
}

// Even A → B → A must reject a late battery reading from the first connection.
#[derive(Default)]
struct DeviceAlerts {
    generation: u64,
    announce: bool,
    charge: Option<u8>,
}
impl DeviceAlerts {
    fn switched(&mut self, a: &mut App, generation: u64, connected: bool) {
        if a.view() == View::Headset
            || (a.view() == View::Notice
                && matches!(a.notice.kind, NoticeKind::Headphones | NoticeKind::Speaker))
        {
            a.transient = None;
        }
        a.headset = None;
        self.charge = None;
        self.announce = self.generation != 0 && connected;
        self.generation = generation;
    }
    fn reading(&mut self, a: &mut App, reading: audio::DeviceReading) -> bool {
        let d = &reading.device;
        if reading.generation != self.generation {
            return false;
        }
        let announce = std::mem::take(&mut self.announce);
        if let Some(headset) = &reading.battery {
            let passed = self.charge.is_some_and(|was| {
                [20, 10]
                    .into_iter()
                    .any(|mark| was > mark && headset.charge <= mark)
            });
            self.charge = Some(headset.charge);
            if announce || passed {
                a.flash(View::Headset, 3.6, false);
            }
        } else {
            if a.view() == View::Headset {
                a.transient = None;
            }
            if announce {
                let kind = if d.is_headphones() {
                    NoticeKind::Headphones
                } else {
                    NoticeKind::Speaker
                };
                let title = if d.kind.is_empty() {
                    "Аудиоустройство"
                } else {
                    &d.kind
                };
                let name = if d.model_name.is_empty() {
                    &d.name
                } else {
                    &d.model_name
                };
                a.message(kind, title, name, false);
            }
        }
        let changed = announce || a.headset != reading.battery;
        a.headset = reading.battery;
        changed
    }
}
pub struct Services {
    send: Sender<Reply>,
    recv: Receiver<Reply>,
    media: Receiver<media::Update>,
    audio: Receiver<audio::Event>,
    spectrum: Receiver<crate::spectrum::Signal>,
    obs: Receiver<obs::Event>,
    pub player: media::Player,
    pub mixer: Sender<audio::Command>,
    pub recorder: Sender<obs::Command>,
    lyrics: LyricsState,
    watch: Sender<Watch>,
    watching: Watch,
    network: Option<system::Network>,
    listen: audio::Listen,
    alerts: DeviceAlerts,
    weather_id: Arc<AtomicU64>,
    weather_at: f64,
    weather_place: Option<Place>,
    weather_enabled: bool,
    weather_ok: f64,
    search_id: Arc<AtomicU64>,
    last_search: String,
    search_at: f64,
    checked_at: f64,
    images: Sender<ImageRequest>,
    mixer_icons: std::collections::HashMap<u32, String>,
}
impl Services {
    pub fn start(start: Instant) -> Self {
        let (send, recv) = mpsc::channel();
        let (player, media) = media::Player::start(start);
        let (mixer, rx) = mpsc::channel();
        let (tx, audio) = mpsc::channel();
        let (eq, spectrum) = mpsc::sync_channel(2);
        let (dt, dr) = mpsc::channel();
        let device_tx = tx.clone();
        thread::spawn(move || audio::worker(rx, tx, eq, dt));
        thread::spawn(move || audio::headset_worker(dr, device_tx));
        let (recorder, rx) = mpsc::channel();
        let (tx, obs) = mpsc::channel();
        thread::spawn(move || obs::worker(system::obs_running, rx, tx));
        let lyrics = LyricsState::new(&send);
        let (watch_tx, rx) = mpsc::channel();
        let tx = send.clone();
        thread::spawn(move || watch(rx, tx));
        let (images, rx) = mpsc::channel();
        let tx = send.clone();
        thread::spawn(move || {
            let Ok(_apt) = Apartment::mta() else { return };
            for request in rx {
                let result = match request {
                    ImageRequest::File(file) => {
                        shelf::thumbnail(&file).map(|img| Output::Thumbnail(file, img))
                    }
                    ImageRequest::Mixer(id, name) => shelf::channel_icon(id, &name)
                        .map(|img| Output::MixerIcon(id, name, Arc::new(img))),
                };
                if let Some(image) = result
                    && tx.send(Reply::Output(image)).is_err()
                {
                    return;
                }
            }
        });
        Self {
            send,
            recv,
            media,
            audio,
            spectrum,
            obs,
            player,
            mixer,
            recorder,
            lyrics,
            watch: watch_tx,
            watching: Watch::default(),
            network: None,
            listen: audio::Listen::Off,
            alerts: DeviceAlerts::default(),
            weather_id: Arc::new(AtomicU64::new(0)),
            weather_at: 0.,
            weather_place: None,
            weather_enabled: false,
            weather_ok: 0.,
            search_id: Arc::new(AtomicU64::new(0)),
            last_search: String::new(),
            search_at: f64::INFINITY,
            checked_at: f64::NEG_INFINITY,
            images,
            mixer_icons: Default::default(),
        }
    }
    pub fn search_matches(&self, a: &App) -> bool {
        self.last_search == a.search.needle()
    }
    pub fn weather(&mut self, a: &mut App) {
        if !a.cfg.on(Flag::Weather) || self.weather_at == f64::INFINITY {
            return;
        }
        let generation = self.weather_id.clone();
        let id = generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.weather_at = f64::INFINITY;
        a.weather_issue = None;
        let place = a.cfg.place.clone();
        let tx = self.send.clone();
        thread::spawn(move || {
            let cancelled = || generation.load(Ordering::Acquire) != id;
            if cancelled() {
                return;
            }
            let result = forecast(place, &cancelled);
            if !cancelled() {
                let _ = tx.send(Reply::Forecast(id, result));
            }
        });
    }
    pub fn check(&mut self, a: &mut App, force: bool) {
        if matches!(a.update, Stage::Checking | Stage::Downloading(..))
            || (!force && !matches!(a.update, Stage::Failed(_)) && a.now - self.checked_at < 1800.)
        {
            return;
        }
        a.update = Stage::Checking;
        let tx = self.send.clone();
        thread::spawn(move || {
            let req = Request {
                url: &update::latest(),
                referer: "",
                jwt: "",
                body: None,
            };
            let stage = match http::fetch(req, 2 * 1024 * 1024, |_| true) {
                Ok(bytes) => serde_json::from_slice(&bytes)
                    .ok()
                    .as_ref()
                    .map(update::parse)
                    .unwrap_or_else(|| Stage::Failed("Некорректный ответ GitHub".into())),
                Err(e) if e == "HTTP 404" => Stage::Current,
                Err(_) => Stage::Failed("Не удалось связаться с GitHub".into()),
            };
            let _ = tx.send(Reply::Update(stage));
        });
    }
    pub fn install(&self, a: &mut App) {
        let Some(release) = a.update.start_download() else {
            return;
        };
        let tx = self.send.clone();
        thread::spawn(move || {
            let req = Request {
                url: &release.url,
                referer: "",
                jwt: "",
                body: None,
            };
            let mut last = 0;
            let bytes = http::fetch(req, release.info.size as usize, |n| {
                let percent = release.info.percent(n);
                if percent != last {
                    last = percent;
                    tx.send(Reply::Downloaded(n)).is_ok()
                } else {
                    true
                }
            });
            let staged = bytes.and_then(|b| {
                std::env::current_exe()
                    .and_then(|exe| release.stage(&exe, &b))
                    .map_err(|e| e.to_string())
            });
            let _ = tx.send(match staged {
                Ok(file) => Reply::Output(Output::Staged(file)),
                Err(_) => Reply::Update(Stage::Failed(
                    "Загрузка или проверка файла не удалась".into(),
                )),
            });
        });
    }
    pub fn scan(&self, region: RECT) {
        let tx = self.send.clone();
        thread::spawn(move || {
            // The selection and the island have both been hidden before this frame.
            unsafe {
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            }
            let result = graphics::screenshot(region).ok().and_then(qr::decode);
            let _ = tx.send(Reply::Output(Output::Qr(result)));
        });
    }
    fn sync(&mut self, a: &mut App, visible: bool) {
        let watch = Watch {
            activities: a.show_activities(),
            economy: a.cfg.mode == Mode::Economy,
            network: a.cfg.on(Flag::Network),
        };
        if watch != self.watching {
            if !watch.network {
                self.network = None;
            }
            if !watch.activities {
                a.activities.clear();
            }
            let _ = self.watch.send(watch);
            self.watching = watch;
        }
        let listen = if !visible || !a.media.playing || !a.eq_visible() {
            audio::Listen::Off
        } else if a.cfg.mode == Mode::Economy {
            audio::Listen::Peak
        } else {
            audio::Listen::Spectrum
        };
        if listen != self.listen {
            self.listen = listen;
            let _ = self.mixer.send(audio::Command::Listen(listen));
            a.signal = Default::default();
        }
        let enabled = a.cfg.on(Flag::Weather);
        if enabled != self.weather_enabled || self.weather_place != a.cfg.place {
            self.weather_enabled = enabled;
            self.weather_place = a.cfg.place.clone();
            self.weather_at = 0.;
            a.forecast = None;
            a.weather_issue = None;
            self.weather_id.fetch_add(1, Ordering::AcqRel);
        }
        if enabled && self.weather_at <= a.now {
            self.weather(a);
        }
        let needle = if a.view() == View::Place {
            a.search.needle()
        } else {
            ""
        };
        if self.last_search != needle {
            self.last_search = needle.into();
            self.search_id.fetch_add(1, Ordering::AcqRel);
            a.results.clear();
            if !needle.is_empty() {
                self.search_at = a.now + 0.35;
                a.search_info = "Поиск…".into();
            } else {
                self.search_at = f64::INFINITY;
                a.search_info.clear();
            }
        }
        if self.search_at <= a.now {
            self.search_at = f64::INFINITY;
            let token = self.search_id.clone();
            let id = token.load(Ordering::Acquire);
            let url = weather::search_url(needle);
            let tx = self.send.clone();
            thread::spawn(move || {
                let req = Request {
                    url: &url,
                    referer: "",
                    jwt: "",
                    body: None,
                };
                let data = http::request(req, &|| token.load(Ordering::Acquire) != id);
                let _ = tx.send(Reply::Search(id, data.as_ref().map(weather::places)));
            });
        }
        if a.view() == View::Mixer {
            for ch in a
                .audio
                .apps
                .iter()
                .skip(a.scroll)
                .take(crate::app::MIXER_ROWS)
            {
                if ch.id != crate::app::SYSTEM_SOUNDS
                    && ch.id != std::process::id()
                    && self.mixer_icons.get(&ch.id) != Some(&ch.label)
                {
                    self.mixer_icons.insert(ch.id, ch.label.clone());
                    let _ = self
                        .images
                        .send(ImageRequest::Mixer(ch.id, ch.label.clone()));
                }
            }
        }
    }
    pub fn request_thumbnail(&self, path: &std::path::Path) {
        let _ = self.images.send(ImageRequest::File(path.to_owned()));
    }
    pub fn poll(&mut self, a: &mut App, visible: bool) -> (bool, Vec<Output>) {
        self.sync(a, visible);
        let mut dirty = false;
        let mut output = vec![];
        for media::Update { track: m, switched } in self.media.try_iter() {
            if switched != 0 {
                a.switch_at = a.now;
                a.skip_at = a.now;
                a.direction = switched;
            }
            if m.source != a.media.source {
                let _ = self.mixer.send(audio::Command::Source(m.source.clone()));
                self.lyrics.duration = f64::NEG_INFINITY;
            }
            if m.seekable != a.media.seekable
                || m.bar_percent != a.media.bar_percent && m.duration < 1.
            {
                self.lyrics.duration = f64::NEG_INFINITY;
            }
            self.lyrics.assumed = false;
            dirty = true;
            a.set_media(m);
        }
        self.lyrics.refresh(a);
        for event in self.audio.try_iter() {
            let (next, generation) = match event {
                audio::Event::State(state, generation) => (state, generation),
                audio::Event::Device(reading) => {
                    dirty |= self.alerts.reading(a, reading);
                    continue;
                }
            };
            if generation != self.alerts.generation {
                self.alerts
                    .switched(a, generation, !next.device_id.is_empty());
            } else if (next.master.level - a.audio.master.level).abs() >= 0.004
                || next.master.muted != a.audio.master.muted
            {
                a.show_volume(0);
            }
            let known = self.mixer_icons.len();
            self.mixer_icons
                .retain(|id, name| next.channel(*id).is_some_and(|ch| ch.label == *name));
            if known != self.mixer_icons.len() {
                output.push(Output::ChannelsChanged);
            }
            if a.view() == View::Mixer {
                a.scroll = a
                    .scroll
                    .min(next.apps.len().saturating_sub(crate::app::MIXER_ROWS));
            }
            a.audio = next;
            dirty = true;
        }
        if let Some(values) = self.spectrum.try_iter().last()
            && self.listen != audio::Listen::Off
        {
            a.signal = values;
            dirty = true;
        }
        for event in self.obs.try_iter() {
            match event {
                obs::Event::Changed(status) => {
                    a.obs = status;
                    a.obs_stamp = a.now;
                }
                obs::Event::Saved { path, seconds } => a.recording_saved(path, seconds),
                obs::Event::Error(s) => a.message(NoticeKind::RecordError, "Запись OBS", &s, true),
            }
            dirty = true;
        }
        for reply in self.recv.try_iter() {
            dirty = true;
            match reply {
                Reply::Output(event) => output.push(event),
                Reply::Lyrics(id, rank, data) => self.lyrics.receive(a, id, rank, data),
                Reply::Update(stage) => {
                    if matches!(stage, Stage::Current | Stage::Available(_)) {
                        self.checked_at = a.now;
                    }
                    if a.view() == View::Update {
                        a.scroll = 0;
                    }
                    a.update = stage;
                }
                Reply::Downloaded(n) => {
                    if let Stage::Downloading(done, _) = &mut a.update {
                        *done = n;
                    }
                }
                Reply::Forecast(id, result) if id == self.weather_id.load(Ordering::Acquire) => {
                    match result {
                        Ok(data) => {
                            a.forecast = Some(data);
                            a.weather_issue = None;
                            self.weather_ok = a.now;
                            self.weather_at = a.now + 900.;
                        }
                        Err(s) => {
                            if a.now - self.weather_ok > 7200. {
                                a.forecast = None;
                            }
                            a.weather_issue = Some(s);
                            self.weather_at = a.now + 60.;
                        }
                    }
                }
                Reply::Search(id, results) if id == self.search_id.load(Ordering::Acquire) => {
                    a.search_info = if results.is_some() {
                        "Ничего не найдено"
                    } else {
                        "Ошибка соединения"
                    }
                    .into();
                    a.results = results.unwrap_or_default();
                }
                Reply::Activities(data) if self.watching.activities => {
                    if a.view() == View::Activities {
                        a.scroll = a
                            .scroll
                            .min(data.len().saturating_sub(crate::app::ACTIVITY_ROWS));
                    }
                    a.activities = data;
                }
                Reply::Network(next) if self.watching.network => {
                    if let Some(was) = &self.network {
                        network_notice(a, was, &next);
                    }
                    self.network = Some(next);
                }
                _ => {}
            }
        }
        a.lyrics_pending = self.lyrics.pending != 0;
        (dirty, output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn switching_same_named_outputs_ignores_stale_charge_and_warns_only_at_crossings() {
        use crate::app::{Gadget, Headset};
        let mut a = App::default();
        let mut alerts = DeviceAlerts::default();
        let report = |generation, id: &str, charge: Option<u8>| audio::DeviceReading {
            generation,
            device: Arc::new(audio::Device {
                id: id.into(),
                name: "Studio".into(),
                kind: "Наушники".into(),
                form_factor: Some(3),
                ..Default::default()
            }),
            battery: charge.map(|charge| Headset {
                name: "Studio".into(),
                kind: Gadget::Headphones,
                charge,
            }),
        };
        alerts.switched(&mut a, 1, true);
        alerts.reading(&mut a, report(1, "a", Some(80)));
        assert_eq!(a.view(), View::Idle);
        alerts.switched(&mut a, 2, true);
        alerts.reading(&mut a, report(1, "a", Some(8)));
        assert!(a.headset.is_none() && a.view() == View::Idle);
        alerts.reading(&mut a, report(2, "b", None));
        assert_eq!(a.notice.kind, NoticeKind::Headphones);
        assert_eq!(a.notice.detail, "Studio");
        alerts.switched(&mut a, 3, true);
        alerts.reading(&mut a, report(1, "a", Some(8)));
        assert!(a.headset.is_none() && a.view() == View::Idle);
        alerts.reading(&mut a, report(3, "a", Some(21)));
        assert_eq!(a.view(), View::Headset);
        a.tick(4.);
        for (at, level) in [(4., 20), (8., 10)] {
            alerts.reading(&mut a, report(3, "a", None));
            alerts.reading(&mut a, report(3, "a", Some(level)));
            assert_eq!(a.view(), View::Headset);
            a.tick(at + 4.);
            alerts.reading(&mut a, report(3, "a", Some(level - 1)));
            assert_eq!(a.view(), View::Idle);
        }
    }
    #[test]
    fn wifi_to_ethernet_handoff_is_not_a_disconnect_and_vpn_changes_take_priority() {
        use system::{Link, Network};
        let mut a = App::default();
        let wifi = Network {
            link: Link::Wifi,
            name: "Home".into(),
            online: true,
            ..Default::default()
        };
        let mut wired = Network {
            link: Link::Wired,
            online: true,
            ..Default::default()
        };
        network_notice(&mut a, &wifi, &wired);
        assert_eq!(a.notice.title, "Ethernet");
        assert_eq!(a.notice.detail, "Сеть подключена");
        wired.online = false;
        network_notice(&mut a, &wifi, &wired);
        assert_eq!(a.notice.detail, "Без доступа к интернету");
        assert_eq!(a.notice.kind, NoticeKind::Wired(false));
        wired.vpn.push("Tunnel".into());
        network_notice(&mut a, &wifi, &wired);
        assert_eq!(a.notice.title, "VPN включён");
        network_notice(&mut a, &wired, &wifi);
        assert_eq!(a.notice.title, "VPN отключён");
        network_notice(&mut a, &wifi, &Network::default());
        assert_eq!(a.notice.title, "Нет сети");
    }
    #[test]
    fn stale_lyrics_are_discarded_and_cached_tracks_do_not_repeat_http() {
        // Use an isolated queue in place of the background network thread.
        let (send, rx) = mpsc::channel();
        let mut state = LyricsState {
            generation: Arc::new(AtomicU64::new(0)),
            key: None,
            found: Matches::default(),
            pending: 0,
            cache: Cache::default(),
            duration: 0.,
            tasks: vec![send],
            assumed: false,
        };
        let mut a = App::default();
        a.cfg.sources = 1;
        a.media.title = "old".into();
        a.media.duration = 120.;
        state.refresh(&mut a);
        let (first, old_key) = rx.try_recv().unwrap();
        a.media.title = "new".into();
        state.refresh(&mut a);
        let (second, new_key) = rx.try_recv().unwrap();
        assert_ne!(first, second);
        let response = |key: &Key| {
            lyrics::lookup(key, 0, &|_| {
                Some(json!([{
                    "duration":120,"syncedLyrics":format!("[00:02]{}",key.title)
                }]))
            })
        };
        state.receive(&mut a, first, 0, response(&old_key));
        assert!(a.lines.is_empty());
        assert_eq!(state.pending, 1);
        state.receive(&mut a, second, 0, response(&new_key));
        assert_eq!(a.lines[0].text, "new");
        assert_eq!(state.pending, 0);

        a.cfg.set(Flag::Lyrics, false);
        state.refresh(&mut a);
        assert!(a.lines.is_empty());
        state.receive(&mut a, second, 0, response(&new_key));
        assert!(a.lines.is_empty());

        a.cfg.set(Flag::Lyrics, true);
        a.media.duration = 0.;
        state.refresh(&mut a);
        assert!(a.lines.is_empty(), "unseekable live source");
        a.media.seekable = true;
        state.select(&mut a);
        assert_eq!(a.media.duration, 120.);
        assert_eq!(a.lines[0].text, "new");
        assert!(rx.try_recv().is_err());
        a.media.position = 30.;
        a.media.bar_percent = Some(75);
        state.select(&mut a);
        assert_eq!(
            a.media.duration, 0.,
            "the estimated duration contradicts the player"
        );
        assert_eq!(a.media.progress(a.now), 0.75);
        a.media.bar_percent = Some(25);
        state.select(&mut a);
        assert_eq!(a.media.duration, 120.);
        a.cfg.set(Flag::Lyrics, false);
        state.refresh(&mut a);
        assert_eq!(a.media.duration, 0.);
        a.cfg.set(Flag::Lyrics, true);
        a.media.title.clear();
        a.media.live_without_timeline = true;
        a.media.source_name = "Telegram".into();
        state.refresh(&mut a);
        assert!(a.media.available() && rx.try_recv().is_err());
    }
}
