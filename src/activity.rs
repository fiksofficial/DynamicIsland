use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Activity {
    pub name: String,
    pub detail: String,
    pub amount: String,
    pub percent: Option<u8>,
    pub download: bool,
    pub waiting: bool,
}

pub fn caption(process: &str, title: &str) -> Option<Activity> {
    let app = process.to_ascii_lowercase();
    let name = match app.trim_end_matches(".exe") {
        "explorer" => "Файлы",
        "7zg" | "7zfm" => "7-Zip",
        "winrar" => "WinRAR",
        "idman" | "fdm" => "Загрузка",
        _ => return None,
    };
    let percent = title.match_indices('%').find_map(|(at, _)| {
        let s = title[..at].trim_end();
        let start = s
            .trim_end_matches(|c: char| c.is_ascii_digit() || c == ',' || c == '.')
            .len();
        let n = s[start..].replace(',', ".").parse::<f32>().ok()?;
        (0.0..=100.0).contains(&n).then_some(n as u8)
    })?;
    Some(Activity {
        name: name.into(),
        detail: title.into(),
        amount: format!("{percent}%"),
        percent: Some(percent),
        download: name == "Загрузка",
        waiting: false,
    })
}

pub fn bytes(n: u64) -> String {
    if n < 1 << 20 {
        format!("{} КБ", n / 1024)
    } else if n < 1 << 30 {
        format!("{:.1} МБ", n as f64 / 1048576.)
    } else {
        format!("{:.1} ГБ", n as f64 / 1073741824.)
    }
}

#[derive(Default)]
pub struct Downloads(HashMap<PathBuf, (u64, SystemTime)>);
impl Downloads {
    pub fn read(&mut self, folder: &Path, now: SystemTime) -> Vec<Activity> {
        let mut next = HashMap::new();
        let mut tasks = vec![];
        let Ok(files) = folder.read_dir() else {
            self.0.clear();
            return tasks;
        };
        for item in files.flatten() {
            let p = item.path();
            if !matches!(
                p.extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .as_str(),
                "crdownload" | "part" | "download"
            ) {
                continue;
            }
            let Ok(meta) = item.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let n = meta.len();
            let mut last = meta.modified().unwrap_or(now);
            if let Some((old, seen)) = self.0.get(&p) {
                last = if *old == n { last.max(*seen) } else { now };
            }
            let age = now.duration_since(last).unwrap_or_default().as_secs();
            if age <= 30 {
                let waiting = age > 5;
                tasks.push(Activity {
                    name: p.file_stem().unwrap_or_default().to_string_lossy().into(),
                    detail: if waiting {
                        "Нет новых данных"
                    } else {
                        "Загрузка"
                    }
                    .into(),
                    amount: bytes(n),
                    percent: None,
                    download: true,
                    waiting,
                });
            }
            next.insert(p, (n, last));
        }
        self.0 = next;
        tasks.sort_by(|a, b| a.name.cmp(&b.name));
        tasks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captions_only_for_known_processes() {
        assert_eq!(
            caption("explorer", "Выполнено 37%").unwrap().percent,
            Some(37)
        );
        assert_eq!(caption("7zG", "82,2 % Extract").unwrap().percent, Some(82));
        assert!(caption("IDMan.exe", "62% file").unwrap().download);
        assert!(caption("random", "50%").is_none());
        assert!(caption("WinRAR", "123%").is_none());
    }
    #[test]
    fn files_pause_expire_resume_and_disappear() {
        use std::{fs, time::Duration};
        let dir = std::env::temp_dir().join(format!("island-test-download-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.bin.crdownload");
        fs::write(&path, b"abc").unwrap();
        let now = SystemTime::now();
        let mut d = Downloads::default();
        let mut at = |n| d.read(&dir, now + Duration::from_secs(n));
        assert_eq!(at(0)[0].name, "test.bin");
        assert!(at(7)[0].waiting);
        assert!(at(120).is_empty());
        fs::write(&path, b"abcdef").unwrap();
        assert!(!at(180)[0].waiting);
        fs::remove_file(path).unwrap();
        assert!(at(181).is_empty());
        fs::remove_dir(dir).unwrap();
    }
}
