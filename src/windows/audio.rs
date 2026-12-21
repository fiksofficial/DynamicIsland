//! The audio thread is the only owner of WASAPI sessions and the endpoint loopback stream.
use super::system;
use crate::{
    app::{Audio, Channel, Gadget, Headset, SYSTEM_SOUNDS},
    spectrum::{Bands, Signal, Spectrum},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    time::{Duration, Instant},
};
use windows::{
    Devices::Enumeration::{DeviceInformation, DeviceInformationKind},
    Foundation::IPropertyValue,
    Win32::{
        Foundation::PROPERTYKEY,
        Media::{
            Audio::{Endpoints::*, *},
            KernelStreaming::WAVE_FORMAT_EXTENSIBLE,
            Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT},
        },
        System::Com::{
            StructuredStorage::{PropVariantToGUID, PropVariantToString, PropVariantToUInt32},
            *,
        },
    },
    core::{GUID, HSTRING, Interface, Result, implement},
};
use windows_collections::IIterable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listen {
    Off,
    Peak,
    Spectrum,
}
#[derive(Clone, Copy, Debug)]
pub struct Volume {
    level: f32,
    unmute: bool,
}
impl Volume {
    pub fn wheel(current: f32, ticks: i32, player: bool) -> Self {
        Self {
            level: (current + 0.02 * ticks as f32).clamp(0., 1.),
            unmute: player && ticks > 0,
        }
    }
    pub fn slider(level: f32) -> Self {
        Self {
            level,
            unmute: true,
        }
    }
    pub fn preview(self, channel: &mut Channel) {
        channel.level = self.level;
        if self.unmute {
            channel.muted = false;
        }
    }
}
#[derive(Debug)]
pub enum Command {
    Level(u32, Volume),
    AppLevel(u32, Volume),
    Mute(u32),
    Listen(Listen),
    Source(String),
    Refresh,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub container: GUID,
    pub form_factor: Option<u32>,
    pub model_name: String,
    pub kind: String,
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeChanged {
    dirty: Arc<AtomicBool>,
}
#[allow(non_snake_case)]
impl IAudioEndpointVolumeCallback_Impl for VolumeChanged_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // Core Audio requires this callback to return without blocking or calling back into COM.
        self.dirty.store(true, Ordering::Release);
        Ok(())
    }
}

