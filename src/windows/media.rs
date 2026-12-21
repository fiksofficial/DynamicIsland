//! Global System Media Transport Controls. All COM objects are owned by one MTA worker.
use super::system;
use crate::app::{Media, Transport};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tiny_skia::Pixmap;
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
    },
    Storage::Streams::DataReader,
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        Graphics::Gdi::ScreenToClient,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Variant::VARIANT,
        },
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::{Result, RuntimeType},
};

fn source(session: &Session) -> String {
    session
        .SourceAppUserModelId()
        .unwrap_or_default()
        .to_string_lossy()
}
fn active(session: &Session) -> bool {
    session
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .ok()
        == Some(Playback::Playing)
}

fn selection(
    manager: &Manager,
    current: Option<&Session>,
    previous: Option<&Session>,
    pin: &mut Option<Session>,
    step: i32,
) -> Option<Session> {
    let sessions = manager.GetSessions().ok()?;
    let list: Vec<_> = sessions.into_iter().collect();
    if list.is_empty() {
        *pin = None;
        return None;
    }
    let locate = |p: &Session| {
        list.iter().position(|s| s == p).or_else(|| {
            let id = source(p);
            list.iter().position(|s| !id.is_empty() && source(s) == id)
        })
    };
    let pinned = pin.as_ref().and_then(locate);
    let chosen = if step != 0 && list.len() > 1 {
        // Cycle from the session shown to the user, even if Windows has already
        // nominated a different default. A disappeared source starts at the edge.
        previous.and_then(locate).map_or_else(
            || if step > 0 { 0 } else { list.len() - 1 },
            |i| (i as i32 + step).rem_euclid(list.len() as i32) as usize,
        )
    } else {
        pinned
            .or_else(|| current.filter(|s| active(s)).and_then(locate))
            .or_else(|| list.iter().position(active))
            .or_else(|| current.and_then(locate))
            .unwrap_or(0)
    };
    let selected = list[chosen].clone();
    if (step != 0 && list.len() > 1) || pinned.is_some() {
        *pin = Some(selected.clone());
    } else {
        *pin = None;
    }
    Some(selected)
}

fn read_cover(p: &Properties) -> Option<(Arc<Pixmap>, u32)> {
    let stream = p.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let bytes = stream.Size().ok()?;
    if !(1..=12 * 1024 * 1024).contains(&bytes) {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let n = reader.LoadAsync(bytes as u32).ok()?.join().ok()?;
    let mut buf = vec![0; n as usize];
    reader.ReadBytes(&mut buf).ok()?;
    let _ = reader.Close();
    let _ = stream.Close();
    decode_art(&buf)
}
pub fn decode_art(buf: &[u8]) -> Option<(Arc<Pixmap>, u32)> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(buf))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    // Crop before resizing. Scaling a panoramic cover to fill a square first could
    // allocate a huge intermediate bitmap even when the compressed source is tiny.
    let original = reader.decode().ok()?;
    let (width, height) = (original.width(), original.height());
    let side = width.min(height);
    if side == 0 {
        return None;
    }
    let cropped = if width == height {
        original
    } else {
        original.crop_imm((width - side) / 2, (height - side) / 2, side, side)
    };
    let image = cropped
        .resize_exact(160, 160, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let mut out = Pixmap::new(160, 160)?;
    for (dest, pixel) in out
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(image.pixels())
    {
        let [r, g, b, a] = pixel.0;
        let premul = |v: u8| ((u16::from(v) * u16::from(a) + 127) / 255) as u8;
        dest.copy_from_slice(&[premul(r), premul(g), premul(b), a]);
    }
    let out = Arc::new(out);
    let color = crate::palette::colors(0, Some(&out))[0];
    Some((out, color))
}

fn seek_fraction(cmd: Transport, duration: f64) -> Option<f64> {
    let value = match cmd {
        Transport::SeekFraction(fraction) => fraction,
        Transport::Seek(seconds) if duration.is_finite() && duration > 0. => seconds / duration,
        _ => return None,
    };
    value.is_finite().then_some(value.clamp(0., 1.))
}

