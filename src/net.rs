//! Downloads (WinHTTP: Windows' HTTPS client, honours the system proxy), file hashes, and
//! Authenticode signature checks (WinVerifyTrust), all in-process.

use crate::{ctx, Result};
use sha2::{Digest, Sha256, Sha512};
use std::ffi::{c_void, OsStr};
use std::fs;
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, Instant};

const USER_AGENT: &str = concat!("PeegBrowser/", env!("CARGO_PKG_VERSION"), " (+https://github.com/EMBoots/peeg-browser)");

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// An open HTTPS GET response. Redirects are followed by WinHTTP.
struct Response {
    session: *mut c_void,
    connect: *mut c_void,
    request: *mut c_void,
    pub length: Option<u64>,
}

impl Drop for Response {
    fn drop(&mut self) {
        use windows_sys::Win32::Networking::WinHttp::WinHttpCloseHandle;
        unsafe {
            for h in [self.request, self.connect, self.session] {
                if !h.is_null() {
                    WinHttpCloseHandle(h);
                }
            }
        }
    }
}

impl Read for Response {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use windows_sys::Win32::Networking::WinHttp::WinHttpReadData;
        let mut n = 0u32;
        let want = buf.len().min(u32::MAX as usize) as u32;
        if unsafe { WinHttpReadData(self.request, buf.as_mut_ptr() as *mut c_void, want, &mut n) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(n as usize)
    }
}

fn get(url: &str) -> Result<Response> {
    use windows_sys::Win32::Networking::WinHttp::*;

    let rest = url.strip_prefix("https://").ok_or_else(|| format!("not an https address: {url}"))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().map_err(|_| format!("bad address: {url}"))?),
        None => (hostport, 443),
    };
    let fail = |what: &str| format!("can't reach {host} ({what}: {})", std::io::Error::last_os_error());

    unsafe {
        let mut r = Response { session: std::ptr::null_mut(), connect: std::ptr::null_mut(), request: std::ptr::null_mut(), length: None };
        r.session = WinHttpOpen(wide(USER_AGENT).as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0);
        if r.session.is_null() {
            return Err(fail("open"));
        }
        WinHttpSetTimeouts(r.session, 20_000, 20_000, 30_000, 60_000);
        r.connect = WinHttpConnect(r.session, wide(host).as_ptr(), port, 0);
        if r.connect.is_null() {
            return Err(fail("connect"));
        }
        r.request = WinHttpOpenRequest(r.connect, wide("GET").as_ptr(), wide(path).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
        if r.request.is_null() {
            return Err(fail("request"));
        }
        if WinHttpSendRequest(r.request, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 {
            return Err(fail("send"));
        }
        if WinHttpReceiveResponse(r.request, std::ptr::null_mut()) == 0 {
            return Err(fail("response"));
        }
        let query_num = |level: u32| -> Option<u64> {
            let mut v = 0u32;
            let mut len = 4u32;
            let ok = WinHttpQueryHeaders(r.request, level | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), &mut v as *mut u32 as *mut c_void, &mut len, std::ptr::null_mut());
            (ok != 0).then_some(v as u64)
        };
        let status = query_num(WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
        if status != 200 {
            return Err(format!("{url} returned HTTP {status}"));
        }
        r.length = query_num(WINHTTP_QUERY_CONTENT_LENGTH);
        Ok(r)
    }
}

/// GET a URL as text.
pub fn get_text(url: &str) -> Result<String> {
    let mut r = get(url)?;
    let mut s = String::new();
    r.read_to_string(&mut s).map_err(|e| format!("can't read {url}: {e}"))?;
    Ok(s)
}

/// Download `url` to `dest`, calling `progress(done, total)` about twice a second.
pub fn download(url: &str, dest: &Path, mut progress: impl FnMut(u64, Option<u64>)) -> Result<()> {
    if let Some(dir) = dest.parent() {
        ctx(fs::create_dir_all(dir), || format!("can't create {}", dir.display()))?;
    }
    let mut reader = get(url)?;
    let total = reader.length;
    let part = dest.with_extension("part");
    let mut out = ctx(fs::File::create(&part), || format!("can't write {}", part.display()))?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    let mut last = Instant::now();
    progress(0, total);
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(out);
                let _ = fs::remove_file(&part);
                return Err(format!("download interrupted: {e}"));
            }
        };
        ctx(out.write_all(&buf[..n]), || "can't save the download".into())?;
        done += n as u64;
        if last.elapsed() > Duration::from_millis(500) {
            progress(done, total);
            last = Instant::now();
        }
    }
    drop(out);
    if total.is_some_and(|t| t != done) {
        let _ = fs::remove_file(&part);
        return Err("download incomplete. Try again.".into());
    }
    progress(done, Some(done));
    let _ = fs::remove_file(dest);
    ctx(fs::rename(&part, dest), || "can't save the download".into())
}

