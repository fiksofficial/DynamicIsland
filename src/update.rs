use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPOSITORY: &str = match option_env!("ISLAND_REPOSITORY") {
    Some(repo) => repo,
    None => "fiksofficial/DynamicIsland",
};
pub const LIMIT: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub enum Stage {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Release),
    Downloading(u64, Arc<ReleaseInfo>),
    Failed(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub notes: Vec<String>,
    pub size: u64,
}
impl ReleaseInfo {
    pub(crate) fn percent(&self, done: u64) -> u64 {
        done.min(self.size) * 100 / self.size
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub info: Arc<ReleaseInfo>,
    pub url: String,
    digest: String,
}
impl Stage {
    pub(crate) fn info(&self) -> Option<&Arc<ReleaseInfo>> {
        match self {
            Self::Available(file) => Some(&file.info),
            Self::Downloading(_, info) => Some(info),
            _ => None,
        }
    }

    #[cfg(any(windows, test))]
    pub(crate) fn start_download(&mut self) -> Option<Release> {
        let Self::Available(file) = self else {
            return None;
        };
        let next = Self::Downloading(0, file.info.clone());
        let Self::Available(file) = std::mem::replace(self, next) else {
            unreachable!()
        };
        Some(file)
    }
}
pub fn latest() -> String {
    format!("https://api.github.com/repos/{REPOSITORY}/releases/latest")
}

fn version(tag: &str) -> Option<[u32; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let values = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(values)
}

pub fn parse(v: &Value) -> Stage {
    let tag = v["tag_name"].as_str().unwrap_or_default();
    let Some(number) = version(tag) else {
        return Stage::Failed("Не удалось проверить версию".into());
    };
    if number <= version(VERSION).unwrap_or_default()
        || v["prerelease"] == true
        || v["draft"] == true
    {
        return Stage::Current;
    }
    let expected =
        format!("https://github.com/{REPOSITORY}/releases/download/{tag}/DynamicIsland.exe");
    for asset in v["assets"].as_array().into_iter().flatten() {
        if asset["name"] != "DynamicIsland.exe" || asset["browser_download_url"] != expected {
            continue;
        }
        let digest = asset["digest"]
            .as_str()
            .and_then(|s| s.strip_prefix("sha256:"))
            .unwrap_or_default();
        let size = asset["size"].as_u64().unwrap_or_default();
        if digest.len() != 64
            || !digest.bytes().all(|c| c.is_ascii_hexdigit())
            || !(1..=LIMIT as u64).contains(&size)
        {
            continue;
        }
        let notes = v["body"]
            .as_str()
            .unwrap_or_default()
            .lines()
            .filter_map(|line| line.trim().strip_prefix(['-', '*', '•'])?.strip_prefix(' '))
            .filter_map(|line| {
                let text = line.replace("**", "").replace('`', "");
                let text = text.trim();
                (!text.is_empty()
                    && !text
                        .as_bytes()
                        .windows(4)
                        .any(|w| w.eq_ignore_ascii_case(b"http")))
                .then(|| text.to_owned())
            })
            .take(6)
            .collect();
        return Stage::Available(Release {
            info: Arc::new(ReleaseInfo {
                version: tag.trim_start_matches('v').into(),
                notes,
                size,
            }),
            url: expected,
            digest: digest.into(),
        });
    }
    Stage::Failed("Нет проверяемой сборки для Windows".into())
}

impl Release {
    pub fn verify(&self, bytes: &[u8]) -> bool {
        bytes.len() as u64 == self.info.size
            && bytes.starts_with(b"MZ")
            && format!("{:x}", Sha256::digest(bytes)).eq_ignore_ascii_case(&self.digest)
    }
    pub fn stage(&self, exe: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
        if !self.verify(bytes) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "SHA-256 или размер не совпадает",
            ));
        }
        let tmp = exe.with_extension(format!("exe.{}.new", std::process::id()));
        let mut out = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)?;
        if let Err(e) = out.write_all(bytes).and_then(|_| out.sync_all()) {
            drop(out);
            let _ = fs::remove_file(tmp);
            return Err(e);
        }
        Ok(tmp)
    }
}

/// Keep the previous executable until the replacement has launched. Never replace an unrelated backup.
pub fn swap(
    exe: &Path,
    staged: &Path,
    launch: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let backup = exe.with_extension(format!("exe.{}.old", std::process::id()));
    if backup.try_exists()? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Предыдущая копия ещё используется",
        ));
    }
    fs::rename(exe, &backup)?;
    if let Err(e) = fs::rename(staged, exe) {
        fs::rename(&backup, exe)?;
        return Err(e);
    }
    if let Err(e) = launch(exe) {
        fs::rename(exe, staged)?;
        fs::rename(&backup, exe)?;
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn validates_origin_hash_size_and_notes() {
        let bytes = b"MZ-test";
        let mut v = json!({"tag_name":"v100.0.1","body":"x\n- A\n- B","assets":[{
            "name":"DynamicIsland.exe","size":bytes.len(),"digest":format!("sha256:{:x}",Sha256::digest(bytes)),
            "browser_download_url":format!("https://github.com/{REPOSITORY}/releases/download/v100.0.1/DynamicIsland.exe")}]});
        let Stage::Available(r) = parse(&v) else {
            panic!()
        };
        assert_eq!(r.info.notes, vec!["A", "B"]);
        assert!(r.verify(bytes));
        assert!(!r.verify(b"MZ-fake"));
        v["body"] = json!(
            "## Changes\n - **Кот** `Бас`\n* Текст\n•  Таймер\n- `[ссылка](HTTPS://example.org)`\n- ** **\n- Часы\n- Фон\n- Полка\n- Седьмой"
        );
        let mut stage = parse(&v);
        let file = stage.start_download().unwrap();
        let info = stage.info().unwrap();
        assert_eq!(info.version, "100.0.1");
        assert_eq!(
            info.notes,
            ["Кот Бас", "Текст", "Таймер", "Часы", "Фон", "Полка"]
        );
        assert_eq!(
            (info.percent(0), info.percent(3), info.percent(7)),
            (0, 42, 100)
        );
        assert!(file.verify(bytes));
        assert!(stage.start_download().is_none());
        v["assets"][0]["browser_download_url"] = json!("https://example.org/not-ours");
        assert!(matches!(parse(&v), Stage::Failed(_)));
        v["tag_name"] = json!("v0.0.1");
        assert!(matches!(parse(&v), Stage::Current));
    }
    #[test]
    fn rollback_on_failed_swap_or_launch() {
        let dir = std::env::temp_dir().join(format!("island-update-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = dir.join("app.exe");
        let new = dir.join("new");
        fs::write(&old, b"old").unwrap();
        assert!(swap(&old, &new, |_| Ok(())).is_err());
        assert_eq!(fs::read(&old).unwrap(), b"old");
        fs::write(&new, b"new").unwrap();
        assert!(swap(&old, &new, |_| Err(io::Error::other("mock failure"))).is_err());
        assert_eq!(fs::read(&old).unwrap(), b"old");
        swap(&old, &new, |_| Ok(())).unwrap();
        assert_eq!(fs::read(&old).unwrap(), b"new");
        let backup = old.with_extension(format!("exe.{}.old", std::process::id()));
        assert_eq!(fs::read(&backup).unwrap(), b"old");
        fs::remove_file(old).unwrap();
        fs::remove_file(backup).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
