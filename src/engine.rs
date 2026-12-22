//! The Firefox engine: downloaded from Mozilla, checked (SHA-512 + Mozilla's signature),
//! unpacked into `engine.new`, then swapped in while the browser is closed.

use crate::net;
use crate::{apply_peeg_files, copy_dir, ctx, Layout, Result};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const PRODUCT_DETAILS: &str = "https://product-details.mozilla.org/1.0/firefox_versions.json";
const RELEASES: &str = "https://download-installer.cdn.mozilla.net/pub/firefox/releases";
/// Used by the installer for the first download; it redirects to the latest signed full installer.
pub const LATEST_SETUP_URL: &str = "https://download.mozilla.org/?product=firefox-latest-ssl&os=win64&lang=en-US";

/// Engine language. Override with PEEG_ENGINE_LANG (e.g. "de", "en-GB").
pub fn lang() -> String {
    env::var("PEEG_ENGINE_LANG").unwrap_or_else(|_| "en-US".into())
}

/// Firefox version of an engine folder, from its application.ini.
pub fn version_of(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join("application.ini")).ok()?;
    let mut in_app = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_app = line.eq_ignore_ascii_case("[App]");
        } else if in_app {
            if let Some(v) = line.strip_prefix("Version=") {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

pub fn installed_version(layout: &Layout) -> Option<String> {
    version_of(&layout.engine())
}

/// Latest Firefox release, from Mozilla's product-details service.
pub fn latest_version() -> Result<String> {
    let json = net::get_text(PRODUCT_DETAILS)?;
    net::json_str(&json, "LATEST_FIREFOX_VERSION").ok_or_else(|| "Mozilla's version list didn't include the latest Firefox".into())
}

fn setup_name(version: &str) -> String {
    format!("Firefox Setup {version}.exe")
}

pub fn setup_url(version: &str) -> String {
    format!("{RELEASES}/{version}/win64/{}/{}", lang(), setup_name(version).replace(' ', "%20"))
}

/// Check a Firefox installer: signed by Mozilla, and (when the version is known) matching
/// the SHA-512 Mozilla publishes for that release.
pub fn verify_setup(file: &Path, version: Option<&str>) -> Result<()> {
    net::verify_signature(file, "Mozilla Corporation")?;
    if let Some(v) = version {
        let sums = net::get_text(&format!("{RELEASES}/{v}/SHA512SUMS"))?;
        let want_path = format!("win64/{}/{}", lang(), setup_name(v));
        let want = sums
            .lines()
            .find_map(|l| {
                let (hash, path) = l.split_once(char::is_whitespace)?;
                (path.trim() == want_path).then(|| hash.trim().to_lowercase())
            })
            .ok_or("Mozilla's checksum list doesn't include this installer")?;
        if net::file_hash(file, "SHA512")? != want {
            return Err("the download is damaged (checksum mismatch). Try again.".into());
        }
    }
    Ok(())
}

/// Unpack a Firefox installer into `engine.new`. Returns the engine version.
pub fn stage_from_setup(setup: &Path, layout: &Layout) -> Result<String> {
    let extract = layout.root.join("engine.extract");
    let staged = layout.root.join("engine.new");
    let _ = fs::remove_dir_all(&extract);
    let _ = fs::remove_dir_all(&staged);
    let status = Command::new(setup)
        .arg(format!("/ExtractDir={}", extract.display()))
        .status()
        .map_err(|e| format!("can't unpack the engine: {e}"))?;
    let core = extract.join("core");
    if !status.success() || !core.join("firefox.exe").is_file() {
        let _ = fs::remove_dir_all(&extract);
        return Err("unpacking the engine failed".into());
    }
    ctx(fs::rename(&core, &staged), || "can't move the unpacked engine".into())?;
    let _ = fs::remove_dir_all(&extract);
    version_of(&staged).ok_or_else(|| "the unpacked engine has no version".into())
}

/// True once nothing is running from `engine\` (Windows won't rename a folder with open files).
pub fn engine_free(layout: &Layout) -> bool {
    let engine = layout.engine();
    if !engine.exists() {
        return true;
    }
    let probe = layout.root.join("engine.probe");
    if fs::rename(&engine, &probe).is_ok() {
        // Put it straight back; retry briefly if a virus scanner grabbed it in between.
        for _ in 0..50 {
            if fs::rename(&probe, &engine).is_ok() {
                return true;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    false
}

/// Wait up to `secs` for the browser to close.
pub fn wait_engine_free(layout: &Layout, secs: u64) -> bool {
    let start = Instant::now();
    loop {
        if engine_free(layout) {
            return true;
        }
        if start.elapsed() > Duration::from_secs(secs) {
            return false;
        }
        thread::sleep(Duration::from_millis(700));
    }
}

pub fn staged(layout: &Layout) -> Option<String> {
    version_of(&layout.root.join("engine.new"))
}

/// Move `engine.new` into place. The browser must be closed.
pub fn swap_in_staged(layout: &Layout) -> Result<()> {
    let engine = layout.engine();
    let staged = layout.root.join("engine.new");
    let old = layout.root.join("engine.old");
    if !staged.join("firefox.exe").is_file() {
        return Err("no engine update is waiting".into());
    }
    let _ = fs::remove_dir_all(&old);
    if engine.exists() && fs::rename(&engine, &old).is_err() {
        return Err("the browser is still running: close Peeg Browser and try again".into());
    }
    if let Err(e) = fs::rename(&staged, &engine) {
        let _ = fs::rename(&old, &engine); // put the old one back
        return Err(format!("can't move the new engine into place: {e}"));
    }
    let _ = fs::remove_dir_all(&old);
    apply_peeg_files(layout)?;
    Ok(())
}

/// Download, check and install the latest engine (first install, or `Peeg Tool engine install`).
pub fn install_latest(layout: &Layout, progress: impl FnMut(u64, Option<u64>)) -> Result<String> {
    let v = latest_version()?;
    let file = layout.updates_dir().join(format!("firefox-{v}-setup.exe"));
    net::download(&setup_url(&v), &file, progress)?;
    let r = install_from_setup(&file, Some(&v), layout);
    let _ = fs::remove_file(&file);
    r
}

/// Check and install from an already-downloaded Firefox installer.
pub fn install_from_setup(setup: &Path, version: Option<&str>, layout: &Layout) -> Result<String> {
    verify_setup(setup, version)?;
    let v = stage_from_setup(setup, layout)?;
    swap_in_staged(layout)?;
    Ok(v)
}

/// Where Firefox is installed on this PC, if anywhere (offline fallback).
pub fn find_installed_firefox() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(dir) = env::var("PEEG_FIREFOX_DIR") {
        candidates.push(PathBuf::from(dir));
    }
    for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Ok(base) = env::var(var) {
            candidates.push(Path::new(&base).join("Mozilla Firefox"));
        }
    }
    candidates.into_iter().find(|d| d.join("firefox.exe").is_file())
}

/// Copy the installed Firefox in as the engine (works offline).
pub fn copy_installed(layout: &Layout) -> Result<String> {
    let src = find_installed_firefox().ok_or("Firefox isn't installed on this PC")?;
    let staged = layout.root.join("engine.new");
    let _ = fs::remove_dir_all(&staged);
    ctx(copy_dir(&src, &staged), || format!("can't copy Firefox from {}", src.display()))?;
    let v = version_of(&staged).unwrap_or_default();
    swap_in_staged(layout)?;
    Ok(v)
}
