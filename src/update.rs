//! Updates, Firefox-style: check → download in the background → "Restart to update".
//!
//! Two things can update:
//! - **Peeg** itself (launcher, tool, theme, config): a new GitHub release of EMBoots/peeg-browser.
//!   Its installer is downloaded, checked against the release's SHA256SUMS.txt, and run silently.
//! - **The engine** (Firefox): a new Firefox release from Mozilla, checked against Mozilla's
//!   SHA-512 list and signature, unpacked into `engine.new` and swapped in on restart.
//!
//! Progress goes to `updates\state.json`, which the browser's Update button reads.

use crate::net;
use crate::{engine, version_newer, Layout, Result, REPO, VERSION};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[link(name = "kernel32")]
extern "system" {
    fn SetErrorMode(mode: u32) -> u32;
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ------------------------------------------------------------------ state file

#[derive(Default, Clone)]
pub struct State {
    /// idle | checking | uptodate | available | downloading | ready | applying | error
    pub phase: String,
    pub peeg_current: String,
    pub peeg_latest: String,
    pub engine_current: String,
    pub engine_latest: String,
    pub percent: String,
    pub message: String,
    /// Downloaded and checked Peeg installer, waiting to run.
    pub peeg_installer: String,
    /// Engine version unpacked in engine.new, waiting to be swapped in.
    pub engine_staged: String,
    pub checked: String,
    /// "1" when the last check couldn't reach Mozilla or GitHub: try again soon.
    pub incomplete: String,
}

const FIELDS: [&str; 11] = [
    "phase", "peeg_current", "peeg_latest", "engine_current", "engine_latest",
    "percent", "message", "peeg_installer", "engine_staged", "checked", "incomplete",
];

impl State {
    fn field(&mut self, k: &str) -> &mut String {
        match k {
            "phase" => &mut self.phase,
            "peeg_current" => &mut self.peeg_current,
            "peeg_latest" => &mut self.peeg_latest,
            "engine_current" => &mut self.engine_current,
            "engine_latest" => &mut self.engine_latest,
            "percent" => &mut self.percent,
            "message" => &mut self.message,
            "peeg_installer" => &mut self.peeg_installer,
            "engine_staged" => &mut self.engine_staged,
            "checked" => &mut self.checked,
            _ => &mut self.incomplete,
        }
    }

    pub fn path(layout: &Layout) -> PathBuf {
        layout.updates_dir().join("state.json")
    }

    pub fn load(layout: &Layout) -> State {
        let text = fs::read_to_string(Self::path(layout)).unwrap_or_default();
        let mut s = State::default();
        for k in FIELDS {
            if let Some(v) = net::json_str(&text, k) {
                *s.field(k) = v;
            }
        }
        if s.phase.is_empty() {
            s.phase = "idle".into();
        }
        s
    }

    pub fn save(&self, layout: &Layout) {
        let mut s = self.clone();
        let body: Vec<String> = FIELDS.iter().map(|k| format!("  \"{k}\": \"{}\"", net::json_escape(s.field(k)))).collect();
        let _ = fs::create_dir_all(layout.updates_dir());
        let tmp = Self::path(layout).with_extension("tmp");
        if fs::write(&tmp, format!("{{\n{}\n}}\n", body.join(",\n"))).is_ok() {
            let _ = fs::rename(&tmp, Self::path(layout));
        }
    }

    pub fn peeg_update(&self) -> bool {
        !self.peeg_latest.is_empty() && version_newer(&self.peeg_latest, &self.peeg_current)
    }
    pub fn engine_update(&self) -> bool {
        !self.engine_latest.is_empty() && version_newer(&self.engine_latest, &self.engine_current)
    }

    /// Short human summary, e.g. "Peeg 0.2.0 and engine Firefox 163.0".
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.peeg_update() { parts.push(format!("Peeg {}", self.peeg_latest)) }
        if self.engine_update() { parts.push(format!("engine Firefox {}", self.engine_latest)) }
        parts.join(" and ")
    }

    pub fn is_ready(&self, layout: &Layout) -> bool {
        self.phase == "ready"
            && ((!self.peeg_installer.is_empty() && Path::new(&self.peeg_installer).is_file())
                || self.engine_waiting(layout))
    }

    /// Is the engine update this state is about unpacked and waiting? (Not a leftover older one.)
    fn engine_waiting(&self, layout: &Layout) -> bool {
        !self.engine_staged.is_empty() && engine::staged(layout).as_deref() == Some(self.engine_staged.as_str())
    }

    fn fail(mut self, layout: &Layout, msg: &str) -> String {
        self.phase = "error".into();
        self.message = msg.to_string();
        self.percent.clear();
        self.save(layout);
        msg.to_string()
    }
}

