//! Single-instance gate and update hand-off. The old process retains ownership until the
//! successor exists. If it fails before drawing its first frame, swap restores the old file.
use crate::update;
use std::{
    env, io,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::CoCreateGuid, Threading::*},
    },
    core::{HSTRING, w},
};

struct Owned(HANDLE);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
pub struct Instance {
    gate: Owned,
    owned: bool,
}
impl Instance {
    // Preview windows must not acquire the live instance's lock, even briefly.
    pub(super) fn running() -> bool {
        unsafe {
            OpenMutexW(
                SYNCHRONIZATION_SYNCHRONIZE,
                false,
                w!("DynamicIsland.SingleInstance"),
            )
        }
        .map(Owned)
        .is_ok()
    }
    pub fn acquire(replacing: bool) -> io::Result<Option<Self>> {
        unsafe {
            let gate = Owned(
                CreateMutexW(None, false, w!("DynamicIsland.SingleInstance"))
                    .map_err(io::Error::other)?,
            );
            let ready = WaitForSingleObject(gate.0, if replacing { 10000 } else { 0 });
            Ok(matches!(ready, WAIT_OBJECT_0 | WAIT_ABANDONED)
                .then_some(Self { gate, owned: true }))
        }
    }
    fn release(&mut self) {
        if self.owned {
            unsafe {
                let _ = ReleaseMutex(self.gate.0);
            }
            self.owned = false;
        }
    }
    pub fn replace(&mut self, staged: &Path) -> io::Result<()> {
        let exe = env::current_exe()?;
        if staged != exe.with_extension(format!("exe.{}.new", std::process::id())) {
            return Err(io::Error::other("Неверный путь обновления"));
        }
        let id = format!("{:?}", unsafe { CoCreateGuid() }.map_err(io::Error::other)?);
        let name = event_name(&id);
        let ready =
            Owned(unsafe { CreateEventW(None, true, false, &name) }.map_err(io::Error::other)?);
        let result = update::swap(&exe, staged, |path| {
            let mut next = Command::new(path)
                .arg("--updated")
                .arg(&id)
                .arg(std::process::id().to_string())
                .spawn()?;
            self.release();
            let begin = Instant::now();
            loop {
                if unsafe { WaitForSingleObject(ready.0, 100) } == WAIT_OBJECT_0 {
                    return Ok(());
                }
                if next.try_wait()?.is_some() {
                    break;
                }
                if begin.elapsed() >= Duration::from_secs(20) {
                    let _ = next.kill();
                    let _ = next.wait();
                    break;
                }
            }
            self.owned = matches!(
                unsafe { WaitForSingleObject(self.gate.0, 10000) },
                WAIT_OBJECT_0 | WAIT_ABANDONED
            );
            Err(io::Error::other("Новая версия завершилась до показа окна"))
        });
        if result.is_err() {
            let _ = std::fs::remove_file(staged);
        }
        result
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        self.release();
    }
}
fn event_name(id: &str) -> HSTRING {
    HSTRING::from(format!("DynamicIsland.Ready.{id}"))
}
pub fn ready(id: &str, old_pid: u32) {
    if id.len() != 36 || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') || old_pid == 0 {
        return;
    }
    unsafe {
        let Ok(handle) = OpenEventW(EVENT_MODIFY_STATE, false, &event_name(id)) else {
            return;
        };
        let event = Owned(handle);
        if SetEvent(event.0).is_err() {
            return;
        }
    }
    // The PID comes from a successfully signalled predecessor. Never accept an arbitrary path.
    std::thread::spawn(move || {
        if let Ok(exe) = env::current_exe() {
            let backup = exe.with_extension(format!("exe.{old_pid}.old"));
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(400));
                if std::fs::remove_file(&backup).is_ok() {
                    break;
                }
            }
        }
    });
}