fn transport(
    session: &Session,
    cmd: Transport,
    media: &Media,
    bar: &mut Option<PlayerBar>,
) -> bool {
    let result = match cmd {
        Transport::Open => {
            system::activate(&media.source, &media.title);
            return true;
        }
        Transport::Toggle => session.TryTogglePlayPauseAsync(),
        Transport::Skip(n) if n > 0 => session.TrySkipNextAsync(),
        Transport::Skip(_) => session.TrySkipPreviousAsync(),
        Transport::Seek(_) | Transport::SeekFraction(_) => {
            let Some(fraction) = seek_fraction(cmd, media.duration) else {
                return false;
            };
            if !media.seekable {
                return false;
            }
            if media.live_without_timeline {
                return bar.as_ref().is_some_and(|bar| bar.seek(fraction));
            }
            let start = session
                .GetTimelineProperties()
                .and_then(|p| p.StartTime())
                .map_or(0, |v| v.Duration);
            session.TryChangePlaybackPositionAsync(
                start.saturating_add((fraction * media.duration * 1e7) as i64),
            )
        }
        Transport::Switch(_) => return true,
    };
    result.and_then(|op| op.join()).unwrap_or(false)
}
// WinRT callbacks may arrive on arbitrary threads. Coalesce them without borrowing
// the worker’s COM objects or queuing timeline snapshots behind transport commands.
const SOURCE: u8 = 1;
const METADATA: u8 = 2;
const PLAYBACK: u8 = 4;
const CURRENT: u8 = 8;
struct Wake {
    pending: AtomicU8,
    owner: thread::Thread,
}
impl Wake {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            pending: AtomicU8::new(0),
            owner: thread::current(),
        })
    }
    fn handler<S: RuntimeType + 'static, T: RuntimeType + 'static>(
        self: &Arc<Self>,
        flag: u8,
    ) -> TypedEventHandler<S, T> {
        let wake = self.clone();
        TypedEventHandler::new(move |_, _| {
            if wake.pending.fetch_or(flag, Ordering::Release) == 0 {
                wake.owner.unpark();
            }
            Ok(())
        })
    }
}
struct Sessions {
    manager: Manager,
    current: Option<i64>,
    list: Option<i64>,
}
impl Sessions {
    fn open(wake: &Arc<Wake>) -> Result<Self> {
        let manager = Manager::RequestAsync()?.join()?;
        let current = manager.CurrentSessionChanged(&wake.handler(CURRENT)).ok();
        let list = manager.SessionsChanged(&wake.handler(SOURCE)).ok();
        Ok(Self {
            manager,
            current,
            list,
        })
    }
}
impl Drop for Sessions {
    fn drop(&mut self) {
        if let Some(id) = self.current {
            let _ = self.manager.RemoveCurrentSessionChanged(id);
        }
        if let Some(id) = self.list {
            let _ = self.manager.RemoveSessionsChanged(id);
        }
    }
}
struct Selected {
    session: Session,
    metadata: Option<i64>,
    playback: Option<i64>,
    timeline: Option<i64>,
}
impl Selected {
    fn new(session: Session, wake: &Arc<Wake>) -> Self {
        let metadata = session.MediaPropertiesChanged(&wake.handler(METADATA)).ok();
        let playback = session.PlaybackInfoChanged(&wake.handler(PLAYBACK)).ok();
        let timeline = session
            .TimelinePropertiesChanged(&wake.handler(PLAYBACK))
            .ok();
        Self {
            session,
            metadata,
            playback,
            timeline,
        }
    }
}
impl Drop for Selected {
    fn drop(&mut self) {
        if let Some(id) = self.metadata {
            let _ = self.session.RemoveMediaPropertiesChanged(id);
        }
        if let Some(id) = self.playback {
            let _ = self.session.RemovePlaybackInfoChanged(id);
        }
        if let Some(id) = self.timeline {
            let _ = self.session.RemoveTimelinePropertiesChanged(id);
        }
    }
}