/// Lowercase hex hash of a file. `algo` is "SHA256" or "SHA512".
pub fn file_hash(path: &Path, algo: &str) -> Result<String> {
    fn run<D: Digest>(mut f: fs::File) -> std::io::Result<String> {
        let mut h = D::new();
        let mut buf = vec![0u8; 1024 * 1024];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }
    let f = ctx(fs::File::open(path), || format!("can't read {}", path.display()))?;
    let r = match algo {
        "SHA512" => run::<Sha512>(f),
        _ => run::<Sha256>(f),
    };
    ctx(r, || format!("can't read {}", path.display()))
}

/// Check a file's Authenticode signature with Windows (WinVerifyTrust): it must be valid,
/// and the signing certificate's organization must be `org`.
pub fn verify_signature(path: &Path, org: &str) -> Result<()> {
    use windows_sys::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_ATTR_TYPE};
    use windows_sys::Win32::Security::WinTrust::*;

    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut file: WINTRUST_FILE_INFO = std::mem::zeroed();
        file.cbStruct = std::mem::size_of::<WINTRUST_FILE_INFO>() as u32;
        file.pcwszFilePath = wide.as_ptr();

        let mut data: WINTRUST_DATA = std::mem::zeroed();
        data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_NONE;
        data.dwUnionChoice = WTD_CHOICE_FILE;
        data.Anonymous.pFile = &mut file;
        data.dwStateAction = WTD_STATEACTION_VERIFY;

        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let status = WinVerifyTrust(std::ptr::null_mut(), &mut action, &mut data as *mut _ as *mut _);

        let mut signer_org = String::new();
        if status == 0 {
            let prov = WTHelperProvDataFromStateData(data.hWVTStateData);
            if !prov.is_null() {
                let sgnr = WTHelperGetProvSignerFromChain(prov, 0, 0, 0);
                if !sgnr.is_null() && !(*sgnr).pasCertChain.is_null() {
                    let cert = (*(*sgnr).pasCertChain).pCert;
                    let oid = b"2.5.4.10\0"; // organization name
                    let mut buf = [0u16; 256];
                    let n = CertGetNameStringW(cert, CERT_NAME_ATTR_TYPE, 0, oid.as_ptr() as *const _, buf.as_mut_ptr(), buf.len() as u32);
                    if n > 1 {
                        signer_org = String::from_utf16_lossy(&buf[..n as usize - 1]);
                    }
                }
            }
        }
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(std::ptr::null_mut(), &mut action, &mut data as *mut _ as *mut _);

        if status != 0 {
            return Err(format!("the download isn't validly signed (code {:#x})", status as u32));
        }
        if signer_org != org {
            return Err(format!("the download is signed by \"{signer_org}\", not {org}"));
        }
    }
    Ok(())
}

/// Find `"key": "value"` in a JSON text and return the value (strings only).
/// Enough for the few fields Peeg reads from Mozilla and GitHub.
pub fn json_str(json: &str, key: &str) -> Option<String> {
    json_strs(json, key).into_iter().next()
}

/// Every string value of `key` in a JSON text, in order.
pub fn json_strs(json: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    let mut out = Vec::new();
    let mut rest = json;
    while let Some(i) = rest.find(&needle) {
        rest = &rest[i + needle.len()..];
        let after = rest.trim_start();
        let Some(after) = after.strip_prefix(':') else { continue };
        let after = after.trim_start();
        let Some(body) = after.strip_prefix('"') else { continue };
        let mut val = String::new();
        let mut chars = body.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next() {
                    Some('n') => val.push('\n'),
                    Some('t') => val.push('\t'),
                    Some(o) => val.push(o),
                    None => break,
                },
                c => val.push(c),
            }
        }
        out.push(val);
    }
    out
}

/// Escape a string for a JSON value.
pub fn json_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => {}
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_fields() {
        let j = r#"{"LATEST_FIREFOX_VERSION": "162.0.2", "a":{"name":"x\"y"}, "name" : "z"}"#;
        assert_eq!(json_str(j, "LATEST_FIREFOX_VERSION").as_deref(), Some("162.0.2"));
        assert_eq!(json_strs(j, "name"), vec!["x\"y".to_string(), "z".to_string()]);
        assert_eq!(json_str(j, "missing"), None);
    }

    /// Network test: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn download_reports_size() {
        let url = "https://product-details.mozilla.org/1.0/firefox_versions.json";
        let dest = std::env::temp_dir().join("peeg-dl-test.json");
        let mut calls = Vec::new();
        download(url, &dest, |d, t| calls.push((d, t))).unwrap();
        let body = fs::read_to_string(&dest).unwrap();
        let _ = fs::remove_file(&dest);
        println!("progress calls: {calls:?}");
        assert!(json_str(&body, "LATEST_FIREFOX_VERSION").is_some());
        assert_eq!(calls.last().unwrap().1, Some(body.len() as u64));
        assert!(calls[0].1.is_some(), "Content-Length not read");
    }

    #[test]
    fn hashes() {
        let p = std::env::temp_dir().join("peeg-hash-test.txt");
        fs::write(&p, b"abc").unwrap();
        assert_eq!(file_hash(&p, "SHA256").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let _ = fs::remove_file(&p);
    }
}
