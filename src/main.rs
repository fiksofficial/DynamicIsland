#![cfg_attr(windows, windows_subsystem = "windows")]

use dynamic_island::ui::preview;
use std::{ffi::OsString, path::Path};

fn main() {
    std::panic::set_hook(Box::new(|panic| log(&panic.to_string())));
    if let Err(e) = run() {
        log(&e);
        std::process::exit(1);
    }
}
fn log(s: &str) {
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("DynamicIsland.log"))
    {
        let _ = writeln!(file, "{:?} {s}", std::time::SystemTime::now());
    }
    eprintln!("{s}");
}
fn run() -> Result<(), String> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let arg = |name: &str| {
        args.windows(2)
            .find(|v| v[0] == name)
            .map(|v| v[1].as_os_str())
    };
    if let Some(dir) = arg("--render") {
        let scale = arg("--scale")
            .and_then(|n| n.to_str()?.parse::<f32>().ok())
            .filter(|n| n.is_finite())
            .unwrap_or(1.);
        return preview::render_all(Path::new(dir), scale);
    }
    #[cfg(windows)]
    {
        dynamic_island::windows::run(&args)
    }
    #[cfg(not(windows))]
    {
        Err("Приложению требуется Windows 10 или 11".into())
    }
}
