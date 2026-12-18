//! Global System Media Transport Controls. All COM objects are owned by one MTA worker.
use super::system;
use crate::app::{Media, Transport};
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tiny_skia::Pixmap;
use windows::{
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
        UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::Result,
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

fn selection(manager: &Manager, pin: &mut Option<Session>, step: i32) -> Option<Session> {
    let sessions = manager.GetSessions().ok()?;
    let list: Vec<_> = sessions.into_iter().collect();
    if list.is_empty() {
        *pin = None;
        return None;
    }
    let current = manager.GetCurrentSession().ok();
    let pinned = pin.as_ref().and_then(|p| {
        list.iter()
            .position(|s| s == p)
            .or_else(|| list.iter().position(|s| source(s) == source(p)))
    });
    let chosen = pinned
        .or_else(|| {
            current
                .as_ref()
                .filter(|s| active(s))
                .and_then(|s| list.iter().position(|v| v == s))
        })
        .or_else(|| list.iter().position(active))
        .or_else(|| {
            current
                .as_ref()
                .and_then(|s| list.iter().position(|v| v == s))
        })
        .unwrap_or(0);
    let selected = list[(chosen as i32 + step).rem_euclid(list.len() as i32) as usize].clone();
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
    let mut palette = [[0u32; 4]; 512];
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
        if a < 160 {
            continue;
        }
        let bin = ((r as usize >> 5) << 6) | ((g as usize >> 5) << 3) | (b as usize >> 5);
        for (dst, v) in palette[bin].iter_mut().zip([r, g, b, 1]) {
            *dst += u32::from(v);
        }
    }
    let mut best = 0.;
    let mut color = 0x64d2ff;
    for [r, g, b, n] in palette {
        if n == 0 {
            continue;
        }
        let (r, g, b) = (r / n, g / n, b / n);
        let hi = r.max(g).max(b);
        let lo = r.min(g).min(b);
        if hi < 55 || hi - lo < 20 {
            continue;
        }
        let score = (n as f32).sqrt() * (hi - lo) as f32 * (hi as f32 / 255.);
        if score > best {
            best = score;
            let tint = |v: u32| (v + (215u32.saturating_sub(hi))).min(255);
            color = (tint(r) << 16) | (tint(g) << 8) | tint(b);
        }
    }
    Some((Arc::new(out), color))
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
            if let Some(bar) = bar {
                return bar.seek(fraction);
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
fn media_key(cmd: Transport) {
    let key = match cmd {
        Transport::Toggle => VK_MEDIA_PLAY_PAUSE,
        Transport::Skip(n) if n > 0 => VK_MEDIA_NEXT_TRACK,
        Transport::Skip(_) => VK_MEDIA_PREV_TRACK,
        _ => return,
    };
    unsafe {
        keybd_event(key.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(key.0 as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

#[derive(Default)]
struct Progress {
    timeline: Option<(i64, i64)>,
    bar_percent: Option<u8>,
    bar_seconds: Option<u32>,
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
        if let Some(p) = percent {
            if next.playing && p >= 10 && self.bar_percent == Some(p - 1) && next.position > 0. {
                let length = next.position * 100. / (f64::from(p) - 0.5);
                if (length - self.duration).abs() > 50. / f64::from(p) {
                    self.duration = length.round();
                }
            }
            self.bar_percent = Some(p);
        }
        next.duration = self.duration;
        next.seekable = true;
    }
}

fn snapshot(
    session: &Session,
    previous: &Media,
    now: f64,
    bar: &mut Option<PlayerBar>,
    retry: &mut f64,
    progress: &mut Progress,
) -> Result<Media> {
    let info = session.GetPlaybackInfo()?;
    let status = info.PlaybackStatus()?;
    let playing = status == Playback::Playing;
    let rate = info
        .PlaybackRate()
        .and_then(|r| r.Value())
        .ok()
        .filter(|v| v.is_finite() && *v > 0.)
        .unwrap_or(1.);
    let p = session.TryGetMediaPropertiesAsync()?.join()?;
    let title = p.Title().unwrap_or_default().to_string_lossy();
    let artist = p.Artist().unwrap_or_default().to_string_lossy();
    let source = source(session);
    let source_name = system::player_name(&source);
    let mut next = Media {
        title,
        artist,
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
    if next.source != previous.source {
        *bar = None;
        *retry = 0.;
    }
    let mut reading = None;
    if next.duration < 1.
        && (playing || status == Playback::Paused)
        && (next.source.to_ascii_lowercase().contains("gram")
            || next.source_name.to_ascii_lowercase().contains("gram"))
    {
        if bar.is_none() && now >= *retry {
            *bar = PlayerBar::find(&next.source);
            *retry = now + 3.;
        }
        if let Some(b) = bar.as_mut() {
            if let Some((caption, seconds, percent)) = b.read() {
                if next.title.is_empty() {
                    if let Some((by, name)) = caption.split_once(" – ") {
                        next.title = name.into();
                        next.artist = by.into();
                    } else {
                        next.title = caption;
                    }
                }
                reading = Some((seconds, percent));
            } else {
                *bar = None;
            }
        }
    } else {
        *bar = None;
    }
    let same = next.title == previous.title
        && next.artist == previous.artist
        && next.source == previous.source;
    let switched = if reading.is_some() {
        progress.timeline.is_some()
    } else {
        progress.bar_seconds.is_some() || progress.bar_percent.is_some()
    };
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
    } else if next.duration > 0. || raw != 0 {
        next.position = progress.timeline(raw, updated, previous, &next);
    }
    next.position = position_in_track(next.position, next.duration);
    (next.cover, next.color) =
        if same && (previous.cover.is_some() || !(now as u64).is_multiple_of(10)) {
            (previous.cover.clone(), previous.color)
        } else {
            read_cover(&p).map_or((None, 0), |(c, rgb)| (Some(c), rgb))
        };
    Ok(next)
}

pub fn worker(start: Instant, rx: Receiver<Transport>, tx: Sender<Media>) {
    let Ok(_apt) = super::Apartment::mta() else {
        return;
    };
    let mut manager = None;
    let mut pinned = None;
    let mut session = None;
    let mut state = Media::default();
    let mut bar = None;
    let mut retry = 0.;
    let mut progress = Progress::default();
    let mut last_system = String::new();
    let mut step = 0;
    loop {
        if manager.is_none() {
            manager = Manager::RequestAsync().and_then(|r| r.join()).ok();
        }
        if let Some(mgr) = &manager {
            if let Ok(current) = mgr.GetCurrentSession() {
                let key = source(&current);
                if key != last_system
                    && active(&current)
                    && pinned.as_ref().is_some_and(|p| source(p) != key)
                {
                    pinned = None;
                }
                last_system = key;
            }
            session = selection(mgr, &mut pinned, step);
            step = 0;
            let now = start.elapsed().as_secs_f64();
            let next = session
                .as_ref()
                .and_then(|s| snapshot(s, &state, now, &mut bar, &mut retry, &mut progress).ok())
                .unwrap_or_default();
            if next.available() || state.available() {
                state = next;
                if tx.send(state.clone()).is_err() {
                    break;
                }
            }
        }
        let ms = if state.playing {
            500
        } else if manager.is_some() {
            1000
        } else {
            5000
        };
        match rx.recv_timeout(Duration::from_millis(ms)) {
            Ok(Transport::Switch(n)) => step = n,
            Ok(cmd) => {
                if let Some(s) = &session {
                    // A denied command must not skip a different application's track.
                    let _ = transport(s, cmd, &state, &mut bar);
                } else {
                    media_key(cmd);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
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