// ------------------------------------------------------------------ one updater at a time

/// Windows holds the lock: the file is open with no sharing and deletes itself when closed, so
/// a crash or power cut can't leave it behind.
struct Lock(#[allow(dead_code)] fs::File);

fn lock_path(layout: &Layout) -> PathBuf {
    layout.updates_dir().join("update.lock")
}

fn lock(layout: &Layout) -> Result<Lock> {
    use std::os::windows::fs::OpenOptionsExt;
    let _ = fs::create_dir_all(layout.updates_dir());
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .access_mode(0x4000_0000 | 0x0001_0000) // GENERIC_WRITE | DELETE
        .share_mode(0)
        .custom_flags(0x0400_0000) // FILE_FLAG_DELETE_ON_CLOSE
        .open(lock_path(layout))
        .map(Lock)
        .map_err(|_| "an update is already running".into())
}

/// Is an updater installing right now (or waiting for the browser to close so it can)?
pub fn installing(layout: &Layout) -> bool {
    let path = lock_path(layout);
    path.exists() && fs::File::open(&path).is_err() && State::load(layout).phase == "applying"
}

// ------------------------------------------------------------------ GitHub releases

pub struct Release {
    pub version: String,
    pub installer_url: String,
    pub sums_url: Option<String>,
}

fn releases_api() -> String {
    std::env::var("PEEG_RELEASES_API").unwrap_or_else(|_| format!("https://api.github.com/repos/{REPO}/releases/latest"))
}

/// Latest Peeg release, or None if the repo has no release yet. GitHub's API turns lookups down
/// when a network has made too many; the release's own checksum file has the same answer.
pub fn latest_release() -> Result<Option<Release>> {
    let api = releases_api();
    match net::get_text(&api) {
        Ok(json) => parse_release(&json),
        Err(e) if e.contains("HTTP 404") => Ok(None),
        Err(e) if std::env::var_os("PEEG_RELEASES_API").is_some() => Err(e),
        Err(e) => net::get_text(&format!("https://github.com/{REPO}/releases/latest/download/SHA256SUMS.txt"))
            .ok()
            .and_then(|sums| release_from_sums(&sums))
            .map(Some)
            .ok_or(e),
    }
}

fn parse_release(json: &str) -> Result<Option<Release>> {
    let tag = net::json_str(json, "tag_name").ok_or("GitHub's answer didn't include the latest Peeg version")?;
    let urls = net::json_strs(json, "browser_download_url");
    let Some(installer_url) = urls.iter().find(|u| u.to_lowercase().ends_with("-setup.exe")).cloned() else {
        return Ok(None);
    };
    let sums_url = urls.iter().find(|u| u.ends_with("SHA256SUMS.txt")).cloned();
    Ok(Some(Release { version: tag.trim_start_matches('v').to_string(), installer_url, sums_url }))
}

/// From a line like "<hash>  PeegBrowser-0.1.2-setup.exe".
fn release_from_sums(sums: &str) -> Option<Release> {
    let version = sums.split_whitespace().find_map(|w| w.trim_start_matches('*').strip_prefix("PeegBrowser-")?.strip_suffix("-setup.exe"))?;
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return None;
    }
    let base = format!("https://github.com/{REPO}/releases/download/v{version}");
    Some(Release {
        version: version.to_string(),
        installer_url: format!("{base}/PeegBrowser-{version}-setup.exe"),
        sums_url: Some(format!("{base}/SHA256SUMS.txt")),
    })
}

// ------------------------------------------------------------------ check / download / apply