pub(super) fn probe() -> Result<(u32, bool, Option<bool>)> {
    let wake = Wake::new();
    let sessions = Sessions::open(&wake)?;
    let count = sessions.manager.GetSessions()?.Size()?;
    let subscribed = sessions.current.is_some() && sessions.list.is_some();
    let current = sessions.manager.GetCurrentSession().ok();
    let events = selection(&sessions.manager, current.as_ref(), None, &mut None, 0).map(|s| {
        let selected = Selected::new(s, &wake);
        selected.metadata.is_some() && selected.playback.is_some() && selected.timeline.is_some()
    });
    Ok((count, subscribed, events))
}

#[derive(Default)]
struct Progress {
    timeline: Option<(i64, i64)>,
    bar_percent: Option<u8>,
    bar_seconds: Option<u32>,
    bar_misses: u8,
    duration: f64,
}

fn advance(previous: &Media, now: f64) -> f64 {
    if previous.playing {
        previous.position + (now - previous.stamp).max(0.) * previous.rate
    } else {
        previous.position
    }
}

fn position_in_track(position: f64, duration: f64) -> f64 {
    let position = position.max(0.);
    if duration > 0. {
        position.min(duration)
    } else {
        position
    }
}

impl Progress {
    fn timeline(&mut self, raw: i64, updated: i64, previous: &Media, next: &Media) -> f64 {
        let last = self.timeline.replace((raw, updated));
        if last == Some((raw, updated)) {
            // Some sessions change play/pause and speed without publishing a new timestamp.
            return advance(previous, next.stamp);
        }
        let mut position = raw.max(0) as f64 / 1e7;
        if next.playing && updated > 0 {
            let wall = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64();
            let elapsed = wall + 11644473600. - updated as f64 / 1e7;
            if (0.0..86400.).contains(&elapsed) {
                position += elapsed * next.rate;
            }
        }
        position
    }

    fn bar(
        &mut self,
        seconds: Option<u32>,
        percent: Option<u8>,
        previous: &Media,
        next: &mut Media,
    ) {
        self.bar_misses = 0;
        let fresh = seconds.is_some() && seconds != self.bar_seconds;
        next.position = if fresh {
            seconds.unwrap_or_default() as f64
        } else {
            advance(previous, next.stamp)
        };
        if seconds.is_some() {
            self.bar_seconds = seconds;
        }
        // A rounded percent near the start is too coarse. Derive a length only from
        // a single in-play boundary crossing, never from a seek or a stale read.
        if let Some(p) = percent
            && next.playing
            && p >= 10
            && self.bar_percent == Some(p - 1)
            && next.position > 0.
        {
            let length = next.position * 100. / (f64::from(p) - 0.5);
            if self.duration == 0. || (length - self.duration).abs() > 50. / f64::from(p) {
                self.duration = length.round_ties_even();
            }
        }
        self.bar_percent = percent;
        next.bar_percent = percent;
        next.duration = self.duration;
        next.seekable = true;
    }

    // UI Automation replaces the slider during layout. Don't flash the source name or
    // reset the measured song length on a transient miss, or carry it to another track.
    fn retain_bar(&mut self, previous: &Media, next: &mut Media) -> bool {
        if !previous.live_without_timeline
            || !previous.seekable
            || previous.source != next.source
            || !next.title.is_empty()
                && (next.title != previous.title || next.artist != previous.artist)
        {
            return false;
        }
        self.bar_misses += 1;
        if self.bar_misses >= 3 {
            *self = Self::default();
            return false;
        }
        if next.title.is_empty() {
            next.title.clone_from(&previous.title);
            next.artist.clone_from(&previous.artist);
        }
        next.position = advance(previous, next.stamp);
        next.duration = self.duration;
        next.bar_percent = self.bar_percent;
        next.seekable = true;
        true
    }
}

