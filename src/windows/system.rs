use crate::{
    activity::{self, Activity},
    config::Monitor,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    mem::size_of,
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows::{
    Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        NetworkManagement::IpHelper::*,
        System::{
            Com::CoTaskMemFree,
            Diagnostics::ToolHelp::*,
            Power::*,
            SystemInformation::GetLocalTime,
            Threading::{
                OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{BOOL, GUID, HSTRING, PCWSTR, PWSTR, w},
};

fn utf16(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}
pub fn clock() -> (String, String) {
    let t = unsafe { GetLocalTime() };
    let day = [
        "воскресенье",
        "понедельник",
        "вторник",
        "среда",
        "четверг",
        "пятница",
        "суббота",
    ][t.wDayOfWeek as usize % 7];
    let month = [
        "",
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ][t.wMonth as usize % 13];
    (
        format!("{:02}:{:02}", t.wHour, t.wMinute),
        format!("{day}, {} {month}", t.wDay),
    )
}
pub fn battery() -> Option<(u8, bool)> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    (s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100)
        .then_some((s.BatteryLifePercent, s.ACLineStatus == 1))
}

pub fn focus() -> Option<bool> {
    // Same read-only quiet-hours state as the original. A missing or unknown state is ignored.
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryWnfStateData(
            name: *const u64,
            kind: usize,
            scope: usize,
            stamp: *mut u32,
            data: *mut u32,
            size: *mut u32,
        ) -> i32;
    }
    let (mut stamp, mut result, mut size) = (0, 0, 4);
    let status = unsafe {
        NtQueryWnfStateData(
            &0x0D83063EA3BF1C75,
            0,
            0,
            &mut stamp,
            &mut result,
            &mut size,
        )
    };
    (status == 0 && size == 4).then_some(result != 0)
}
pub fn reduce_motion() -> bool {
    let mut enabled = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    !enabled.as_bool()
}

fn monitor_info(handle: HMONITOR) -> Option<MONITORINFOEXW> {
    let mut d = MONITORINFOEXW::default();
    d.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    unsafe { GetMonitorInfoW(handle, &mut d.monitorInfo) }
        .as_bool()
        .then_some(d)
}
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn collect(
        handle: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        if let Some(d) = monitor_info(handle) {
            let (mut dx, mut dy) = (96, 96);
            unsafe {
                let _ = GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            }
            let r = d.monitorInfo.rcMonitor;
            let area = d.monitorInfo.rcWork;
            let id = utf16(&d.szDevice);
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            let number = id.trim_start_matches(r"\\.\DISPLAY");
            let name = format!("Экран {number} · {width}×{height}");
            let display = Monitor {
                id,
                name,
                primary: d.monitorInfo.dwFlags & 1 != 0,
                left: r.left,
                top: r.top,
                width,
                height,
                dpi: dx.max(48),
                work_area: (
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                ),
            };
            unsafe { &mut *(data.0 as *mut Vec<Monitor>) }.push(display);
        }
        BOOL(1)
    }
    let mut out = Vec::<Monitor>::new();
    // The callback is synchronous and never retains the pointer.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM((&mut out as *mut Vec<Monitor>) as isize),
        );
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    if out.is_empty() {
        let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        out.push(Monitor {
            primary: true,
            width,
            height,
            work_area: (0, 0, width, height),
            dpi: 96,
            ..Default::default()
        });
    }
    out
}
fn covers_monitor(style: u32, window: RECT, monitor: RECT) -> bool {
    // Maximized windows can extend past the desktop because of the invisible resize border.
    // Borderless F11 windows may retain WS_MAXIMIZE, so the style alone isn't enough.
    let framed = (style & WS_CAPTION.0) == WS_CAPTION.0 || (style & WS_THICKFRAME.0) != 0;
    if framed && style & WS_MAXIMIZE.0 != 0 {
        return false;
    }
    window.left <= monitor.left
        && window.right >= monitor.right
        && window.top <= monitor.top
        && window.bottom >= monitor.bottom
}
pub fn foreground(own: HWND) -> (String, bool) {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null()
            || hwnd == own
            || hwnd == GetShellWindow()
            || hwnd == GetDesktopWindow()
            || (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0) != 0
        {
            return Default::default();
        }
        let mut class = [0; 128];
        GetClassNameW(hwnd, &mut class);
        if matches!(
            utf16(&class).as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "XamlExplorerHostIslandWindow"
        ) {
            return Default::default();
        }
        let Some(m) = monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)) else {
            return Default::default();
        };
        let mut r = RECT::default();
        let b = m.monitorInfo.rcMonitor;
        let full = GetWindowRect(hwnd, &mut r).is_ok()
            && covers_monitor(GetWindowLongW(hwnd, GWL_STYLE) as u32, r, b);
        (utf16(&m.szDevice), full)
    }
}

