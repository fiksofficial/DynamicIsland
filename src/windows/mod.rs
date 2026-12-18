//! Native Windows adapters. The window owns its message queue, background services own their COM apartments.
pub mod http;
pub mod media;
pub mod settings;
pub mod system;

use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

struct Apartment(std::marker::PhantomData<*mut ()>);
impl Apartment {
    fn mta() -> windows::core::Result<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        Ok(Self(std::marker::PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}
pub mod audio;
mod glass;
pub mod graphics;
mod instance;
pub mod qr;
mod runtime;
mod services;
pub mod shelf;
mod window;

use std::ffi::OsString;
use windows::Win32::{
    System::Ole::{OleInitialize, OleUninitialize},
    UI::HiDpi::*,
};
struct Ole;
impl Drop for Ole {
    fn drop(&mut self) {
        unsafe {
            OleUninitialize();
        }
    }
}

pub fn run(args: &[OsString]) -> Result<(), String> {
    let has = |key: &str| args.iter().any(|arg| arg == key);
    if let Some(pair) = args.windows(2).find(|p| p[0] == "--devices") {
        return probe(std::path::Path::new(&pair[1]));
    }
    let debug = has("--view") || has("--demo") || has("--smoke-test");
    if has("--view")
        && !args
            .windows(2)
            .any(|p| p[0] == "--view" && crate::app::View::parse(&p[1].to_string_lossy()).is_some())
    {
        return Err("Неизвестное состояние --view".into());
    }
    let gate = if debug {
        None
    } else {
        let Some(instance) =
            instance::Instance::acquire(has("--updated")).map_err(|e| e.to_string())?
        else {
            return Ok(());
        };
        Some(instance)
    };
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None).map_err(|e| e.to_string())?;
    }
    let _ole = Ole;
    runtime::run(args, gate)
}

fn probe(path: &std::path::Path) -> Result<(), String> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;
    let _apt = Apartment::mta().map_err(|e| e.to_string())?;
    let audio = audio::probe().ok();
    let media = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .and_then(|request| request.join())
        .and_then(|m| m.GetSessions())
        .and_then(|list| list.Size())
        .ok();
    let screens = system::monitors();
    let check = serde_json::json!({
        "displays":screens.len(),
        "dpi":screens.iter().map(|m|m.dpi).collect::<Vec<_>>(),
        "audio_endpoint":audio.map(|v|v.0),
        "audio_sessions":audio.map(|v|v.1),
        "volume_events":audio.map(|v|v.2),
        "media_sessions":media,
        "quiet_hours_available":system::focus().is_some(),
        "has_battery":system::battery().is_some(),
    });
    std::fs::write(path, check.to_string()).map_err(|e| e.to_string())
}