#[derive(Default)]
struct Metadata {
    title: String,
    artist: String,
    refresh_at: f64,
}

#[derive(Default)]
struct Probe {
    bar: Option<PlayerBar>,
    retry_at: f64,
    delay: f64,
}
impl Probe {
    fn read(&mut self, source: &str, now: f64) -> Option<(String, Option<u32>, Option<u8>)> {
        if self.bar.is_none() {
            if now < self.retry_at {
                return None;
            }
            self.bar = PlayerBar::find(source);
            if self.bar.is_none() {
                self.delay = (self.delay * 2.).clamp(2., 30.);
                self.retry_at = now + self.delay;
                return None;
            }
            self.delay = 0.;
        }
        let reading = self.bar.as_ref()?.read();
        if reading.is_none() {
            self.bar = None;
        }
        reading
    }
}

fn snapshot(
    selected: &Selected,
    previous: &Media,
    now: f64,
    probe: &mut Probe,
    progress: &mut Progress,
    metadata: &mut Metadata,
    refresh: bool,
) -> Result<Media> {
    let session = &selected.session;
    let info = session.GetPlaybackInfo()?;
    let status = info.PlaybackStatus()?;
    let playing = status == Playback::Playing;
    let rate = info
        .PlaybackRate()
        .and_then(|r| r.Value())
        .ok()
        .filter(|v| v.is_finite() && *v > 0.)
        .unwrap_or(1.);
    let source = source(session);
    let source_name = if previous.source == source {
        previous.source_name.clone()
    } else {
        system::player_name(&source)
    };
    // Keep native tags separate from UI Automation's temporary caption. A late
    // title, or a new caption on a tagless player, must replace the old one.
    let refresh = refresh || now >= metadata.refresh_at;
    let properties = if refresh {
        let properties = session
            .TryGetMediaPropertiesAsync()
            .and_then(|p| p.join())
            .ok();
        if let Some(p) = &properties {
            metadata.title = p.Title().unwrap_or_default().to_string_lossy();
            metadata.artist = p.Artist().unwrap_or_default().to_string_lossy();
        }
        metadata.refresh_at = now
            + if properties.is_none() || selected.metadata.is_none() {
                1.
            } else if previous.cover.is_none() {
                3.
            } else {
                15.
            };
        properties
    } else {
        None
    };
    let mut next = Media {
        title: metadata.title.clone(),
        artist: metadata.artist.clone(),
        source,
        source_name,
        playing,
        rate,
        stamp: now,
        ..Default::default()
    };
    let mut raw = 0;
    let mut updated = 0;
    if let Ok(t) = session.GetTimelineProperties() {
        let start = t.StartTime()?.Duration;
        next.duration = t.EndTime()?.Duration.saturating_sub(start).max(0) as f64 / 1e7;
        raw = t.Position()?.Duration.saturating_sub(start);
        updated = t.LastUpdatedTime().map_or(0, |v| v.UniversalTime);
        next.seekable = next.duration >= 1.
            && info
                .Controls()
                .and_then(|c| c.IsPlaybackPositionEnabled())
                .unwrap_or(true);
    }
    if next.source != previous.source || !previous.available() {
        *probe = Probe::default();
        *progress = Progress::default();
    } else if next.playing != previous.playing {
        probe.retry_at = 0.;
        probe.delay = 0.;
    }
    // WinRT file times before 2000 are unset, not a short live stream at position zero.
    next.live_without_timeline = next.duration == 0.
        && updated < 125_911_584_000_000_000
        && (playing || status == Playback::Paused)
        && (next.source.to_ascii_lowercase().contains("gram")
            || next.source_name.to_ascii_lowercase().contains("gram"));
    let mut reading = None;
    if next.live_without_timeline {
        if let Some((caption, seconds, percent)) = probe.read(&next.source, now) {
            if next.title.is_empty() {
                if let Some((by, name)) = caption.split_once(" – ").filter(|(by, _)| !by.is_empty())
                {
                    next.title = name.into();
                    next.artist = by.into();
                } else {
                    next.title = caption;
                }
            }
            reading = Some((seconds, percent));
        } else {
            progress.retain_bar(previous, &mut next);
        }
    } else {
        *probe = Probe::default();
    }
    let same = next.title == previous.title
        && next.artist == previous.artist
        && next.source == previous.source;
    let switched = previous.live_without_timeline != next.live_without_timeline;
    if !same || switched {
        *progress = Progress::default();
    }
    if let Some((seconds, percent)) = reading {
        let empty = Media::default();
        progress.bar(
            seconds,
            percent,
            if same && !switched { previous } else { &empty },
            &mut next,
        );
    } else if !next.live_without_timeline && (next.duration > 0. || raw != 0) {
        next.position = progress.timeline(raw, updated, previous, &next);
    }
    next.position = position_in_track(next.position, next.duration);
    let art = properties.as_ref().and_then(read_cover);
    if let Some((cover, color)) = art {
        next.color = color;
        next.cover = Some(
            if let Some(old) = &previous.cover
                && old.data() == cover.data()
            {
                old.clone()
            } else {
                cover
            },
        );
    } else if same {
        next.cover.clone_from(&previous.cover);
        next.color = previous.color;
    }
    Ok(next)
}