// The live WPF and Rust hosts share a title, including with our own preview.
pub(super) fn live_island() -> Option<RECT> {
    let mut after = None;
    unsafe {
        while let Ok(hwnd) = FindWindowExW(None, after, PCWSTR::null(), w!("Dynamic Island")) {
            after = Some(hwnd);
            if process_id(hwnd) == std::process::id() || !IsWindowVisible(hwnd).as_bool() {
                continue;
            }
            let mut class = [0; 128];
            GetClassNameW(hwnd, &mut class);
            let name = utf16(&class);
            let mut r = RECT::default();
            if (name == "DynamicIsland.Rust.Overlay"
                || name.starts_with("HwndWrapper[DynamicIsland;"))
                && GetWindowRect(hwnd, &mut r).is_ok()
            {
                return Some(r);
            }
        }
    }
    None
}

pub fn processes() -> HashMap<u32, String> {
    let mut list = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return list;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snapshot, &mut entry).is_ok();
        while ok {
            let exe = utf16(&entry.szExeFile);
            list.insert(entry.th32ProcessID, without_exe(&exe).to_owned());
            ok = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    list
}
pub fn obs_running() -> bool {
    processes()
        .values()
        .any(|s| matches!(s.to_ascii_lowercase().as_str(), "obs" | "obs64" | "obs32"))
}

fn windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            unsafe { &mut *(data.0 as *mut Vec<HWND>) }.push(hwnd);
        }
        BOOL(1)
    }
    let mut list = Vec::<HWND>::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            LPARAM((&mut list as *mut Vec<HWND>) as isize),
        );
    }
    list
}
fn title(hwnd: HWND) -> String {
    let mut data = [0; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut data) } as usize;
    String::from_utf16_lossy(&data[..len])
}
fn process_id(hwnd: HWND) -> u32 {
    let mut id = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut id));
    }
    id
}

// A session can outlive its process. Do not display a new owner's icon after PID reuse.
pub(super) fn channel_path(pid: u32, name: &str) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut path = [0u16; 1024];
    let mut n = path.len() as u32;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(path.as_mut_ptr()),
            &mut n,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
    }
    let path = PathBuf::from(std::ffi::OsString::from_wide(&path[..n as usize]));
    path.file_stem()?
        .to_str()?
        .eq_ignore_ascii_case(name)
        .then_some(path)
}
fn without_exe(name: &str) -> &str {
    if let Some((stem, ext)) = name.rsplit_once('.')
        && ext.eq_ignore_ascii_case("exe")
    {
        stem
    } else {
        name
    }
}

// Windows exposes packaged apps by AppUserModelID and desktop players by executable or
// Start menu shortcut. Cache only the most recent shell lookup per worker COM apartment.
#[derive(Default)]
struct AppLink {
    id: String,
    label: String,
    target: String,
}
thread_local! {static LINK:RefCell<AppLink>=RefCell::new(AppLink::default());}

fn app_path(source: &str) -> Option<String> {
    (!source.is_empty()
        && source.chars().count() <= 512
        && !matches!(source, "." | "..")
        && source
            .chars()
            .all(|c| c.is_alphanumeric() || "._!- {}()".contains(c)))
    .then(|| format!(r"shell:AppsFolder\{source}"))
}

fn app_link(source: &str) -> AppLink {
    let mut link = AppLink {
        id: source.to_owned(),
        ..Default::default()
    };
    let Some(path) = app_path(source) else {
        return link;
    };
    unsafe {
        let Ok(item): windows::core::Result<IShellItem2> =
            SHCreateItemFromParsingName(&HSTRING::from(path), None)
        else {
            return link;
        };
        let take = |s: PWSTR| {
            let result = s.to_string().unwrap_or_default();
            CoTaskMemFree(Some(s.as_ptr().cast()));
            result
        };
        if let Ok(text) = item.GetDisplayName(SIGDN_NORMALDISPLAY) {
            link.label = take(text);
        }
        // PKEY_Link_TargetParsingPath
        let key = PROPERTYKEY {
            fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
            pid: 2,
        };
        if let Ok(text) = item.GetString(&key) {
            link.target = take(text);
        }
    }
    link
}

