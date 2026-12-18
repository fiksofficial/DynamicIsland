//! The UI polls non-blocking receivers. Workers never borrow UI state or invoke window code.
use super::{Apartment, audio, graphics, http, media, qr, shelf, system};
use crate::{
    activity::Downloads,
    app::{App, Audio, Headset, Media, Transport, View},
    config::{Flag, Mode},
    lyrics::{self, Cache, Candidate, Key, Matches, Request},
    obs,
    update::{self, Stage},
    weather::{self, Forecast, Place},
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

pub enum Output {
    Thumbnail(PathBuf, Arc<tiny_skia::Pixmap>),
    Qr(Option<String>),
    Staged(PathBuf),
}
enum Reply {
    Output(Output),
    Lyrics(u64, usize, Vec<Candidate>),
    Forecast(u64, Result<Forecast, &'static str>),
    Search(u64, Option<Vec<Place>>),
    Update(Stage),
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
        let active = a.cfg.on(Flag::Lyrics) && a.media.available();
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
            let estimate = lyrics::usual_length(&self.found, &a.media.title)
                .filter(|length| a.media.position <= length + 1.);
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
fn forecast(place: Option<Place>, cancelled: &dyn Fn() -> bool) -> Result<Forecast, &'static str> {
    if cancelled() {
        return Err("Отменено");
    }
    let Some(p) = place.or_else(location).filter(Place::valid) else {
        return Err("Выберите город или разрешите геолокацию");
    };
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
        .ok_or("Не удалось получить прогноз")
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Watch {
    network: bool,
    activities: bool,
}
fn watch(rx: Receiver<Watch>, tx: Sender<Reply>) {
    let Ok(_apt) = Apartment::mta() else { return };
    let mut flags = Watch::default();
    let mut last = None;
    let mut data = Downloads::default();
    let mut network_at = Instant::now();
    loop {
        let timeout = Duration::from_millis(if flags.activities { 1200 } else { 3000 });
        match rx.recv_timeout(timeout) {
            Ok(f) => {
                flags = f;
                if !flags.activities {
                    data = Downloads::default();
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
        if flags.activities
            && tx
                .send(Reply::Activities(system::activities(&mut data)))
                .is_err()
        {
            break;
        }
    }
}

pub struct Services {
    send: Sender<Reply>,
    recv: Receiver<Reply>,
    media: Receiver<Media>,
    audio: Receiver<Audio>,
    spectrum: Receiver<[f32; 8]>,
    obs: Receiver<obs::Event>,
    devices: Receiver<Option<Headset>>,
    pub player: Sender<Transport>,
    pub mixer: Sender<audio::Command>,
    pub recorder: Sender<obs::Command>,
    lyrics: LyricsState,
    watch: Sender<Watch>,
    watching: Watch,
    network: Option<system::Network>,
    spectrum_on: bool,
    first_audio: bool,
    first_device: bool,
    weather_id: Arc<AtomicU64>,
    weather_at: f64,
    weather_place: Option<Place>,
    weather_enabled: bool,
    weather_ok: f64,
    search_id: Arc<AtomicU64>,
    last_search: String,
    search_at: f64,
    checked_at: f64,
    thumbs: Sender<PathBuf>,
    known: Vec<PathBuf>,
}
impl Services {
    pub fn start(start: Instant) -> Self {
        let (send, recv) = mpsc::channel();
        let (player, rx) = mpsc::channel();
        let (tx, media) = mpsc::channel();
        thread::spawn(move || media::worker(start, rx, tx));
        let (mixer, rx) = mpsc::channel();
        let (tx, audio) = mpsc::channel();
        let (eq, spectrum) = mpsc::sync_channel(2);
        let (dt, dr) = mpsc::channel();
        thread::spawn(move || audio::worker(rx, tx, eq, dt));
        let (tx, devices) = mpsc::channel();
        thread::spawn(move || audio::headset_worker(dr, tx));
        let (recorder, rx) = mpsc::channel();
        let (tx, obs) = mpsc::channel();
        thread::spawn(move || obs::worker(system::obs_running, rx, tx));
        let lyrics = LyricsState::new(&send);
        let (watch_tx, rx) = mpsc::channel();
        let tx = send.clone();
        thread::spawn(move || watch(rx, tx));
        let (thumbs, rx) = mpsc::channel::<PathBuf>();
        let tx = send.clone();
        thread::spawn(move || {
            let Ok(_apt) = Apartment::mta() else { return };
            for file in rx {
                if let Some(img) = shelf::thumbnail(&file)
                    && tx
                        .send(Reply::Output(Output::Thumbnail(file, Arc::new(img))))
                        .is_err()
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
            devices,
            player,
            mixer,
            recorder,
            lyrics,
            watch: watch_tx,
            watching: Watch::default(),
            network: None,
            spectrum_on: false,
            first_audio: true,
            first_device: true,
            weather_id: Arc::new(AtomicU64::new(0)),
            weather_at: 0.,
            weather_place: None,
            weather_enabled: false,
            weather_ok: 0.,
            search_id: Arc::new(AtomicU64::new(0)),
            last_search: String::new(),
            search_at: f64::INFINITY,
            checked_at: f64::NEG_INFINITY,
            thumbs,
            known: vec![],
        }
    }
    pub fn weather(&mut self, a: &mut App) {
        if !a.cfg.on(Flag::Weather) || self.weather_at == f64::INFINITY {
            return;
        }
        let generation = self.weather_id.clone();
        let id = generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.weather_at = f64::INFINITY;
        a.weather_info = "Уточняем погоду…".into();
        let place = a.cfg.place.clone();
        let tx = self.send.clone();
        thread::spawn(move || {
            let cancelled = || generation.load(Ordering::Acquire) != id;
            let result = forecast(place, &cancelled);
            if !cancelled() {
                let _ = tx.send(Reply::Forecast(id, result));
            }
        });
    }
    pub fn check(&mut self, a: &mut App, force: bool) {
        if matches!(a.update, Stage::Checking | Stage::Downloading(..))
            || (!force && a.now - self.checked_at < 1800.)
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
        let Stage::Available(release) = a.update.clone() else {
            return;
        };
        a.update = Stage::Downloading(0, release.size);
        let tx = self.send.clone();
        thread::spawn(move || {
            let req = Request {
                url: &release.url,
                referer: "",
                jwt: "",
                body: None,
            };
            let mut last = 0;
            let bytes = http::fetch(req, release.size as usize, |n| {
                if n >= last + 262144 {
                    last = n;
                    tx.send(Reply::Update(Stage::Downloading(n, release.size)))
                        .is_ok()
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
    pub fn scan(&self, regions: Vec<RECT>) {
        let tx = self.send.clone();
        thread::spawn(move || {
            let result = regions
                .into_iter()
                .find_map(|region| graphics::screenshot(region).ok().and_then(qr::decode));
            let _ = tx.send(Reply::Output(Output::Qr(result)));
        });
    }
    fn sync(&mut self, a: &mut App, visible: bool) {
        let watch = Watch {
            activities: a.show_activities(),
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
        let capture = visible
            && a.media.playing
            && matches!(a.view(), View::Media | View::MediaBig | View::Toast)
            && a.cfg.mode == Mode::Normal;
        if capture != self.spectrum_on {
            self.spectrum_on = capture;
            let _ = self.mixer.send(audio::Command::Spectrum(capture));
            if !capture {
                a.levels = [0.; 8];
            }
        }
        let enabled = a.cfg.on(Flag::Weather);
        if enabled != self.weather_enabled || self.weather_place != a.cfg.place {
            self.weather_enabled = enabled;
            self.weather_place = a.cfg.place.clone();
            self.weather_at = 0.;
            a.forecast = None;
            self.weather_id.fetch_add(1, Ordering::AcqRel);
        }
        if enabled
            && (self.weather_at <= a.now || a.forecast.is_none() && a.weather_info.is_empty())
        {
            self.weather(a);
        }
        let needle = if a.view() == View::Place {
            a.search.trim()
        } else {
            ""
        };
        if self.last_search != needle {
            self.last_search = needle.into();
            self.search_id.fetch_add(1, Ordering::AcqRel);
            a.results.clear();
            if needle.chars().count() >= 2 {
                self.search_at = a.now + 0.36;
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
        if a.view() == View::Shelf {
            // Request only visible items and their immediate neighbours. The renderer
            // evicts its thumbnail cache in batches of 100.
            for p in a.cfg.shelf.iter().skip(a.scroll.saturating_sub(2)).take(9) {
                if !self.known.contains(p) {
                    if self.known.len() >= 100 {
                        self.known.clear();
                    }
                    if self.thumbs.send(p.clone()).is_ok() {
                        self.known.push(p.clone());
                    }
                }
            }
        }
    }
    pub fn poll(&mut self, a: &mut App, visible: bool) -> (bool, Vec<Output>) {
        self.sync(a, visible);
        let mut dirty = false;
        let mut output = vec![];
        for m in self.media.try_iter() {
            if m.source != a.media.source {
                let _ = self.mixer.send(audio::Command::Source(m.source.clone()));
                self.lyrics.duration = f64::NEG_INFINITY;
                dirty = true;
            }
            self.lyrics.assumed = false;
            dirty |= m.title != a.media.title
                || m.playing != a.media.playing
                || m.artist != a.media.artist
                || (a.position() - m.at(a.now)).abs() > 0.2
                || a.media.cover.is_some() != m.cover.is_some();
            a.set_media(m);
        }
        self.lyrics.refresh(a);
        for next in self.audio.try_iter() {
            if !self.first_audio {
                if next.device != a.audio.device && !next.device.is_empty() {
                    a.message('\u{e995}', "Устройство вывода", &next.device, false);
                } else if (next.master.level - a.audio.master.level).abs() > 0.004
                    || next.master.muted != a.audio.master.muted
                {
                    a.flash(View::Volume, 1.6, false);
                    if a.view() == View::MediaBig {
                        a.volume_id = 0;
                        a.volume_until = a.now + 1.8;
                    }
                }
            }
            a.audio = next;
            self.first_audio = false;
            dirty = true;
        }
        if let Some(values) = self.spectrum.try_iter().last()
            && self.spectrum_on
        {
            a.levels = values;
            dirty = true;
        }
        for next in self.devices.try_iter() {
            let changed = next.as_ref().is_some_and(|d| {
                a.headset.as_ref().is_none_or(|old| {
                    old.name != d.name
                        || (d.charge <= 20 && old.charge > 20)
                        || (d.charge <= 10 && old.charge > 10)
                })
            });
            if changed && !self.first_device {
                a.flash(View::Headset, 4.5, false);
            }
            self.first_device = false;
            a.headset = next;
            dirty = true;
        }
        for event in self.obs.try_iter() {
            match event {
                obs::Event::Changed(status) => {
                    a.obs = status;
                    a.obs_stamp = a.now;
                }
                obs::Event::Saved(path) => {
                    a.message(
                        '\u{e73e}',
                        "Запись сохранена",
                        &path.file_name().unwrap_or_default().to_string_lossy(),
                        true,
                    );
                    if !a.ringing() {
                        a.notice.folder = Some(path);
                    }
                }
                obs::Event::Error(s) => a.message('\u{e7c8}', "Запись OBS", &s, true),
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
                    a.update = stage;
                }
                Reply::Forecast(id, result) if id == self.weather_id.load(Ordering::Acquire) => {
                    match result {
                        Ok(data) => {
                            a.forecast = Some(data);
                            a.weather_info.clear();
                            self.weather_ok = a.now;
                            self.weather_at = a.now + 900.;
                        }
                        Err(s) => {
                            if a.now - self.weather_ok > 7200. {
                                a.forecast = None;
                            }
                            a.weather_info = s.into();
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
                Reply::Activities(data) if self.watching.activities => a.activities = data,
                Reply::Network(next) if self.watching.network => {
                    if let Some(was) = &self.network {
                        if was.vpn != next.vpn {
                            if let Some(name) = next.vpn.iter().find(|n| !was.vpn.contains(n)) {
                                a.message('\u{e72e}', "VPN подключён", name, false);
                            } else if let Some(name) =
                                was.vpn.iter().find(|n| !next.vpn.contains(n))
                            {
                                a.message('\u{e72e}', "VPN отключён", name, false);
                            }
                        } else if next.wifi && (next.name != was.name || !was.wifi) {
                            a.message('\u{e701}', "Подключено к Wi-Fi", &next.name, false);
                        } else if !next.wifi && was.wifi {
                            a.message('\u{e701}', "Wi-Fi отключён", &was.name, false);
                        } else if next.online != was.online {
                            a.message(
                                '\u{e774}',
                                if next.online {
                                    "Снова в сети"
                                } else {
                                    "Нет интернета"
                                },
                                &next.name,
                                false,
                            );
                        }
                    }
                    self.network = Some(next);
                }
                _ => {}
            }
        }
        (dirty, output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        a.cfg.set(Flag::Lyrics, false);
        state.refresh(&mut a);
        assert_eq!(a.media.duration, 0.);
    }
}