fn needs_update(last: &Media, next: &Media) -> bool {
    next.playing != last.playing
        || next.title != last.title
        || next.artist != last.artist
        || next.source != last.source
        || next.rate != last.rate
        || next.duration != last.duration
        || next.seekable != last.seekable
        || next.live_without_timeline != last.live_without_timeline
        || next.bar_percent != last.bar_percent
        || (last.at(next.stamp) - next.position).abs() > 0.02
        || match (&last.cover, &next.cover) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        }
}

pub(super) struct Update {
    pub track: Media,
    pub switched: i32,
}
pub(super) struct Player {
    commands: Sender<Transport>,
    owner: thread::Thread,
}
impl Player {
    pub(super) fn start(start: Instant) -> (Self, Receiver<Update>) {
        let (commands, rx) = mpsc::channel();
        let (tx, media) = mpsc::channel();
        let worker = thread::spawn(move || worker(start, rx, tx));
        (
            Self {
                commands,
                owner: worker.thread().clone(),
            },
            media,
        )
    }
    pub(super) fn send(&self, cmd: Transport) {
        if self.commands.send(cmd).is_ok() {
            self.owner.unpark();
        }
    }
}

fn worker(start: Instant, rx: Receiver<Transport>, tx: Sender<Update>) {
    let Ok(_apt) = super::Apartment::mta() else {
        return;
    };
    let wake = Wake::new();
    let mut sessions = None;
    let mut pinned = None;
    let mut selected: Option<Selected> = None;
    let mut state = Media::default();
    let mut probe = Probe::default();
    let mut progress = Progress::default();
    let mut last_system = String::new();
    let mut metadata = Metadata::default();
    let mut poll_at = Instant::now();
    let mut select_at = poll_at;
    let mut switch_at = f64::NEG_INFINITY;
    loop {
        let pending = wake.pending.swap(0, Ordering::Acquire);
        let mut step = 0;
        let mut commanded = false;
        loop {
            match rx.try_recv() {
                Ok(Transport::Switch(n)) => {
                    if start.elapsed().as_secs_f64() - switch_at >= 0.25 {
                        step = n;
                        break;
                    }
                }
                Ok(cmd) => {
                    commanded = true;
                    // Never send a global key to an unrelated app after the session closes.
                    if let Some(s) = &selected
                        && transport(&s.session, cmd, &state, &mut probe.bar)
                        && matches!(cmd, Transport::Seek(_) | Transport::SeekFraction(_))
                    {
                        progress.bar_seconds = None;
                        progress.bar_percent = None;
                        progress.timeline = None;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        let poll = Instant::now() >= poll_at;
        if !poll && pending == 0 && !commanded && step == 0 {
            thread::park_timeout(poll_at.saturating_duration_since(Instant::now()));
            continue;
        }
        if sessions.is_none() {
            sessions = Sessions::open(&wake).ok();
        }
        let Some(sessions) = &sessions else {
            poll_at = Instant::now() + Duration::from_secs(5);
            continue;
        };
        let mgr = &sessions.manager;
        let now = start.elapsed().as_secs_f64();
        let mut switched = 0;
        let mut changed = false;
        if Instant::now() >= select_at || step != 0 || pending & (SOURCE | CURRENT) != 0 {
            let current = mgr.GetCurrentSession().ok();
            if let Some(s) = &current {
                let key = source(s);
                if (pending & CURRENT != 0 || key != last_system)
                    && pinned.as_ref().is_some_and(|p| source(p) != key)
                    && active(s)
                {
                    pinned = None;
                }
                last_system = key;
            } else {
                last_system.clear();
            }
            let previous = selected.as_ref().map(|s| &s.session);
            let session = selection(mgr, current.as_ref(), previous, &mut pinned, step);
            changed = previous != session.as_ref();
            if changed {
                selected = session.map(|s| Selected::new(s, &wake));
                probe = Probe::default();
                progress = Progress::default();
                metadata = Metadata::default();
                if step != 0 && pinned.is_some() {
                    switched = step;
                    switch_at = now;
                }
            }
            // Re-enumerate only on notifications, Ctrl+wheel and a slow fallback
            // for providers that don't publish changes to the session list.
            select_at = Instant::now()
                + Duration::from_secs(if sessions.current.is_some() && sessions.list.is_some() {
                    3
                } else {
                    1
                });
        }
        let empty = Media::default();
        let previous = if changed { &empty } else { &state };
        let next = if let Some(s) = &selected {
            match snapshot(
                s,
                previous,
                now,
                &mut probe,
                &mut progress,
                &mut metadata,
                pending & METADATA != 0,
            ) {
                Ok(m) => m,
                Err(_) => {
                    select_at = Instant::now();
                    Media::default()
                }
            }
        } else {
            Media::default()
        };
        let playing_changed = next.playing != state.playing;
        if (next.available() || state.available()) && (changed || needs_update(&state, &next)) {
            // Keep comparing against the UI's clock; sub-threshold discrepancies
            // must eventually accumulate into a correction, not drift forever.
            state = next;
            if tx
                .send(Update {
                    track: state.clone(),
                    switched,
                })
                .is_err()
            {
                break;
            }
        }
        if poll || changed || playing_changed {
            poll_at =
                Instant::now() + Duration::from_millis(if state.playing { 250 } else { 1000 });
        }
    }
}

fn parse_clock(label: &str) -> Option<u32> {
    let mut seconds = 0u32;
    for (i, part) in label.trim().split(':').enumerate() {
        let number = part.parse::<u32>().ok()?;
        if i > 2 || (i > 0 && number >= 60) {
            return None;
        }
        seconds = seconds.checked_mul(60)?.checked_add(number)?;
    }
    Some(seconds)
}

struct PlayerBar {
    window: HWND,
    label: IUIAutomationElement,
    time: IUIAutomationElement,
    slider: IUIAutomationElement,
}
impl PlayerBar {
    fn find(source: &str) -> Option<Self> {
        unsafe {
            let u: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            let find = |root: &IUIAutomationElement,
                        scope: TreeScope,
                        kind: &str|
             -> Option<IUIAutomationElement> {
                let condition = u
                    .CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from(kind))
                    .ok()?;
                root.FindFirst(scope, &condition).ok()
            };
            for window in system::source_windows(source) {
                let Ok(root) = u.ElementFromHandle(window) else {
                    continue;
                };
                let Some(bar) = find(&root, TreeScope_Descendants, "class Media::Player::Widget")
                else {
                    continue;
                };
                let Some(label) = find(&bar, TreeScope_Children, "class Ui::FlatLabel") else {
                    continue;
                };
                let Some(time) = find(&bar, TreeScope_Descendants, "class Ui::LabelSimple") else {
                    continue;
                };
                let Some(slider) = find(&bar, TreeScope_Children, "class Ui::FilledSlider") else {
                    continue;
                };
                return Some(Self {
                    window,
                    label,
                    time,
                    slider,
                });
            }
        }
        None
    }
    fn read(&self) -> Option<(String, Option<u32>, Option<u8>)> {
        unsafe {
            let text = self.label.CurrentName().ok()?.to_string();
            let label = self.time.CurrentName().ok()?.to_string();
            let seconds = parse_clock(&label);
            let pattern: IUIAutomationValuePattern =
                self.slider.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
            let pct = pattern
                .CurrentValue()
                .ok()?
                .to_string()
                .trim()
                .trim_end_matches('%')
                .trim()
                .parse::<u8>()
                .ok()
                .filter(|n| *n <= 100);
            Some((text, seconds, pct))
        }
    }
    fn seek(&self, at: f64) -> bool {
        unsafe {
            let Ok(r) = self.slider.CurrentBoundingRectangle() else {
                return false;
            };
            if r.right <= r.left
                || r.bottom <= r.top
                || self
                    .slider
                    .CurrentIsOffscreen()
                    .map_or(true, |v| v.as_bool())
            {
                return false;
            }
            let mut p = POINT {
                x: r.left + ((r.right - r.left - 1) as f64 * at) as i32,
                y: (r.bottom + r.top) / 2,
            };
            if !ScreenToClient(self.window, &mut p).as_bool() {
                return false;
            }
            let xy = LPARAM(((p.y << 16) | (p.x & 65535)) as isize);
            for (msg, key) in [
                (WM_MOUSEMOVE, 0),
                (WM_LBUTTONDOWN, 1),
                (WM_LBUTTONUP, 0),
                (0x02a3, 0),
            ] {
                let l = if msg == 0x02a3 { LPARAM(0) } else { xy };
                if PostMessageW(Some(self.window), msg, WPARAM(key), l).is_err() {
                    return false;
                }
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seek_uses_normalized_position_even_when_duration_comes_from_lyrics() {
        assert_eq!(seek_fraction(Transport::Seek(60.), 120.), Some(0.5));
        assert_eq!(seek_fraction(Transport::SeekFraction(0.25), 0.), Some(0.25));
        assert_eq!(seek_fraction(Transport::SeekFraction(1.2), 100.), Some(1.));
        assert_eq!(seek_fraction(Transport::Seek(-2.), 100.), Some(0.));
        assert_eq!(seek_fraction(Transport::Seek(1.), 0.), None);
        assert_eq!(seek_fraction(Transport::SeekFraction(f64::NAN), 0.), None);
    }
    #[test]
    fn predicted_playback_skips_duplicate_frames_but_republishes_corrections_and_late_artwork() {
        let m = Media {
            playing: true,
            rate: 1.5,
            stamp: 2.,
            position: 4.,
            duration: 70.,
            ..Default::default()
        };
        let mut next = Media {
            stamp: 4.,
            position: 7.,
            ..m.clone()
        };
        assert!(!needs_update(&m, &next));
        next.position = 7.05;
        assert!(needs_update(&m, &next));
        next.position = 7.;
        next.cover = Some(Arc::new(Pixmap::new(1, 1).unwrap()));
        assert!(needs_update(&m, &next));
        let shown = next.clone();
        assert!(!needs_update(&shown, &next));
        next.playing = false;
        assert!(needs_update(&shown, &next));
    }
    #[test]
    fn timeline_without_new_timestamp_stays_still_on_pause_and_resumes() {
        let mut progress = Progress::default();
        let mut current = Media {
            stamp: 10.,
            playing: true,
            rate: 1.5,
            ..Default::default()
        };
        current.position = progress.timeline(200_000_000, 0, &Media::default(), &current);
        assert_eq!(current.position, 20.);
        let mut paused = Media {
            stamp: 12.,
            playing: false,
            ..Default::default()
        };
        paused.position = progress.timeline(200_000_000, 0, &current, &paused);
        assert_eq!(paused.position, 23.);
        let resumed = Media {
            stamp: 30.,
            playing: true,
            ..Default::default()
        };
        assert_eq!(progress.timeline(200_000_000, 0, &paused, &resumed), 23.);
        assert_eq!(progress.timeline(300_000_000, 0, &paused, &resumed), 30.);
    }
    #[test]
    fn bar_keeps_position_before_duration_is_known_and_ignores_seeks() {
        let mut progress = Progress::default();
        let mut m = Media {
            stamp: 10.,
            playing: true,
            rate: 1.,
            ..Default::default()
        };
        progress.bar(Some(18), Some(9), &Media::default(), &mut m);
        assert!(m.seekable);
        assert_eq!(position_in_track(m.position, m.duration), 18.);
        assert_eq!(m.duration, 0.);
        assert_eq!(m.progress(10.), 0.09);
        let mut next = Media {
            stamp: 11.,
            ..m.clone()
        };
        progress.bar(Some(19), Some(10), &m, &mut next);
        assert_eq!(next.duration, 200.);
        let mut seeked = Media {
            stamp: 12.,
            ..next.clone()
        };
        progress.bar(Some(90), Some(47), &next, &mut seeked);
        assert_eq!(seeked.duration, 200.);
        assert_eq!(position_in_track(300., seeked.duration), 200.);
    }
    #[test]
    fn transient_bar_loss_does_not_reset_the_track_or_seek_an_unrelated_session() {
        let mut progress = Progress::default();
        let empty = Media {
            source: "Telegram".into(),
            source_name: "Telegram".into(),
            live_without_timeline: true,
            playing: true,
            rate: 1.,
            ..Default::default()
        };
        let mut song = Media {
            title: "Эфир".into(),
            ..empty.clone()
        };
        progress.bar(Some(4), Some(7), &Media::default(), &mut song);
        for i in 1..=2 {
            let mut missed = Media {
                stamp: i as f64 / 4.,
                ..empty.clone()
            };
            assert!(progress.retain_bar(&song, &mut missed));
            assert_eq!(missed.name(), "Эфир");
            assert_eq!(missed.progress(missed.stamp), 0.07);
            song = missed;
        }
        let mut other = Media {
            source: "another".into(),
            ..empty.clone()
        };
        assert!(!progress.retain_bar(&song, &mut other));
        let mut missing = empty;
        assert!(!progress.retain_bar(&song, &mut missing));
        assert!(missing.available() && !missing.seekable);
        assert_eq!(missing.name(), "Telegram");
        assert_eq!(missing.at(15.), 0.);
        assert_eq!(missing.progress(15.), 0.);
    }
    #[test]
    fn artwork_crops_before_scaling_and_premultiplies_alpha() {
        let mut cover = Pixmap::new(4097, 1).unwrap();
        cover.fill(tiny_skia::Color::from_rgba8(0, 255, 0, 255));
        let center = 2048 * 4;
        cover.data_mut()[center..center + 4].copy_from_slice(&[128, 0, 0, 128]);
        let (image, _) = decode_art(&cover.encode_png().unwrap()).unwrap();
        assert_eq!((image.width(), image.height()), (160, 160));
        assert_eq!(&image.data()[..4], &[128, 0, 0, 128]);
        assert!(decode_art(b"not an image").is_none());
    }

    #[test]
    fn player_time_rejects_invalid_clocks() {
        assert_eq!(parse_clock(" 3:05 "), Some(185));
        assert_eq!(parse_clock("1:02:03"), Some(3723));
        for s in ["1:99", "1:", "-1", "1::2", "4294967295:59", "-:––"] {
            assert_eq!(parse_clock(s), None);
        }
    }
}