fn with_link<T>(source: &str, f: impl FnOnce(&AppLink) -> T) -> T {
    LINK.with_borrow_mut(|link| {
        if link.id != source {
            *link = app_link(source);
        }
        f(link)
    })
}

pub fn player_name(source: &str) -> String {
    let name = with_link(source, |link| link.label.clone());
    if !name.is_empty() {
        return name;
    }
    let id = source.to_ascii_lowercase();
    for (key, name) in [
        ("spotify", "Spotify"),
        ("chrome", "Chrome"),
        ("msedge", "Microsoft Edge"),
        ("microsoftedge", "Microsoft Edge"),
        ("firefox", "Firefox"),
        ("telegram", "Telegram"),
        ("vlc", "VLC"),
        ("brave", "Brave"),
        ("yandexmusic", "Яндекс Музыка"),
        ("music.ui", "Медиаплеер"),
        ("zunemusic", "Медиаплеер"),
        ("opera", "Opera"),
        ("discord", "Discord"),
    ] {
        if id.contains(key) {
            return name.to_string();
        }
    }
    let label = source
        .split(['!', '_'])
        .next()
        .map(without_exe)
        .unwrap_or_default();
    label
        .rsplit(['.', '\\', '/'])
        .next()
        .unwrap_or(label)
        .to_owned()
}
pub fn belongs(source: &str, name: &str) -> bool {
    if source.is_empty() || name.is_empty() {
        return false;
    }
    let base = source.rsplit(['\\', '/']).next().unwrap_or_default();
    let n = without_exe(name);
    if without_exe(base).eq_ignore_ascii_case(n) {
        return true;
    }
    // Explicit fallbacks only. A substring test would match e.g. "edge" to "msedgewebview2".
    let s = base.to_ascii_lowercase();
    let app = s.split(['_', '!']).next().unwrap_or_default();
    match n.to_ascii_lowercase().as_str() {
        "msedge" => matches!(
            app,
            "mse" | "microsoftedge" | "microsoft.microsoftedge" | "msedge"
        ),
        "music.ui" | "microsoft.media.player" => app == "microsoft.zunemusic",
        "browser" => matches!(app, "yandex" | "yandex.browser" | "yandexbrowser"),
        "yandex music" => matches!(app, "yandexmusic" | "yandex.music"),
        "spotify" => matches!(app, "spotifyab.spotifymusic" | "spotify"),
        "telegram" => matches!(
            app,
            "telegrammessengerllp.telegramdesktop" | "telegramdesktop"
        ),
        "chrome" => app == "chrome" || app.starts_with("chrome."),
        _ => false,
    }
}

pub(super) fn owns(source: &str, pid: u32, name: &str) -> bool {
    if source.is_empty() || pid == 0 {
        return false;
    }
    if belongs(source, name) {
        return true;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetApplicationUserModelId(process: HANDLE, len: *mut u32, id: *mut u16) -> i32;
    }
    with_link(source, |link| unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let path_matches = !link.target.is_empty()
            && QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_FORMAT(0),
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok()
            && utf16(&buf).eq_ignore_ascii_case(&link.target);
        len = buf.len() as u32;
        let yes = path_matches
            || (GetApplicationUserModelId(handle, &mut len, buf.as_mut_ptr()) == 0
                && utf16(&buf).eq_ignore_ascii_case(source));
        let _ = CloseHandle(handle);
        yes
    })
}

