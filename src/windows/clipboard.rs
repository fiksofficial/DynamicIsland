use std::{mem::size_of, ptr};
use windows::{
    Win32::{
        Foundation::*,
        System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
    },
    core::Result,
};

pub(super) fn copy(hwnd: HWND, s: &str) -> Result<()> {
    let data: Vec<u16> = s.encode_utf16().chain([0]).collect();
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, data.len() * size_of::<u16>())?;
        let out = GlobalLock(mem);
        if out.is_null() {
            let _ = GlobalFree(Some(mem));
            return Err(windows::core::Error::from_hresult(E_OUTOFMEMORY));
        }
        ptr::copy_nonoverlapping(data.as_ptr(), out.cast(), data.len());
        let _ = GlobalUnlock(mem);
        let result = OpenClipboard(Some(hwnd)).and_then(|_| {
            let result = EmptyClipboard().and_then(|_| {
                SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(mem.0))).map(|_| ())
            });
            let _ = CloseClipboard();
            result
        });
        if result.is_err() {
            let _ = GlobalFree(Some(mem));
        }
        result
    }
}

/// Read only on paste into the focused city field. At most 80 surrogate pairs.
pub(super) fn paste(hwnd: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT.0 as u32)
            .ok()
            .and_then(|handle| {
                let mem = HGLOBAL(handle.0);
                let len = (GlobalSize(mem) / size_of::<u16>()).min(160);
                let ptr = GlobalLock(mem).cast::<u16>();
                if ptr.is_null() {
                    return None;
                }
                let data = std::slice::from_raw_parts(ptr, len);
                let text = char::decode_utf16(data.iter().copied().take_while(|&w| w != 0))
                    .filter_map(std::result::Result::ok)
                    .collect();
                let _ = GlobalUnlock(mem);
                Some(text)
            });
        let _ = CloseClipboard();
        text
    }
}