struct Endpoint {
    device: IMMDevice,
    volume: IAudioEndpointVolume,
    meter: Option<IAudioMeterInformation>,
    info: Device,
    channels: BTreeMap<u32, Vec<ISimpleAudioVolume>>,
    active: BTreeSet<u32>,
    player_channels: BTreeSet<u32>,
    callback: Option<IAudioEndpointVolumeCallback>,
    changed: Arc<AtomicBool>,
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        if let Some(callback) = self.callback.take() {
            unsafe {
                let _ = self.volume.UnregisterControlChangeNotify(&callback);
            }
        }
    }
}
impl Endpoint {
    fn default_device() -> Result<IMMDevice> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            devices.GetDefaultAudioEndpoint(eRender, eMultimedia)
        }
    }
    fn id(device: &IMMDevice) -> Result<String> {
        unsafe {
            let id = device.GetId()?;
            let text = id.to_string();
            CoTaskMemFree(Some(id.as_ptr().cast()));
            Ok(text?)
        }
    }
    fn open(device: IMMDevice, id: String) -> Result<Self> {
        let mut info = Device {
            id,
            name: "Динамики".into(),
            ..Default::default()
        };
        unsafe {
            let volume = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)?;
            let meter = device
                .Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)
                .ok();
            if let Ok(store) = device.OpenPropertyStore(STGM_READ) {
                let friendly = PROPERTYKEY {
                    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
                    pid: 14,
                };
                let description = PROPERTYKEY {
                    fmtid: friendly.fmtid,
                    pid: 2,
                };
                if let Ok(value) = store.GetValue(&description) {
                    let mut s = [0; 512];
                    if PropVariantToString(&value, &mut s).is_ok() {
                        info.kind = String::from_utf16_lossy(&s)
                            .trim_end_matches('\0')
                            .to_owned();
                    }
                }
                let form = PROPERTYKEY {
                    fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
                    pid: 0,
                };
                let interface = PROPERTYKEY {
                    fmtid: GUID::from_u128(0x026e516e_b814_414b_83cd_856d6fef4822),
                    pid: 2,
                };
                if let Ok(value) = store.GetValue(&form) {
                    info.form_factor = PropVariantToUInt32(&value).ok();
                }
                if let Ok(value) = store.GetValue(&interface) {
                    let mut s = [0; 512];
                    if PropVariantToString(&value, &mut s).is_ok() {
                        info.model_name = String::from_utf16_lossy(&s)
                            .trim_end_matches('\0')
                            .to_owned();
                    }
                }
                let container = PROPERTYKEY {
                    fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c),
                    pid: 2,
                };
                if let Ok(value) = store.GetValue(&friendly) {
                    let mut s = [0; 512];
                    if PropVariantToString(&value, &mut s).is_ok() {
                        info.name = String::from_utf16_lossy(&s)
                            .trim_end_matches('\0')
                            .to_owned();
                    }
                }
                if let Ok(value) = store.GetValue(&container)
                    && let Ok(id) = PropVariantToGUID(&value)
                {
                    info.container = id;
                }
            }
            let changed = Arc::new(AtomicBool::new(false));
            let notify: IAudioEndpointVolumeCallback = VolumeChanged {
                dirty: changed.clone(),
            }
            .into();
            let callback = volume
                .RegisterControlChangeNotify(&notify)
                .is_ok()
                .then_some(notify);
            Ok(Self {
                device,
                volume,
                meter,
                info,
                channels: BTreeMap::new(),
                active: BTreeSet::new(),
                player_channels: BTreeSet::new(),
                callback,
                changed,
            })
        }
    }
    fn refresh_sessions(&mut self) -> Result<()> {
        unsafe {
            let manager: IAudioSessionManager2 = self.device.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            self.channels.clear();
            self.active.clear();
            for i in 0..sessions.GetCount()? {
                let Ok(control) = sessions.GetSession(i) else {
                    continue;
                };
                let Ok(status) = control.GetState() else {
                    continue;
                };
                if status == AudioSessionStateExpired {
                    continue;
                }
                let Ok(id) = control
                    .cast::<IAudioSessionControl2>()
                    .and_then(|c| c.GetProcessId())
                else {
                    continue;
                };
                let id = if id == 0 { SYSTEM_SOUNDS } else { id };
                if let Ok(volume) = control.cast::<ISimpleAudioVolume>() {
                    if status == AudioSessionStateActive {
                        self.active.insert(id);
                    }
                    self.channels.entry(id).or_default().push(volume);
                }
            }
        }
        Ok(())
    }
    fn change(&self, cmd: Command) -> Result<()> {
        unsafe {
            match cmd {
                Command::Level(0, v) => {
                    self.volume.SetMasterVolumeLevelScalar(v.level, null())?;
                    if v.unmute && self.volume.GetMute()?.as_bool() {
                        self.volume.SetMute(false, null())?;
                    }
                }
                Command::Mute(0) => self
                    .volume
                    .SetMute(!self.volume.GetMute()?.as_bool(), null())?,
                Command::Level(id, v) => {
                    for session in self.channels.get(&id).into_iter().flatten() {
                        session.SetMasterVolume(v.level, null())?;
                        if v.unmute && session.GetMute()?.as_bool() {
                            session.SetMute(false, null())?;
                        }
                    }
                }
                Command::Mute(id) => {
                    if let Some(list) = self.channels.get(&id)
                        && let Some(first) = list.first()
                    {
                        let mute = !first.GetMute()?.as_bool();
                        for session in list {
                            session.SetMute(mute, null())?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn read_master(&self) -> Result<Channel> {
        unsafe {
            Ok(Channel {
                id: 0,
                label: self.info.name.clone(),
                level: self.volume.GetMasterVolumeLevelScalar()?,
                muted: self.volume.GetMute()?.as_bool(),
            })
        }
    }
    fn read_channel(&self, id: u32, label: &str) -> Option<Channel> {
        let session = self.channels.get(&id)?.first()?;
        unsafe {
            Some(Channel {
                id,
                label: label.to_owned(),
                level: session.GetMasterVolume().ok()?,
                muted: session.GetMute().ok()?.as_bool(),
            })
        }
    }
    fn snapshot(&mut self, source: &str) -> Result<Audio> {
        let master = self.read_master()?;
        let _ = self.refresh_sessions();
        let names = system::processes();
        let mut apps = Vec::new();
        let mut app_id = None;
        self.player_channels.clear();
        for &id in self.channels.keys() {
            let name = if id == SYSTEM_SOUNDS {
                "Системные звуки"
            } else if let Some(name) = names.get(&id) {
                name.as_str()
            } else {
                continue;
            };
            let Some(channel) = self.read_channel(id, name) else {
                continue;
            };
            if id != SYSTEM_SOUNDS && id != std::process::id() && system::owns(source, id, name) {
                self.player_channels.insert(id);
                if app_id.is_none_or(|old| !self.active.contains(&old) && self.active.contains(&id))
                {
                    app_id = Some(id);
                }
            }
            apps.push(channel);
        }
        apps.sort_by_key(|c| c.label.to_lowercase());
        Ok(Audio {
            master,
            apps,
            device_id: self.info.id.clone(),
            app_id,
        })
    }
}

struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    analyzer: Spectrum,
    last_packet: Instant,
    bands: Bands,
    bytes: usize,
    channels: usize,
    stride: usize,
    float: bool,
}
impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
impl Capture {
    fn open(device: &IMMDevice) -> Result<Self> {
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            let fmt = format.read_unaligned();
            let float = fmt.wFormatTag as u32 == WAVE_FORMAT_IEEE_FLOAT
                || (fmt.wFormatTag as u32 == WAVE_FORMAT_EXTENSIBLE && fmt.cbSize >= 22 && {
                    let subtype =
                        std::ptr::addr_of!((*format.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat)
                            .read_unaligned();
                    subtype == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
                });
            let init = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                1000000,
                0,
                format,
                None,
            );
            CoTaskMemFree(Some(format.cast()));
            init?;
            let channels = fmt.nChannels as usize;
            let stride = fmt.nBlockAlign as usize;
            let bytes = fmt.wBitsPerSample as usize / 8;
            if channels == 0
                || !matches!(bytes, 2..=4)
                || stride < channels * bytes
                || (float && bytes != 4)
            {
                return Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_INVALIDARG,
                ));
            }
            let capture = client.GetService::<IAudioCaptureClient>()?;
            client.Start()?;
            Ok(Self {
                client,
                capture,
                analyzer: Spectrum::new(fmt.nSamplesPerSec),
                last_packet: Instant::now(),
                bands: [0.; crate::spectrum::BANDS],
                channels,
                stride,
                bytes,
                float,
            })
        }
    }
    fn poll(&mut self) -> Result<Bands> {
        let mut got = false;
        unsafe {
            // Each WASAPI packet is borrowed until ReleaseBuffer. Never expose it outside this scope.
            for _ in 0..24 {
                if self.capture.GetNextPacketSize()? == 0 {
                    break;
                }
                let mut ptr = null_mut();
                let (mut frames, mut flags) = (0, 0);
                self.capture
                    .GetBuffer(&mut ptr, &mut frames, &mut flags, None, None)?;
                if !ptr.is_null() && flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                    let data = std::slice::from_raw_parts(ptr, frames as usize * self.stride);
                    for frame in data.chunks_exact(self.stride) {
                        let mut sum = 0.;
                        for b in frame.chunks_exact(self.bytes).take(self.channels) {
                            sum += match self.bytes {
                                2 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.,
                                3 => i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2147483648.,
                                _ if self.float => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                                _ => {
                                    i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32
                                        / 2147483648.
                                }
                            };
                        }
                        self.analyzer.feed(sum / self.channels as f32);
                    }
                } else {
                    for _ in 0..frames {
                        self.analyzer.feed(0.);
                    }
                }
                self.capture.ReleaseBuffer(frames)?;
                got = true;
            }
        }
        if got {
            self.last_packet = Instant::now();
            self.bands = self.analyzer.analyze();
        } else if self.last_packet.elapsed() > Duration::from_millis(80) {
            self.bands.fill(0.);
        }
        Ok(self.bands)
    }
}
// Keep endpoint changes and asynchronously returned device metadata in one FIFO.
pub enum Event {
    State(Audio, u64),
    Device(DeviceReading),
}
pub fn worker(
    rx: Receiver<Command>,
    tx: Sender<Event>,
    eq: SyncSender<Signal>,
    devices: Sender<(u64, Device)>,
) {
    let Ok(_apt) = super::Apartment::mta() else {
        return;
    };
    let mut endpoint: Option<Endpoint> = None;
    let mut stream: Option<Capture> = None;
    let mut source = String::new();
    let mut state = Audio::default();
    let mut generation = 0;
    let mut watch = Listen::Off;
    let mut next = Instant::now();
    let mut retry = next;
    let mut refresh = true;
    loop {
        if Instant::now() >= next {
            let device = Endpoint::default_device()
                .ok()
                .and_then(|d| Some((Endpoint::id(&d).ok()?, d)));
            if let Some((id, d)) = device {
                if endpoint.as_ref().is_none_or(|e| e.info.id != id) {
                    stream = None;
                    retry = Instant::now();
                    endpoint = Endpoint::open(d, id).ok();
                }
            } else {
                endpoint = None;
            }
            if endpoint.is_none() && state != Audio::default() {
                stream = None;
                state = Audio::default();
                generation += 1;
                let _ = tx.send(Event::State(state.clone(), generation));
                let _ = devices.send((generation, Device::default()));
                let _ = eq.try_send(Signal::default());
            }
            refresh = true;
            next = Instant::now() + Duration::from_secs(1);
        }
        if let Some(ep) = &mut endpoint {
            if refresh {
                let Ok(audio) = ep.snapshot(&source) else {
                    endpoint = None;
                    stream = None;
                    continue;
                };
                if audio != state {
                    let switched = audio.device_id != state.device_id;
                    if switched {
                        generation += 1;
                    }
                    state = audio;
                    if tx.send(Event::State(state.clone(), generation)).is_err() {
                        return;
                    }
                    // Publish the endpoint before starting the asynchronous battery read.
                    if switched {
                        let _ = devices.send((generation, ep.info.clone()));
                    }
                }
                refresh = false;
            } else if ep.callback.is_none() || ep.changed.swap(false, Ordering::AcqRel) {
                let Ok(master) = ep.read_master() else {
                    endpoint = None;
                    stream = None;
                    continue;
                };
                if master != state.master {
                    state.master = master;
                    if tx.send(Event::State(state.clone(), generation)).is_err() {
                        return;
                    }
                }
            }
            if watch != Listen::Off {
                if watch == Listen::Spectrum && stream.is_none() && Instant::now() >= retry {
                    stream = Capture::open(&ep.device).ok();
                    retry = Instant::now() + Duration::from_secs(5);
                }
                let values = stream.as_mut().and_then(|c| c.poll().ok());
                if values.is_none() {
                    stream = None;
                }
                let level = values.map(Signal::Bands).unwrap_or_else(|| {
                    let peak = ep
                        .meter
                        .as_ref()
                        .and_then(|m| unsafe { m.GetPeakValue() }.ok())
                        .unwrap_or(0.4);
                    Signal::Peak(peak)
                });
                let _ = eq.try_send(level);
            }
        }
        let timeout = Duration::from_millis(match watch {
            Listen::Off => 90,
            Listen::Peak => 64,
            Listen::Spectrum => 20,
        });
        match rx.recv_timeout(timeout) {
            Ok(Command::Listen(mode)) => {
                watch = mode;
                if watch != Listen::Spectrum {
                    stream = None;
                }
                retry = Instant::now();
            }
            Ok(Command::Source(s)) => {
                source = s;
                refresh = true;
            }
            Ok(Command::Refresh) => refresh = true,
            Ok(Command::AppLevel(id, level)) => {
                // Wheel over a player adjusts the whole app (e.g. browser audio subprocesses).
                // A stale input after a session switch must not change the new app.
                let Some(ep) = &endpoint else { continue };
                if !ep.player_channels.contains(&id) {
                    continue;
                }
                for c in &mut state.apps {
                    if !ep.player_channels.contains(&c.id) {
                        continue;
                    }
                    if ep.change(Command::Level(c.id, level)).is_ok()
                        && let Some(updated) = ep.read_channel(c.id, &c.label)
                    {
                        *c = updated;
                    } else {
                        refresh = true;
                    }
                }
                if tx.send(Event::State(state.clone(), generation)).is_err() {
                    return;
                }
            }
            Ok(cmd @ (Command::Level(id, _) | Command::Mute(id))) => {
                // Refresh only the affected slider. A drag may generate dozens of commands
                // per second, and enumerating every process for each one stalls loopback.
                let Some(ep) = &endpoint else { continue };
                if ep.change(cmd).is_err() {
                    refresh = true;
                    continue;
                }
                if id == 0 {
                    ep.changed.store(true, Ordering::Release);
                } else if let Some(c) = state.apps.iter_mut().find(|c| c.id == id)
                    && let Some(next) = ep.read_channel(id, &c.label)
                {
                    if next != *c {
                        *c = next;
                        if tx.send(Event::State(state.clone(), generation)).is_err() {
                            return;
                        }
                    }
                } else {
                    refresh = true;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn headset_model(device: &Device, name: &str) -> Gadget {
    let model = name.to_lowercase();
    if let Some(form) = device.form_factor {
        // EndpointFormFactor::Headphones == 3, Headset == 5.
        if !matches!(form, 3 | 5) {
            return Gadget::Speaker;
        }
    } else if ["speaker", "колон", "динамик"]
        .iter()
        .any(|part| model.contains(part))
    {
        return Gadget::Speaker;
    }
    if model.contains("max") {
        Gadget::Headphones
    } else if ["pods", "buds", "tws", "вкладыши"]
        .iter()
        .any(|part| model.contains(part))
    {
        Gadget::Earbuds
    } else {
        Gadget::Headphones
    }
}

fn charge(d: &Device) -> Option<Headset> {
    if d.container == GUID::zeroed() {
        return None;
    }
    let key = HSTRING::from("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2");
    let query = HSTRING::from(format!(
        "System.Devices.ContainerId:=\"{{{:?}}}\"",
        d.container
    ));
    let properties: IIterable<HSTRING> = vec![key.clone()].into();
    let nodes = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        &query,
        &properties,
        DeviceInformationKind::Device,
    )
    .ok()?
    .join()
    .ok()?;
    for node in &nodes {
        let Ok(v) = node.Properties().and_then(|map| map.Lookup(&key)) else {
            continue;
        };
        let Ok(b) = v.cast::<IPropertyValue>().and_then(|p| p.GetUInt8()) else {
            continue;
        };
        if b > 100 {
            continue;
        }
        let name = if d.model_name.is_empty() {
            d.name.clone()
        } else {
            d.model_name.clone()
        };
        let kind = headset_model(d, &name);
        return Some(Headset {
            name,
            charge: b,
            kind,
        });
    }
    None
}
pub struct DeviceReading {
    pub generation: u64,
    pub device: Arc<Device>,
    pub battery: Option<Headset>,
}
impl Device {
    pub(super) fn is_headphones(&self) -> bool {
        headset_model(self, &self.name) != Gadget::Speaker
    }
}
pub fn headset_worker(rx: Receiver<(u64, Device)>, tx: Sender<Event>) {
    let Ok(_apt) = super::Apartment::mta() else {
        return;
    };
    let mut current = Arc::new(Device::default());
    let mut generation = 0;
    loop {
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(d) => {
                let (id, device) = rx.try_iter().last().unwrap_or(d);
                generation = id;
                current = Arc::new(device);
            }
            Err(RecvTimeoutError::Timeout) if current.container == GUID::zeroed() => continue,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if current.id.is_empty() {
            continue;
        }
        let reading = DeviceReading {
            generation,
            device: current.clone(),
            battery: charge(&current),
        };
        if tx.send(Event::Device(reading)).is_err() {
            break;
        }
    }
}
pub fn probe() -> Result<(bool, usize, bool)> {
    let d = Endpoint::default_device()?;
    let mut ep = Endpoint::open(d.clone(), Endpoint::id(&d)?)?;
    let state = ep.snapshot("")?;
    Ok((
        state.master.level.is_finite(),
        state.apps.len(),
        ep.callback.is_some(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lowering_a_muted_player_or_changing_master_volume_keeps_it_silent() {
        let mut ch = Channel {
            level: 0.5,
            muted: true,
            ..Default::default()
        };
        Volume::wheel(ch.level, -1, true).preview(&mut ch);
        assert!(ch.muted && ch.level == 0.48);
        Volume::wheel(ch.level, 1, false).preview(&mut ch);
        assert!(ch.muted && ch.level == 0.5);
        Volume::wheel(ch.level, 1, true).preview(&mut ch);
        assert!(!ch.muted && ch.level == 0.52);
        ch.muted = true;
        Volume::slider(0.).preview(&mut ch);
        assert!(!ch.muted && ch.level == 0.);
    }
    #[test]
    fn bluetooth_classification_prioritizes_windows_form_factor() {
        let headphones = Device {
            form_factor: Some(3),
            ..Default::default()
        };
        let speaker = Device {
            form_factor: Some(1),
            ..Default::default()
        };
        assert_eq!(headset_model(&headphones, "JBL Tune"), Gadget::Headphones);
        assert_eq!(
            headset_model(&headphones, "AirPods Max"),
            Gadget::Headphones
        );
        assert_eq!(headset_model(&headphones, "Galaxy Buds"), Gadget::Earbuds);
        assert_eq!(headset_model(&speaker, "JBL Charge"), Gadget::Speaker);
        assert_eq!(
            headset_model(&Device::default(), "КОЛОНКА"),
            Gadget::Speaker
        );
    }
    #[test]
    fn endpoint_callback_marks_state_dirty_without_touching_devices() {
        let dirty = Arc::new(AtomicBool::new(false));
        let callback: IAudioEndpointVolumeCallback = VolumeChanged {
            dirty: dirty.clone(),
        }
        .into();
        let mut notice = AUDIO_VOLUME_NOTIFICATION_DATA::default();
        unsafe { callback.OnNotify(&mut notice) }.unwrap();
        assert!(dirty.swap(false, Ordering::AcqRel));
        assert!(!dirty.load(Ordering::Acquire));
    }
}
