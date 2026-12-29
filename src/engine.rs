//! The Firefox engine: downloaded from Mozilla, checked (SHA-512 + Mozilla's signature),
//! unpacked into `engine.new`, then swapped in while the browser is closed.

use crate::net;
use crate::{apply_peeg_files, ctx, os, settings_in, Layout, Result};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const PRODUCT_DETAILS: &str = "https://product-details.mozilla.org/1.0/firefox_versions.json";
const RELEASES: &str = "https://download-installer.cdn.mozilla.net/pub/firefox/releases";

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

pub fn setup_url(version: &str) -> String {
    format!("{RELEASES}/{version}/{}/{}/{}", os::ENGINE_PLATFORM, lang(), os::engine_package(version).replace(' ', "%20"))
}

/// Check a downloaded Firefox: signed by Mozilla, and (when the version is known) matching
/// the SHA-512 Mozilla publishes for that release.
pub fn verify_setup(file: &Path, version: Option<&str>) -> Result<()> {
    os::verify_engine_file(file, version)?;
    if let Some(v) = version {
        let sums = os::engine_sums(&format!("{RELEASES}/{v}"))?;
        let want_path = format!("{}/{}/{}", os::ENGINE_PLATFORM, lang(), os::engine_package(v));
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

/// Unpack a downloaded Firefox into `engine.new`. Returns the engine version.
pub fn stage_from_setup(setup: &Path, layout: &Layout) -> Result<String> {
    let extract = layout.beside_engine("extract");
    let staged = layout.beside_engine("new");
    let _ = fs::remove_dir_all(&extract);
    let _ = fs::remove_dir_all(&staged);
    let core = os::unpack_engine(setup, &extract).inspect_err(|_| {
        let _ = fs::remove_dir_all(&extract);
    })?;
    ctx(fs::rename(&core, &staged), || "can't move the unpacked engine".into())?;
    let _ = fs::remove_dir_all(&extract);
    version_of(&settings_in(&staged)).ok_or_else(|| "the unpacked engine has no version".into())
}

/// Wait up to `secs` for the browser to close.
pub fn wait_engine_free(layout: &Layout, secs: u64) -> bool {
    let start = Instant::now();
    loop {
        if os::engine_free(layout) {
            return true;
        }
        if start.elapsed() > Duration::from_secs(secs) {
            return false;
        }
        thread::sleep(Duration::from_millis(700));
    }
}

pub fn staged(layout: &Layout) -> Option<String> {
    version_of(&settings_in(&layout.beside_engine("new")))
}

/// Move `engine.new` into place. The browser must be closed.
pub fn swap_in_staged(layout: &Layout) -> Result<()> {
    let engine = layout.engine_home();
    let staged = layout.beside_engine("new");
    let old = layout.beside_engine("old");
    if !settings_in(&staged).join(os::ENGINE).is_file() {
        return Err("no engine update is waiting".into());
    }
    os::prepare_engine(layout, &staged)?;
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
    let file = layout.updates_dir().join(os::engine_package(&v));
    net::download(&setup_url(&v), &file, progress)?;
    let r = install_from_setup(&file, Some(&v), layout);
    let _ = fs::remove_file(&file);
    r
}

/// Check and install from an already-downloaded Firefox installer.
pub fn install_from_setup(setup: &Path, version: Option<&str>, layout: &Layout) -> Result<String> {
    let named = os::package_version(setup);
    verify_setup(setup, version.or(named.as_deref()))?;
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
    candidates.extend(os::installed_firefox_dirs());
    candidates.into_iter().find(|d| settings_in(d).join(os::ENGINE).is_file())
}

/// Copy the installed Firefox in as the engine (works offline).
pub fn copy_installed(layout: &Layout) -> Result<String> {
    let src = find_installed_firefox().ok_or("Firefox isn't installed on this computer")?;
    let staged = layout.beside_engine("new");
    let _ = fs::remove_dir_all(&staged);
    os::copy_engine(&src, &staged)?;
    let v = version_of(&settings_in(&staged)).unwrap_or_default();
    swap_in_staged(layout)?;
    Ok(v)
}