pub fn source_windows(source: &str) -> Vec<HWND> {
    if source.is_empty() {
        return Vec::new();
    }
    let p = processes();
    let mut matches = HashMap::new();
    windows()
        .into_iter()
        .filter(|&w| {
            if unsafe { GetWindow(w, GW_OWNER) }.is_ok()
                || unsafe { GetWindowLongW(w, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW.0 != 0
            {
                return false;
            }
            let pid = process_id(w);
            *matches
                .entry(pid)
                .or_insert_with(|| p.get(&pid).is_some_and(|n| owns(source, pid, n)))
        })
        .collect()
}
pub fn activate(source: &str, track: &str) {
    let needle = track.to_lowercase();
    let mut found = None;
    for w in source_windows(source) {
        let text = title(w);
        if text.is_empty() {
            continue;
        }
        if !needle.is_empty() && text.to_lowercase().contains(&needle) {
            found = Some(w);
            break;
        }
        found.get_or_insert(w);
    }
    if let Some(hwnd) = found {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    } else if let Some(path) = app_path(source) {
        open(path);
    }
}
pub fn open(s: impl AsRef<std::ffi::OsStr>) -> bool {
    let arg = HSTRING::from(s.as_ref());
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &arg,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
        .0 as isize
            > 32
    }
}
pub fn open_folder(path: &Path) {
    if let Some(parent) = path.parent()
        && parent.is_dir()
    {
        let id = unsafe { ILCreateFromPathW(&HSTRING::from(path.as_os_str())) };
        if !id.is_null() {
            let selected = unsafe { SHOpenFolderAndSelectItems(id, None, 0) };
            unsafe {
                ILFree(Some(id));
            }
            if selected.is_ok() {
                return;
            }
        }
        open(parent);
    }
}

pub(super) fn downloads_path() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DONT_VERIFY, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.as_ptr().cast()));
        s.map(PathBuf::from)
    }
}
pub(super) fn operations() -> Vec<Activity> {
    let mut result = Vec::new();
    let mut names = None;
    for hwnd in windows() {
        let mut class = [0; 96];
        unsafe {
            GetClassNameW(hwnd, &mut class);
        }
        if !matches!(
            utf16(&class).as_str(),
            "OperationStatusWindow" | "#32770" | "WinRAR"
        ) {
            continue;
        }
        let text = title(hwnd);
        if text.contains('%')
            && let Some(name) = names.get_or_insert_with(processes).get(&process_id(hwnd))
            && let Some(task) = activity::caption(name, &text)
        {
            result.push(task);
        }
    }
    result
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    Disconnected,
    Wifi,
    Wired,
    Mobile,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub name: String,
    pub link: Link,
    pub online: bool,
    pub vpn: Vec<String>,
}
pub fn network() -> Network {
    let mut state = Network::default();
    if let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() {
        state.name = profile.ProfileName().unwrap_or_default().to_string_lossy();
        state.link = if profile.IsWlanConnectionProfile().unwrap_or(false) {
            Link::Wifi
        } else if profile.IsWwanConnectionProfile().unwrap_or(false) {
            Link::Mobile
        } else {
            Link::Wired
        };
        state.online = profile.GetNetworkConnectivityLevel().ok()
            == Some(NetworkConnectivityLevel::InternetAccess);
    }
    unsafe {
        let mut table = null_mut();
        if GetIfTable2(&mut table) == ERROR_SUCCESS && !table.is_null() {
            let rows =
                std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            for row in rows {
                let description = utf16(&row.Description).to_ascii_lowercase();
                if row.OperStatus.0 == 1
                    && (matches!(row.Type, 23 | 53)
                        || ["vpn", "tap-", "wintun", "wireguard"]
                            .iter()
                            .any(|s| description.contains(s)))
                {
                    state.vpn.push(utf16(&row.Alias));
                }
            }
            FreeMibTable(table.cast());
        }
    }
    state.vpn.sort();
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn player_matching_does_not_claim_unrelated_processes() {
        assert!(belongs("Chrome.EXE", "chrome"));
        assert!(belongs(r"C:\Music\Player.exe", "Player"));
        assert!(belongs(
            "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
            "Music.UI"
        ));
        assert!(belongs(
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
            "Spotify"
        ));
        assert!(belongs("YandexMusic", "Yandex Music"));
        assert!(!belongs("YandexMusic", "browser"));
        assert!(!belongs("msedgewebview2.exe", "edge"));
        assert!(!belongs("chrome.exe", "rom"));
        assert!(!belongs("Spotify", "spot"));
        assert!(!belongs("", "chrome"));
    }
    #[test]
    fn shell_launch_is_limited_to_app_ids() {
        assert!(app_path("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic").is_some());
        for s in [
            "",
            "..",
            r"..\foo.exe",
            r"C:\demo.exe",
            "https://example.com",
            "file\0.exe",
        ] {
            assert!(app_path(s).is_none());
        }
    }
    #[test]
    fn borderless_fullscreen_is_distinct_from_a_maximized_window() {
        let monitor = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let window = RECT {
            left: -1927,
            top: -7,
            right: 7,
            bottom: 1087,
        };
        assert!(covers_monitor(WS_POPUP.0, monitor, monitor));
        assert!(covers_monitor(WS_MAXIMIZE.0, window, monitor));
        assert!(!covers_monitor(
            WS_MAXIMIZE.0 | WS_CAPTION.0,
            window,
            monitor
        ));
        assert!(!covers_monitor(
            WS_MAXIMIZE.0 | WS_THICKFRAME.0,
            window,
            monitor
        ));
        assert!(!covers_monitor(
            0,
            RECT {
                bottom: 1040,
                ..monitor
            },
            monitor
        ));
    }
}