/// Look for updates and record the result. While a download or install is running, this
/// changes nothing and returns its progress.
pub fn check(layout: &Layout) -> Result<State> {
    match lock(layout) {
        Ok(_lock) => check_locked(layout),
        Err(_) => Ok(State::load(layout)),
    }
}

fn check_locked(layout: &Layout) -> Result<State> {
    record_check(layout, engine::latest_version(), latest_release().map(|r| r.map(|r| r.version).unwrap_or_default()))
}

/// Turn the two lookups into the new state. A lookup that failed says nothing about updates, so
/// what was known before stays (a finished download too) and `incomplete` asks for another try soon.
fn record_check(layout: &Layout, engine_latest: Result<String>, peeg_latest: Result<String>) -> Result<State> {
    let old = State::load(layout);
    let mut failed = Vec::new();
    if let Err(e) = &engine_latest { failed.push(format!("engine: {e}")) }
    if let Err(e) = &peeg_latest { failed.push(format!("Peeg: {e}")) }
    let nothing_reached = failed.len() == 2;

    let mut s = State {
        peeg_current: VERSION.into(),
        engine_current: engine::installed_version(layout).unwrap_or_default(),
        engine_latest: engine_latest.unwrap_or_else(|_| old.engine_latest.clone()),
        peeg_latest: peeg_latest.unwrap_or_else(|_| old.peeg_latest.clone()),
        checked: if nothing_reached { old.checked.clone() } else { now().to_string() },
        incomplete: if failed.is_empty() { String::new() } else { "1".into() },
        ..Default::default()
    };

    // Keep a finished download if it is still the newest.
    if old.is_ready(layout) && old.peeg_latest == s.peeg_latest && old.engine_latest == s.engine_latest {
        s.phase = "ready".into();
        s.message = old.message;
        s.peeg_installer = old.peeg_installer;
        s.engine_staged = old.engine_staged;
    } else {
        clean_downloads(layout);
        s.phase = if s.peeg_update() || s.engine_update() { "available" } else { "uptodate" }.into();
        if !failed.is_empty() {
            s.message = format!("Couldn't check everything ({}).", failed.join("; "));
        }
    }
    s.save(layout);
    if nothing_reached {
        return Err(format!("can't check for updates ({})", failed.join("; ")));
    }
    Ok(s)
}

/// Download and check everything that's newer, so a restart can apply it.
pub fn download(layout: &Layout, mut report: impl FnMut(&State)) -> Result<State> {
    let _lock = lock(layout)?;
    let mut s = check_locked(layout).map_err(|e| State::load(layout).fail(layout, &e))?;
    if s.phase == "ready" || s.phase == "uptodate" {
        return Ok(s);
    }
    let dir = layout.updates_dir();

    if s.peeg_update() {
        let rel = match latest_release() {
            Ok(Some(r)) => r,
            Ok(None) => return Err(s.fail(layout, "the Peeg release disappeared")),
            Err(e) => return Err(s.fail(layout, &e)),
        };
        let file = dir.join(format!("PeegBrowser-{}-setup.exe", rel.version));
        s.phase = "downloading".into();
        s.message = format!("Downloading Peeg {}", rel.version);
        let r = net::download(&rel.installer_url, &file, |done, total| {
            s.percent = total.map(|t| (done * 100 / t.max(1)).to_string()).unwrap_or_default();
            s.save(layout);
            report(&s);
        });
        if let Err(e) = r {
            return Err(s.fail(layout, &e));
        }
        if let Some(sums) = &rel.sums_url {
            let name = file.file_name().unwrap().to_string_lossy().to_string();
            let listed = net::get_text(sums).ok().and_then(|t| {
                t.lines().find_map(|l| {
                    let (h, n) = l.split_once(char::is_whitespace)?;
                    n.trim().trim_start_matches('*').eq_ignore_ascii_case(&name).then(|| h.trim().to_lowercase())
                })
            });
            match listed {
                Some(want) if net::file_hash(&file, "SHA256").ok().as_deref() == Some(want.as_str()) => {}
                Some(_) => {
                    let _ = fs::remove_file(&file);
                    return Err(s.fail(layout, "the Peeg update is damaged (checksum mismatch)"));
                }
                None => {
                    let _ = fs::remove_file(&file);
                    return Err(s.fail(layout, "the Peeg release has no checksum for its installer"));
                }
            }
        }
        s.peeg_installer = file.display().to_string();
    }

    if s.engine_update() {
        let v = s.engine_latest.clone();
        let file = dir.join(format!("firefox-{v}-setup.exe"));
        s.phase = "downloading".into();
        s.message = format!("Downloading engine (Firefox {v})");
        let r = net::download(&engine::setup_url(&v), &file, |done, total| {
            s.percent = total.map(|t| (done * 100 / t.max(1)).to_string()).unwrap_or_default();
            s.save(layout);
            report(&s);
        });
        if let Err(e) = r {
            return Err(s.fail(layout, &e));
        }
        s.message = format!("Checking engine (Firefox {v})");
        s.percent.clear();
        s.save(layout);
        report(&s);
        let staged = engine::verify_setup(&file, Some(&v)).and_then(|_| engine::stage_from_setup(&file, layout));
        let _ = fs::remove_file(&file);
        match staged {
            Ok(ver) => s.engine_staged = ver,
            Err(e) => return Err(s.fail(layout, &e)),
        }
    }

    s.phase = "ready".into();
    s.percent.clear();
    s.message = format!("Restart to update to {}", s.summary());
    s.save(layout);
    report(&s);
    Ok(s)
}

