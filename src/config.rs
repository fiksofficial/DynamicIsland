use crate::weather::Place;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Mode {
    #[default]
    Normal,
    Game,
    Economy,
}

impl Mode {
    pub fn resolve(saved: Option<u32>, game: bool, economy: bool) -> Self {
        match saved {
            Some(0) => Self::Normal,
            Some(1) => Self::Game,
            Some(2) => Self::Economy,
            _ if game => Self::Game,
            _ if economy => Self::Economy,
            _ => Self::Normal,
        }
    }
}

// Keep value names and defaults in one place, shared by the UI and registry adapter.
macro_rules! switches {
    ($($key:ident => $on:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Flag { $($key),+ }
        impl Flag {
            pub const ALL: &'static [Self] = &[$(Self::$key),+];
            pub fn name(self) -> &'static str {
                match self { $(Self::$key => stringify!($key)),+ }
            }
            pub fn enabled_by_default(self) -> bool {
                match self { $(Self::$key => $on),+ }
            }
        }
    }
}
switches! {
    Lyrics => true, LyricEffects => true, LyricParting => true,
    Network => true, HideFullscreen => true, Rim => true, AppVolume => true,
    AutoHide => false, Activities => false, Weather => true, PointerLyric => false,
    Dots => false, LineBar => true, Glass => false, Bass => false,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    flags: u32,
    pub mode: Mode,
    pub monitor: String,
    pub place: Option<Place>,
    pub shelf: Vec<PathBuf>,
    pub pointer_shape: u32,
    pub backdrop: u32,
    pub lyric_change: u32,
    pub sources: u32,
    pub seek_hover: u32,
    pub scale: u32,
    pub gap: u32,
    pub accent: u32,
}

impl Default for Settings {
    fn default() -> Self {
        let mut settings = Self {
            flags: 0,
            mode: Mode::Normal,
            monitor: String::new(),
            place: None,
            shelf: vec![],
            pointer_shape: 0,
            backdrop: 0,
            lyric_change: 1,
            sources: 31,
            seek_hover: 0,
            scale: 100,
            gap: 8,
            accent: 0,
        };
        for &flag in Flag::ALL {
            settings.set(flag, flag.enabled_by_default());
        }
        settings
    }
}

impl Settings {
    pub fn on(&self, flag: Flag) -> bool {
        self.flags & (1 << flag as u32) != 0
    }
    pub fn set(&mut self, flag: Flag, on: bool) {
        let bit = 1 << flag as u32;
        if on {
            self.flags |= bit
        } else {
            self.flags &= !bit
        }
    }
    pub fn toggle(&mut self, flag: Flag) {
        self.set(flag, !self.on(flag));
    }
    pub fn normalize(&mut self) {
        self.scale = self.scale.clamp(85, 130);
        self.gap = self.gap.min(24);
        self.accent &= 0xffffff;
        self.seek_hover = self.seek_hover.min(2);
        self.pointer_shape = self.pointer_shape.min(1);
        self.backdrop = self.backdrop.min(3);
        self.lyric_change = self.lyric_change.min(2);
        self.sources &= 63;
        if self.sources == 0 {
            self.sources = 31;
        }
    }
    pub fn add_files(&mut self, files: impl IntoIterator<Item = PathBuf>) -> bool {
        let before = self.shelf.len();
        for p in files {
            if p.exists()
                && !self.shelf.iter().any(|item| {
                    item == &p
                        || item.to_string_lossy().to_lowercase()
                            == p.to_string_lossy().to_lowercase()
                })
            {
                self.shelf.push(p);
            }
        }
        before != self.shelf.len()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    pub id: String,
    pub name: String,
    pub primary: bool,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
    pub work_area: (i32, i32, i32, i32),
}

pub fn choose_monitor(displays: &[Monitor], pref: &str, active: &str, last: &str) -> usize {
    let by_id = |key: &str| displays.iter().position(|m| !key.is_empty() && m.id == key);
    let pinned = if pref == "active" {
        by_id(active).or_else(|| by_id(last))
    } else {
        by_id(pref)
    };
    pinned
        .or_else(|| displays.iter().position(|m| m.primary))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrates_legacy_modes_and_sanitizes_settings() {
        assert_eq!(Mode::resolve(None, true, true), Mode::Game);
        assert_eq!(Mode::resolve(Some(0), true, true), Mode::Normal);
        assert_eq!(Mode::resolve(Some(55), false, true), Mode::Economy);
        let mut cfg = Settings {
            scale: 500,
            gap: 100,
            sources: 128,
            ..Default::default()
        };
        cfg.normalize();
        assert_eq!((cfg.scale, cfg.gap, cfg.sources), (130, 24, 31));
        assert!(!cfg.on(Flag::Activities));
        assert!(cfg.on(Flag::LyricParting));
    }
    #[test]
    fn monitor_pinning_and_disconnection() {
        let screens = [
            Monitor {
                id: "L".into(),
                ..Default::default()
            },
            Monitor {
                id: "P".into(),
                primary: true,
                ..Default::default()
            },
        ];
        assert_eq!(choose_monitor(&screens, "", "L", ""), 1);
        assert_eq!(choose_monitor(&screens, "L", "P", ""), 0);
        assert_eq!(choose_monitor(&screens, "missing", "L", ""), 1);
        assert_eq!(choose_monitor(&screens, "active", "L", "P"), 0);
        assert_eq!(choose_monitor(&screens, "active", "", "L"), 0);
    }
}
