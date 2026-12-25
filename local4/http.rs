// Anonymous, synchronous WinHTTP requests, used only from the update worker.
// Never inherit credentials or cookies, log signed URLs or auto-follow redirects.
use std::{
    ffi::c_void,
    io,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::Networking::WinHttp::*;

type R<T> = Result<T, String>;
const INVALID: &str = "Недопустимый адрес источника обновлений.";
const BAD: &str = "Некорректный ответ сервера обновлений.";
const TOO_BIG: &str = "Размер загрузки превышает допустимый.";
const ASSETS: &str = "release-assets.githubusercontent.com";
const MAX_URL: usize = 16_384;
const WAIT: i32 = 30_000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn address(url: &str, redirected: bool) -> R<(&str, &str)> {
    if url.len() > MAX_URL || !url.bytes().all(|c| c.is_ascii_graphic())
        || url.contains(['#', '\\', '"', '<', '>']) {
        return Err(INVALID.into());
    }
    let rest = url.strip_prefix("https://").ok_or(INVALID)?;
    let (host, path) = rest.split_at(rest.find('/').ok_or(INVALID)?);
    let route = path.split('?').next().ok_or(INVALID)?;
    if route.contains("//") || route.split('/').any(|p| p == "." || p == "..")
        || !route.bytes().all(|c| c.is_ascii_alphanumeric() || b"/-._~".contains(&c)) {
        return Err(INVALID.into());
    }
    // A redirect URL may contain a signed query. Never reinterpret or re-encode
    // it, and never allow it to choose a different site, port or protocol.
    let allowed = if redirected {
        host == ASSETS && route.len() > 1
    } else {
        match host {
            "api.github.com" => route.starts_with("/repos/HuhDept/WinRust/")
                || route.starts_with("/repos/Shadow1816/WinRust-Minimal/"),
            "github.com" => route.starts_with("/Shadow1816/WinRust-Minimal/releases/download/")
                || route.starts_with("/HuhDept/WinRust/releases/download/"),
            _ => false,
        }
    };
    if !allowed { return Err(INVALID.into()); }
    Ok((host, path))
}

struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> R<Self> {
        if raw.is_null() { return Err(network()); }
        Ok(Self(raw))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0); }
    }
}

fn network() -> String {
    format!("Сбой HTTPS при проверке обновления. {}", io::Error::last_os_error())
}
fn check(ok: i32) -> R<()> {
    if ok == 0 { Err(network()) } else { Ok(()) }
}

fn status(req: &Handle) -> R<u32> {
    let mut code = 0u32;
    let mut len = 4;
    check(unsafe {
        WinHttpQueryHeaders(req.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(), (&mut code as *mut u32).cast(), &mut len, null_mut())
    })?;
    if len != 4 { return Err(BAD.into()); }
    Ok(code)
}

fn header(req: &Handle, field: u32) -> R<Option<String>> {
    let mut v = vec![0u16; MAX_URL + 1];
    let capacity = v.len() * 2;
    let mut len = capacity as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(req.0, field, null(), v.as_mut_ptr().cast(), &mut len, null_mut())
    };
    if ok == 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(ERROR_WINHTTP_HEADER_NOT_FOUND as i32) {
            return Ok(None);
        }
        return Err(format!("Не удалось прочитать заголовок HTTPS. {e}"));
    }
    if len % 2 != 0 || len as usize >= capacity { return Err(BAD.into()); }
    Ok(Some(String::from_utf16(&v[..len as usize / 2]).map_err(|_| BAD)?))
}

fn body(req: &Handle, max: usize) -> R<Vec<u8>> {
    let expected = header(req, WINHTTP_QUERY_CONTENT_LENGTH)?
        .map(|s| s.parse::<usize>().map_err(|_| BAD)).transpose()?;
    if expected.is_some_and(|n| n > max) { return Err(TOO_BIG.into()); }
    let mut data = Vec::new();
    let mut buf = [0u8; 32 * 1024];
    let start = Instant::now();
    loop {
        if start.elapsed() > Duration::from_secs(240) {
            return Err("Истекло время загрузки обновления.".into());
        }
        let mut got = 0u32;
        check(unsafe {
            WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut got)
        })?;
        let n = got as usize;
        if n == 0 { break; }
        if n > buf.len() || n > max - data.len() { return Err(TOO_BIG.into()); }
        data.try_reserve(n).map_err(|_| TOO_BIG)?;
        data.extend_from_slice(&buf[..n]);
    }
    if data.is_empty() || expected.is_some_and(|n| n != data.len()) {
        return Err(BAD.into());
    }
    Ok(data)
}

