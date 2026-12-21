//! Name changes wake the worker before its next size poll. A periodic inventory
//! covers missed notifications, redirected folders and volumes without a watcher.
use crate::activity::{Activity, Downloads};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Storage::FileSystem::{
            FILE_NOTIFY_CHANGE_FILE_NAME, FindCloseChangeNotification,
            FindFirstChangeNotificationW, FindNextChangeNotification,
        },
        System::Threading::WaitForSingleObject,
    },
    core::HSTRING,
};

struct Change(HANDLE);
impl Change {
    fn subscribe(folder: &Path) -> Option<Self> {
        let name = HSTRING::from(folder.as_os_str());
        unsafe {
            FindFirstChangeNotificationW(&name, false, FILE_NOTIFY_CHANGE_FILE_NAME)
                .ok()
                .map(Self)
        }
    }
    fn wait(&self, timeout: Duration) -> Option<bool> {
        unsafe {
            match WaitForSingleObject(self.0, timeout.as_millis().min(u32::MAX as u128) as u32) {
                WAIT_TIMEOUT => Some(false),
                WAIT_OBJECT_0 => FindNextChangeNotification(self.0).ok().map(|()| true),
                _ => None,
            }
        }
    }
}
impl Drop for Change {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(self.0);
        }
    }
}

#[derive(Default)]
pub(super) struct Folder {
    path: Option<PathBuf>,
    change: Option<Change>,
    entries: Downloads,
    next: Option<Instant>,
    dirty: bool,
}
impl Folder {
    pub fn subscribed(&self) -> bool {
        self.change.is_some()
    }
    pub fn wait(&mut self, timeout: Duration) -> bool {
        let Some(change) = &self.change else {
            return false;
        };
        match change.wait(timeout) {
            Some(false) => return false,
            Some(true) => self.dirty = true,
            None => {
                self.change = None;
                self.next = None;
            }
        }
        true
    }
    pub fn read(&mut self) -> Vec<Activity> {
        let now = Instant::now();
        if self.next.is_none_or(|next| next <= now) {
            self.refresh(super::system::downloads_path());
            self.next = Some(now + Duration::from_secs(30));
        }
        let Some(path) = &self.path else {
            return vec![];
        };
        let discover = std::mem::take(&mut self.dirty) || self.change.is_none();
        self.entries.read(path, SystemTime::now(), discover)
    }
    fn refresh(&mut self, path: Option<PathBuf>) {
        if self.path != path {
            self.change = None;
            self.entries = Downloads::default();
            self.path = path;
        }
        if self.change.is_none() {
            self.change = self.path.as_deref().and_then(Change::subscribe);
        }
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn create_rename_and_delete_trigger_a_rescan_without_waiting_for_the_fallback() {
        let root = std::env::temp_dir().join(format!("island-watch-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let part = root.join("архив.zip.crdownload");
        let finished = root.join("архив.zip");
        let mut folder = Folder::default();
        folder.refresh(Some(root.clone()));
        folder.next = Some(Instant::now() + Duration::from_secs(30));
        let mut changed = || {
            assert!(folder.wait(Duration::from_secs(2)));
            folder.read()
        };
        fs::write(&part, [0; 1024]).unwrap();
        let tasks = changed();
        assert_eq!(tasks[0].name, "архив.zip");
        assert_eq!(tasks[0].amount, "1 КБ");
        fs::rename(&part, &finished).unwrap();
        assert!(changed().is_empty());
        fs::rename(&finished, &part).unwrap();
        assert_eq!(changed()[0].name, "архив.zip");
        fs::remove_file(&part).unwrap();
        assert!(changed().is_empty());
        drop(folder);
        fs::remove_dir(root).unwrap();
    }
}