fn start_again(layout: &Layout, restart: bool) {
    if restart {
        let _ = Command::new(layout.launcher_exe()).current_dir(&layout.root).spawn();
    }
}

/// Apply a finished download. Waits for the browser to close, swaps in a new engine, then
/// hands over to the Peeg installer if there is one (it replaces this program, so we exit and
/// it restarts Peeg when asked). Returns what was updated.
pub fn apply(layout: &Layout, restart: bool) -> Result<String> {
    let _lock = lock(layout)?;
    let mut s = State::load(layout);
    if !s.is_ready(layout) {
        return Err("no update is ready to install".into());
    }
    s.phase = "applying".into();
    s.save(layout);

    if !engine::wait_engine_free(layout, 120) {
        s.phase = "ready".into();
        s.save(layout);
        return Err("Peeg Browser is still open. The update will finish the next time you start it.".into());
    }

    let mut done = Vec::new();
    if s.engine_waiting(layout) {
        if let Err(e) = engine::swap_in_staged(layout) {
            let e = s.fail(layout, &e);
            start_again(layout, restart);
            return Err(e);
        }
        done.push(format!("engine Firefox {}", s.engine_staged));
    }

    let installer = s.peeg_installer.clone();
    if !installer.is_empty() && Path::new(&installer).is_file() {
        // The installer runs silently, then its last step (`Peeg Tool repair`) calls
        // finish_install() below, and it starts Peeg again when PEEGRESTART=1.
        let mut cmd = Command::new(&installer);
        cmd.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", "/CURRENTUSER"])
            .arg(format!("/DIR={}", layout.root.display()))
            .current_dir(layout.updates_dir());
        if restart {
            cmd.arg("/PEEGRESTART=1");
        }
        // If the file won't run, get an error back instead of a Windows message box nobody asked for.
        let mode = unsafe { SetErrorMode(1) }; // SEM_FAILCRITICALERRORS
        let started = cmd.spawn();
        unsafe { SetErrorMode(mode) };
        if let Err(e) = started {
            let e = s.fail(layout, &format!("can't run the Peeg installer: {e}"));
            start_again(layout, restart);
            return Err(e);
        }
        done.push(format!("Peeg {}", s.peeg_latest));
        return Ok(done.join(" and "));
    }

    crate::apply_peeg_files(layout)?;
    let summary = done.join(" and ");
    let fresh = State {
        phase: "uptodate".into(),
        message: format!("Updated to {summary}"),
        peeg_current: if s.peeg_installer.is_empty() { VERSION.into() } else { s.peeg_latest.clone() },
        engine_current: engine::installed_version(layout).unwrap_or_default(),
        peeg_latest: s.peeg_latest.clone(),
        engine_latest: s.engine_latest.clone(),
        checked: now().to_string(),
        ..Default::default()
    };
    fresh.save(layout);

    start_again(layout, restart);
    Ok(summary)
}