pub(super) fn get(url: &str, max: usize) -> R<Option<Vec<u8>>> {
    if max == 0 { return Err(TOO_BIG.into()); }
    address(url, false)?;
    let session = Handle::new(unsafe {
        WinHttpOpen(wide("WinRust-Minimal/4").as_ptr(), WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(), null(), 0)
    })?;
    check(unsafe { WinHttpSetTimeouts(session.0, WAIT, WAIT, WAIT, WAIT) })?;
    let mut target = url.to_owned();
    for redirected in [false, true] {
        let (host, path) = address(&target, redirected)?;
        let connection = Handle::new(unsafe {
            WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0)
        })?;
        let req = Handle::new(unsafe {
            WinHttpOpenRequest(connection.0, wide("GET").as_ptr(), wide(path).as_ptr(),
                null(), null(), null_mut(), WINHTTP_FLAG_SECURE | WINHTTP_FLAG_ESCAPE_DISABLE_QUERY)
        })?;
        let mut disabled = WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES
            | WINHTTP_DISABLE_REDIRECTS;
        check(unsafe {
            WinHttpSetOption(req.0, WINHTTP_OPTION_DISABLE_FEATURE,
                (&mut disabled as *mut u32).cast(), 4)
        })?;
        let headers = if host == "api.github.com" {
            wide("Accept: application/vnd.github+json\r\nAccept-Encoding: identity\r\n")
        } else {
            wide("Accept: application/octet-stream\r\nAccept-Encoding: identity\r\n")
        };
        check(unsafe {
            WinHttpSendRequest(req.0, headers.as_ptr(), (headers.len() - 1) as u32,
                null_mut(), 0, 0, 0)
        })?;
        check(unsafe { WinHttpReceiveResponse(req.0, null_mut()) })?;
        match status(&req)? {
            200 => return body(&req, max).map(Some),
            404 => return Ok(None),
            301 | 302 | 303 | 307 | 308 if !redirected && host == "github.com" => {
                target = header(&req, WINHTTP_QUERY_LOCATION)?.ok_or(INVALID)?;
            }
            403 | 429 => return Err("GitHub ограничил доступ. Повторю проверку позже.".into()),
            code => return Err(format!("Сервер обновлений вернул HTTP {code}.")),
        }
    }
    Err(INVALID.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_sources_and_asset_redirects() {
        for u in [
            "https://api.github.com/repos/HuhDept/WinRust/git/ref/tags/v0.8.9",
            "https://api.github.com/repos/Shadow1816/WinRust-Minimal/releases?per_page=3",
            "https://github.com/Shadow1816/WinRust-Minimal/releases/download/v0.8.9/minimal.exe",
            "https://github.com/HuhDept/WinRust/releases/download/v0.8.9/manifest.txt",
        ] {
            assert!(address(u, false).is_ok());
            assert!(address(u, true).is_err());
        }
        let signed = "https://release-assets.githubusercontent.com/github-production-release-asset/42/7-8?sig=AB%2FC%3D&se=2026-01-02T03%3A04%3A05Z";
        assert!(address(signed, false).is_err());
        assert_eq!(address(signed, true).unwrap().1, &signed[8+ASSETS.len()..]);
        for u in [
            "http://api.github.com/repos/HuhDept/WinRust/a",
            "https://api.github.com@elsewhere.test/repos/HuhDept/WinRust/a",
            "https://user@release-assets.githubusercontent.com/obj",
            "https://release-assets.githubusercontent.com.test/obj",
            "https://release-assets.githubusercontent.com:8443/obj",
            "https://api.github.com/repos/HuhDept/WinRust-fork/releases",
            "https://api.github.com/repos/HuhDept/WinRust/../private",
            "https://api.github.com/repos/HuhDept/WinRust/%2E%2E/private",
            "https://github.com/other/example/releases/download/v0.8.9/file",
            "https://release-assets.githubusercontent.com/a?a=1\r\nAuthorization:test",
            "https://release-assets.githubusercontent.com/a\0b",
        ] {
            assert!(address(u, false).is_err());
            assert!(address(u, true).is_err());
        }
    }
}
