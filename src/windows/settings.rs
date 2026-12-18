use crate::{
    config::{Flag, Mode, Settings},
    weather::Place,
};
use std::{env, ffi::OsString, io, path::PathBuf};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_SET_VALUE},
};

const KEY: &str = r"Software\DynamicIsland";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn load() -> Settings {
    let mut cfg = Settings::default();
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(KEY) else {
        return cfg;
    };
    let n = |name: &str| key.get_value::<u32, _>(name).ok();
    for &f in Flag::ALL {
        if let Some(v) = n(f.name()) {
            cfg.set(f, v != 0);
        }
    }
    cfg.mode = Mode::resolve(n("Mode"), n("GameMode") == Some(1), n("Economy") == Some(1));
    cfg.monitor = key.get_value("Monitor").unwrap_or_default();
    cfg.shelf = key
        .get_value::<Vec<OsString>, _>("Shelf")
        .unwrap_or_default()
        .into_iter()
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect();
    if let Ok(v) = key.get_value::<Vec<String>, _>("Place")
        && let [name, region, x, y] = v.as_slice()
        && let (Ok(lat), Ok(lon)) = (x.parse(), y.parse())
    {
        let p = Place {
            name: name.clone(),
            region: region.clone(),
            lat,
            lon,
        };
        if p.valid() {
            cfg.place = Some(p);
        }
    }
    cfg.scale = n("Scale").unwrap_or(cfg.scale);
    cfg.gap = n("Gap").unwrap_or(cfg.gap);
    cfg.accent = n("Accent").unwrap_or_default();
    cfg.pointer_shape = n("PointerLyricShape").unwrap_or_default();
    cfg.lyric_change = n("LyricChange").unwrap_or(cfg.lyric_change);
    cfg.sources = n("LyricSources").unwrap_or(cfg.sources);
    cfg.backdrop = n("Backdrop").unwrap_or_default();
    cfg.seek_hover = n("SeekHover").unwrap_or_default();
    cfg.normalize();
    cfg
}
/// Write only changed values. Opening a debug view or reading existing settings is read-only.
pub fn save(old: &Settings, new: &Settings) -> io::Result<()> {
    if old == new {
        return Ok(());
    }
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(KEY)?;
    for &f in Flag::ALL {
        if old.on(f) != new.on(f) {
            key.set_value(f.name(), &(new.on(f) as u32))?;
        }
    }
    macro_rules! value {
        ($name:literal,$field:ident) => {
            if old.$field != new.$field {
                key.set_value($name, &new.$field)?;
            }
        };
    }
    value!("Monitor", monitor);
    value!("Gap", gap);
    value!("Scale", scale);
    value!("Accent", accent);
    value!("PointerLyricShape", pointer_shape);
    value!("LyricChange", lyric_change);
    value!("LyricSources", sources);
    value!("Backdrop", backdrop);
    value!("SeekHover", seek_hover);
    if old.mode != new.mode {
        key.set_value("Mode", &(new.mode as u32))?;
    }
    if old.place != new.place {
        let data: Vec<String> = new
            .place
            .as_ref()
            .map(|p| {
                vec![
                    p.name.clone(),
                    p.region.clone(),
                    p.lat.to_string(),
                    p.lon.to_string(),
                ]
            })
            .unwrap_or_default();
        key.set_value("Place", &data)?;
    }
    if old.shelf != new.shelf {
        let paths: Vec<OsString> = new.shelf.iter().map(|p| p.as_os_str().to_owned()).collect();
        key.set_value("Shelf", &paths)?;
    }
    Ok(())
}
pub fn autostart() -> bool {
    let Ok(exe) = env::current_exe() else {
        return false;
    };
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN)
        .and_then(|key| key.get_value::<String, _>("DynamicIsland"))
        .is_ok_and(|s| {
            s.trim_matches('"')
                .eq_ignore_ascii_case(&exe.to_string_lossy())
        })
}
pub fn set_autostart(on: bool) -> io::Result<()> {
    if on {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)?;
        key.set_value(
            "DynamicIsland",
            &format!("\"{}\"", env::current_exe()?.display()),
        )
    } else if autostart() {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN, KEY_SET_VALUE)?
            .delete_value("DynamicIsland")
    } else {
        Ok(())
    }
}
