//! Downloads and file hashes. The HTTPS connection itself comes from the platform (os::get).

use crate::{ctx, os, Result};
use sha2::{Digest, Sha256, Sha512};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

pub const USER_AGENT: &str = concat!("PeegBrowser/", env!("CARGO_PKG_VERSION"), " (+https://github.com/EMBoots/peeg-browser)");

/// GET a URL as text.
pub fn get_text(url: &str) -> Result<String> {
    let mut r = os::get(url)?;
    let mut s = String::new();
    r.read_to_string(&mut s).map_err(|e| format!("can't read {url}: {e}"))?;
    Ok(s)
}

/// Download `url` to `dest`, calling `progress(done, total)` about twice a second.
pub fn download(url: &str, dest: &Path, mut progress: impl FnMut(u64, Option<u64>)) -> Result<()> {
    if let Some(dir) = dest.parent() {
        ctx(fs::create_dir_all(dir), || format!("can't create {}", dir.display()))?;
    }
    let mut reader = os::get(url)?;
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
