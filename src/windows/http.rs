//! System TLS and proxy settings via WinHTTP. No network calls on the window thread.
use crate::lyrics::Request;
use serde_json::Value;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows::{
    Win32::Networking::WinHttp::*,
    core::{HSTRING, PCWSTR, w},
};

struct Handle(*mut c_void);
impl Handle {
    fn wrap(raw: *mut c_void) -> Result<Self, String> {
        if raw.is_null() {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
pub fn json(url: &str) -> Option<Value> {
    request(
        Request {
            url,
            referer: "",
            jwt: "",
            body: None,
        },
        &|| false,
    )
}
pub fn request(r: Request<'_>, cancel: &dyn Fn() -> bool) -> Option<Value> {
    if cancel() {
        return None;
    }
    let result = fetch(r.clone(), 4 * 1024 * 1024, |_| !cancel());
    let bytes = match result {
        Ok(bytes) => bytes,
        Err(reason) if r.body.is_none() && transient(&reason) => {
            for _ in 0..15 {
                if cancel() {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if cancel() {
                return None;
            }
            fetch(r, 4 * 1024 * 1024, |_| !cancel()).ok()?
        }
        Err(_) => return None,
    };
    if cancel() {
        None
    } else {
        serde_json::from_slice(&bytes).ok()
    }
}
fn transient(reason: &str) -> bool {
    if reason.starts_with("HTTP ") {
        return matches!(
            reason,
            "HTTP 408" | "HTTP 500" | "HTTP 502" | "HTTP 503" | "HTTP 504"
        );
    }
    // WinHTTP timeout, disconnected endpoint, name resolution and connection failures.
    ["0x80072EE2", "0x80072EFE", "0x80072EE7", "0x80072EFD"]
        .iter()
        .any(|code| reason.contains(code))
}
pub fn fetch(
    req: Request<'_>,
    cap: usize,
    mut progress: impl FnMut(u64) -> bool,
) -> Result<Vec<u8>, String> {
    let (host, path) = req
        .url
        .strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
        .ok_or("Требуется HTTPS")?;
    if host.is_empty()
        || !host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
        || [path, req.jwt, req.referer]
            .iter()
            .any(|s| s.contains(['\r', '\n', '\0']))
    {
        return Err("Некорректный запрос".into());
    }
    let agent = HSTRING::from(if req.referer.is_empty() {
        concat!("DynamicIsland/", env!("CARGO_PKG_VERSION"))
    } else {
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36"
    });
    let host = HSTRING::from(host);
    let path = HSTRING::from(format!("/{path}"));
    let verb = if req.body.is_some() {
        w!("POST")
    } else {
        w!("GET")
    };
    let mut headers = String::new();
    if req.body.is_some() {
        headers.push_str("Content-Type: application/json\r\n");
    }
    if !req.jwt.is_empty() {
        headers += &format!("Authorization: Bearer {}\r\n", req.jwt);
    }
    if !req.referer.is_empty() {
        headers += &format!("Referer: {}\r\n", req.referer);
    }
    let headers: Vec<u16> = headers.encode_utf16().collect();
    let body = req.body.unwrap_or_default();
    let len = body.len() as u32;
    let error = |e: windows::core::Error| e.to_string();
    let start = Instant::now();
    // Each handle outlives its children. Buffers stay alive for these synchronous calls.
    unsafe {
        let session = Handle::wrap(WinHttpOpen(
            &agent,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5500, 6500, 10000, 15000).map_err(error)?;
        let conn = Handle::wrap(WinHttpConnect(session.0, &host, 443, 0))?;
        let request = Handle::wrap(WinHttpOpenRequest(
            conn.0,
            verb,
            &path,
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let policy = if req.jwt.is_empty() {
            WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP
        } else {
            WINHTTP_OPTION_REDIRECT_POLICY_NEVER
        };
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&policy.to_ne_bytes()),
        )
        .map_err(error)?;
        let _ = WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DECOMPRESSION,
            Some(&3u32.to_ne_bytes()),
        );
        if !progress(0) {
            return Err("Отменено".into());
        }
        WinHttpSendRequest(
            request.0,
            (!headers.is_empty()).then_some(&headers),
            (!body.is_empty()).then_some(body.as_ptr().cast()),
            len,
            len,
            0,
        )
        .map_err(error)?;
        WinHttpReceiveResponse(request.0, null_mut()).map_err(error)?;
        let mut status = 0u32;
        let mut size = 4;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut size,
            null_mut(),
        )
        .map_err(error)?;
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        let mut result = Vec::new();
        let mut buf = vec![0u8; 65536];
        let deadline = Duration::from_secs(if cap > 8 * 1024 * 1024 { 900 } else { 35 });
        loop {
            if start.elapsed() > deadline || !progress(result.len() as u64) {
                return Err("Отменено".into());
            }
            let mut count = 0;
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut count,
            )
            .map_err(error)?;
            if count == 0 {
                break;
            }
            if result.len() + count as usize > cap {
                return Err("Превышен размер ответа".into());
            }
            result.extend_from_slice(&buf[..count as usize]);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_insecure_transport_or_invalid_headers_before_opening_connection() {
        for url in [
            "http://example.org/foo",
            "https://user@example.org/path",
            "https://example.org/\0foo",
        ] {
            let req = Request {
                url,
                referer: "",
                jwt: "",
                body: None,
            };
            assert!(fetch(req, 4096, |_| panic!("unexpected send")).is_err());
        }
        let req = Request {
            url: "https://example.org/test",
            referer: "",
            jwt: "foo\r\nextra: 1",
            body: None,
        };
        assert!(fetch(req, 4096, |_| panic!("unexpected send")).is_err());
        assert!(transient("HTTP 503"));
        assert!(!transient("HTTP 401"));
        assert!(!transient("HTTP 429"));
    }
}
