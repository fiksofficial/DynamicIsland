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
    validate_outputs(&args)?;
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

// A typo in a diagnostic invocation must not start the normal networked application.
fn validate_outputs(args: &[OsString]) -> Result<(), String> {
    for (i, option) in args.iter().enumerate() {
        if (option == "--devices" || option == "--render")
            && args
                .get(i + 1)
                .is_none_or(|arg| arg.is_empty() || arg.to_string_lossy().starts_with("--"))
        {
            return Err(format!(
                "Для {} укажите путь для сохранения",
                option.to_string_lossy()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_diagnostics_path_does_not_fall_through_to_normal_startup() {
        for name in ["--devices", "--render"] {
            assert!(validate_outputs(&[name.into()]).is_err());
            assert!(validate_outputs(&[name.into(), "--demo".into()]).is_err());
            assert!(validate_outputs(&[name.into(), "папка с пробелами".into()]).is_ok());
        }
        assert!(validate_outputs(&[]).is_ok());
    }
}
