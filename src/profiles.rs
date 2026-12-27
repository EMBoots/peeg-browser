//! Firefox profiles on this PC, and copying their data into Peeg.

use crate::{copy_dir, ctx, os, same_path, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct FxProfile {
    pub name: String,
    pub path: PathBuf,
    /// The profile the installed Firefox opens by default.
    pub is_default: bool,
}

pub use crate::os::{engine_running, profile_in_use};

/// Profiles listed in Firefox's profiles.ini.
pub fn firefox_profiles() -> Vec<FxProfile> {
    let mut out: Vec<FxProfile> = os::firefox_data_dirs().iter().flat_map(|base| profiles_in(base)).collect();
    out.sort_by_key(|p| !p.is_default);
    out
}

fn profiles_in(base: &Path) -> Vec<FxProfile> {
    let Ok(text) = fs::read_to_string(base.join("profiles.ini")) else { return Vec::new() };

    struct Sec { name: String, keys: Vec<(String, String)> }
    let mut secs: Vec<Sec> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            secs.push(Sec { name: line[1..line.len() - 1].to_string(), keys: Vec::new() });
        } else if let (Some(sec), Some((k, v))) = (secs.last_mut(), line.split_once('=')) {
            sec.keys.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let get = |s: &Sec, k: &str| s.keys.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());

    let install_defaults: Vec<String> = secs
        .iter()
        .filter(|s| s.name.starts_with("Install"))
        .filter_map(|s| get(s, "Default"))
        .collect();

    let mut out = Vec::new();
    for s in secs.iter().filter(|s| s.name.starts_with("Profile")) {
        let (Some(name), Some(rel)) = (get(s, "Name"), get(s, "Path")) else { continue };
        let relative = get(s, "IsRelative").as_deref() != Some("0");
        let path = if relative { base.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR)) } else { PathBuf::from(&rel) };
        // Firefox marks its default per installation; very old profiles.ini files use Default=1.
        let is_default = if install_defaults.is_empty() {
            get(s, "Default").as_deref() == Some("1")
        } else {
            install_defaults.iter().any(|d| d == &rel)
        };
        out.push(FxProfile { name, path, is_default });
    }
    out
}

/// The profile Firefox opens by default, if Firefox is set up on this PC.
pub fn firefox_default_profile() -> Option<PathBuf> {
    let all = firefox_profiles();
    let pick = all.iter().find(|p| p.is_default && p.path.is_dir() && os::shareable(&p.path)).or_else(|| if all.len() == 1 { all.first() } else { None })?;
    Some(pick.path.clone()).filter(|p| p.is_dir() && os::shareable(p))
}

/// Pick a Firefox profile by name, by folder name, or by path.
pub fn resolve_profile(arg: &str) -> Option<PathBuf> {
    let p = Path::new(arg);
    if p.join("prefs.js").exists() || p.join("times.json").exists() {
        return Some(p.to_path_buf());
    }
    firefox_profiles().into_iter().find_map(|fp| {
        let folder = fp.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        (fp.name.eq_ignore_ascii_case(arg) || folder.eq_ignore_ascii_case(arg)).then_some(fp.path)
    })
}

/// Your data, copied file by file. Settings, toolbar layout and extensions are left out
/// on purpose: Peeg brings its own, and uBlock Origin / Bitwarden install themselves.
pub const IMPORT_FILES: &[(&str, &str)] = &[
    ("places.sqlite", "bookmarks and history"),
    ("favicons.sqlite", "site icons"),
    ("bookmarkbackups", "bookmark backups"),
    ("cookies.sqlite", "cookies (stay signed in to sites)"),
    ("logins.json", "saved passwords"),
    ("logins-backup.json", "saved passwords (backup)"),
    ("key4.db", "password encryption key"),
    ("cert9.db", "certificate exceptions"),
    ("formhistory.sqlite", "form history"),
    ("autofill-profiles.json", "saved addresses"),
    ("permissions.sqlite", "site permissions"),
    ("content-prefs.sqlite", "per-site zoom"),
    ("handlers.json", "download actions"),
    ("search.json.mozlz4", "search engines"),
    ("containers.json", "containers"),
    ("sessionstore.jsonlz4", "open tabs"),
    ("sessionstore-backups", "open tabs (recent)"),
];

pub struct ImportReport {
    pub copied: Vec<&'static str>,
    pub backup: Option<PathBuf>,
}

/// Copy a Firefox profile's data into `dst`. Anything `dst` already had is moved to a backup folder first.
pub fn import_profile(src: &Path, dst: &Path) -> Result<ImportReport> {
    if !src.is_dir() {
        return Err(format!("{} is not a profile folder", src.display()));
    }
    if same_path(src, dst) {
        return Err("that is the profile Peeg already uses".into());
    }
    if profile_in_use(src) {
        return Err("Firefox has that profile open. Close Firefox and try again.".into());
    }
    if profile_in_use(dst) {
        return Err("Peeg Browser is running. Close it and try again.".into());
    }
    ctx(fs::create_dir_all(dst), || format!("can't create {}", dst.display()))?;

    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let backup = dst.join(format!("peeg-import-backup-{stamp}"));
    let mut backed_up = false;
    let mut copied = Vec::new();

    for (name, what) in IMPORT_FILES {
        // SQLite databases may come with -wal / -shm companions; they travel together.
        let names: Vec<String> = if name.ends_with(".sqlite") || name.ends_with(".db") {
            vec![name.to_string(), format!("{name}-wal"), format!("{name}-shm")]
        } else {
            vec![name.to_string()]
        };
        if !src.join(name).exists() {
            continue;
        }
        for n in &names {
            let to = dst.join(n);
            if to.exists() {
                ctx(fs::create_dir_all(&backup), || "can't create backup folder".into())?;
                ctx(fs::rename(&to, backup.join(n)), || format!("can't back up {n}"))?;
                backed_up = true;
            }
        }
        for n in &names {
            let from = src.join(n);
            if !from.exists() {
                continue;
            }
            let to = dst.join(n);
            let r = if from.is_dir() { copy_dir(&from, &to).map(|_| ()) } else { fs::copy(&from, &to).map(|_| ()) };
            ctx(r, || format!("can't copy {n}"))?;
        }
        copied.push(*what);
    }
    Ok(ImportReport { copied, backup: backed_up.then_some(backup) })
}
