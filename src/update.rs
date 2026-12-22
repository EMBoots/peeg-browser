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
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
}

const FIELDS: [&str; 10] = [
    "phase", "peeg_current", "peeg_latest", "engine_current", "engine_latest",
    "percent", "message", "peeg_installer", "engine_staged", "checked",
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
            _ => &mut self.checked,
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
                || engine::staged(layout).is_some())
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

struct Lock(PathBuf);
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn lock(layout: &Layout) -> Result<Lock> {
    let path = layout.updates_dir().join("update.lock");
    let _ = fs::create_dir_all(layout.updates_dir());
    // A lock older than 30 minutes is left over from a crash.
    if let Ok(age) = fs::metadata(&path).and_then(|m| m.modified()).map(|t| t.elapsed().unwrap_or_default()) {
        if age > Duration::from_secs(1800) {
            let _ = fs::remove_file(&path);
        }
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map(|_| Lock(path))
        .map_err(|_| "an update is already running".into())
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

/// Latest Peeg release, or None if the repo has no release yet.
pub fn latest_release() -> Result<Option<Release>> {
    let json = match net::get_text(&releases_api()) {
        Ok(j) => j,
        Err(e) if e.contains("404") => return Ok(None),
        Err(e) => return Err(e),
    };
    let Some(tag) = net::json_str(&json, "tag_name") else { return Ok(None) };
    let urls = net::json_strs(&json, "browser_download_url");
    let Some(installer_url) = urls.iter().find(|u| u.to_lowercase().ends_with("-setup.exe")).cloned() else {
        return Ok(None);
    };
    let sums_url = urls.iter().find(|u| u.ends_with("SHA256SUMS.txt")).cloned();
    Ok(Some(Release { version: tag.trim_start_matches('v').to_string(), installer_url, sums_url }))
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
    let old = State::load(layout);
    let mut s = State {
        phase: "checking".into(),
        peeg_current: VERSION.into(),
        engine_current: engine::installed_version(layout).unwrap_or_default(),
        ..Default::default()
    };
    // Keep a finished download if it is still the newest.
    let keep_ready = old.is_ready(layout);

    let engine_latest = engine::latest_version();
    let release = latest_release();
    if let (Err(e), Err(_)) = (&engine_latest, &release) {
        return Err(s.fail(layout, &format!("can't check for updates: {e}")));
    }
    s.engine_latest = engine_latest.unwrap_or_default();
    s.peeg_latest = release.ok().flatten().map(|r| r.version).unwrap_or_default();
    s.checked = now().to_string();

    if keep_ready && old.peeg_latest == s.peeg_latest && old.engine_latest == s.engine_latest {
        s.phase = "ready".into();
        s.peeg_installer = old.peeg_installer;
        s.engine_staged = old.engine_staged;
    } else {
        clean_downloads(layout);
        s.phase = if s.peeg_update() || s.engine_update() { "available" } else { "uptodate" }.into();
    }
    s.save(layout);
    Ok(s)
}

/// Download and check everything that's newer, so a restart can apply it.
pub fn download(layout: &Layout, mut report: impl FnMut(&State)) -> Result<State> {
    let _lock = lock(layout)?;
    let mut s = check_locked(layout)?;
    if s.phase == "ready" || s.phase == "uptodate" {
        return Ok(s);
    }
    let dir = layout.updates_dir();

    if s.peeg_update() {
        let rel = latest_release()?.ok_or("the Peeg release disappeared")?;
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
    if engine::staged(layout).is_some() {
        if let Err(e) = engine::swap_in_staged(layout) {
            return Err(s.fail(layout, &e));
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
        if let Err(e) = cmd.spawn() {
            return Err(s.fail(layout, &format!("can't run the Peeg installer: {e}")));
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

    if restart {
        let _ = Command::new(layout.launcher_exe()).current_dir(&layout.root).spawn();
    }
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