/// Called by the installer's last step: if it was run as an update, record that it finished
/// and clear old downloads.
pub fn finish_install(layout: &Layout) {
    let s = State::load(layout);
    if s.phase == "applying" || s.phase == "ready" {
        let fresh = State {
            phase: "uptodate".into(),
            message: format!("Updated to Peeg {VERSION}"),
            peeg_current: VERSION.into(),
            peeg_latest: s.peeg_latest,
            engine_current: engine::installed_version(layout).unwrap_or_default(),
            engine_latest: s.engine_latest,
            checked: now().to_string(),
            ..Default::default()
        };
        fresh.save(layout);
    }
    // The running installer is still locked here; the next update check removes it.
    clean_downloads(layout);
}

/// Remove downloaded installers and partial downloads.
fn clean_downloads(layout: &Layout) {
    if let Ok(entries) = fs::read_dir(layout.updates_dir()) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.ends_with("-setup.exe") || name.ends_with(".part") {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_layout(name: &str) -> Layout {
        let root = std::env::temp_dir().join(format!("peeg-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("updates")).unwrap();
        Layout { data: root.clone(), root }
    }
    fn ok(v: &str) -> Result<String> { Ok(v.into()) }
    fn down() -> Result<String> { Err("no connection".into()) }

    #[test]
    fn a_failed_lookup_is_not_up_to_date() {
        let l = test_layout("lookup");
        // Known update, then GitHub can't be reached: the update stays, and a retry is asked for.
        assert_eq!(record_check(&l, ok("1.0"), ok("999.0")).unwrap().phase, "available");
        let s = record_check(&l, ok("1.0"), down()).unwrap();
        assert_eq!((s.phase.as_str(), s.peeg_latest.as_str(), s.incomplete.as_str()), ("available", "999.0", "1"));
        // Offline altogether: an error, but the saved state still knows the update.
        assert!(record_check(&l, down(), down()).is_err());
        assert_eq!(State::load(&l).phase, "available");
        // Both answer again.
        assert_eq!(record_check(&l, ok(""), ok("0.0.1")).unwrap().incomplete, "");
        let _ = fs::remove_dir_all(&l.root);
    }

    #[test]
    fn a_finished_download_survives_being_offline() {
        let l = test_layout("offline");
        let setup = l.updates_dir().join("PeegBrowser-999.0-setup.exe");
        fs::write(&setup, b"x").unwrap();
        let ready = State {
            phase: "ready".into(), peeg_current: VERSION.into(), peeg_latest: "999.0".into(),
            engine_latest: "1.0".into(), peeg_installer: setup.display().to_string(), ..Default::default()
        };
        ready.save(&l);
        assert!(record_check(&l, down(), down()).is_err());
        assert!(record_check(&l, ok("1.0"), down()).is_ok());
        assert!(State::load(&l).is_ready(&l) && setup.is_file());
        // A newer release replaces it.
        assert_eq!(record_check(&l, ok("1.0"), ok("999.1")).unwrap().phase, "available");
        assert!(!setup.is_file());
        let _ = fs::remove_dir_all(&l.root);
    }

    #[test]
    fn one_updater_at_a_time_and_no_leftover_lock() {
        let l = test_layout("lock");
        fs::write(lock_path(&l), b"").unwrap(); // left behind by an older Peeg's crash
        let held = lock(&l).unwrap();
        assert!(lock(&l).is_err());
        State { phase: "applying".into(), ..Default::default() }.save(&l);
        assert!(installing(&l));
        drop(held);
        assert!(!installing(&l) && !lock_path(&l).exists());
        assert!(lock(&l).is_ok());
        let _ = fs::remove_dir_all(&l.root);
    }

    #[test]
    fn release_from_checksum_file() {
        let r = release_from_sums("0f3a  PeegBrowser-0.1.2-setup.exe\r\n").unwrap();
        assert_eq!(r.version, "0.1.2");
        assert!(r.installer_url.ends_with("/v0.1.2/PeegBrowser-0.1.2-setup.exe"));
        assert!(release_from_sums("0f3a  PeegBrowser-../x-setup.exe").is_none());
        assert!(release_from_sums("<html>nope</html>").is_none());
    }
}
