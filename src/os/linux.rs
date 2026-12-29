//! Linux (made for Linux Mint and other Debian-based systems): downloads with curl, Mozilla's
//! OpenPGP signature with gpg, process and file locks, zenity dialogs, and Peeg's own updates.
//!
//! The .deb only puts the two programs, the menu entries and the icon in place. The first start
//! copies the programs to `~/.local/share/peeg-browser`, where the engine goes too, and everything
//! runs from there. So updates need no password, exactly like on Windows.

pub use crate::unix::*;
use crate::{copy_dir, ctx, net, update, version_newer, Layout, Result, VERSION};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

// ------------------------------------------------------------------ names

/// Also the name of the menu entry, the icon and the window class: the panel matches them up by it.
pub const LAUNCHER: &str = "peeg-browser";
pub const TOOL: &str = "peeg-tool";
/// Mozilla's program in the engine folder (`firefox` only starts this one), and Peeg's copy of it.
pub const ENGINE: &str = "firefox-bin";
pub const PEEG_ENGINE: &str = "peeg-browser";
/// Where the engine keeps its settings files, inside an engine folder: right there.
pub const GRE: &str = "";
/// And its programs: there too.
pub const PROGRAMS: &str = "";
/// Release downloads are named peeg-browser_<version>_amd64.deb.
pub const PACKAGE: (&str, &str) = ("peeg-browser_", "_amd64.deb");
/// Mozilla's name for this platform in its release folders.
pub const ENGINE_PLATFORM: &str = "linux-x86_64";
/// Exit code of `peeg-tool engine install --first-run` when its window was closed.
pub const CANCELLED: i32 = 3;

/// Where the .deb puts the programs.
const SYSTEM_DIR: &str = "/usr/lib/peeg-browser";

pub fn engine_package(version: &str) -> String {
    format!("firefox-{version}.tar.xz")
}

/// `$var` if it's set to a full path (the XDG rule), else `~/fallback`.
fn xdg(var: &str, fallback: &str) -> Option<PathBuf> {
    env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(home()?.join(fallback)))
}

pub fn data_dir() -> Option<PathBuf> {
    Some(xdg("XDG_CONFIG_HOME", ".config")?.join("peeg-browser"))
}

/// Folders that hold a Firefox profiles.ini: the normal package (Mint's), then Flatpak and Snap.
pub fn firefox_data_dirs() -> Vec<PathBuf> {
    let Some(home) = home() else { return Vec::new() };
    let mut dirs = vec![home.join(".mozilla/firefox")];
    dirs.extend(xdg("XDG_CONFIG_HOME", ".config").map(|c| c.join("mozilla/firefox")));
    dirs.push(home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"));
    dirs.push(home.join(".var/app/org.mozilla.firefox/config/mozilla/firefox"));
    dirs.push(home.join("snap/firefox/common/.mozilla/firefox"));
    dirs
}

pub fn installed_firefox_dirs() -> Vec<PathBuf> {
    ["/usr/lib/firefox", "/usr/lib64/firefox", "/opt/firefox"].iter().map(PathBuf::from).collect()
}

// ------------------------------------------------------------------ the copy in your home folder

/// When started from the .deb's folder: put the programs in your home folder (or refresh them,
/// if the .deb is newer) and carry on as that copy.
pub fn enter_user_copy(program: &str) -> Result<()> {
    let exe = ctx(env::current_exe(), || "can't find own location".into())?;
    if exe.parent() != Some(Path::new(SYSTEM_DIR)) {
        return Ok(());
    }
    let root = xdg("XDG_DATA_HOME", ".local/share").ok_or("this user has no home folder")?.join("peeg-browser");
    let have = fs::read_to_string(root.join("peeg").join("version.txt")).unwrap_or_default();
    let complete = [LAUNCHER, TOOL].iter().all(|p| root.join(p).is_file());
    if !complete || version_newer(VERSION, have.trim()) {
        put_programs(Path::new(SYSTEM_DIR), &root)?;
        // A download of an older Peeg may still be waiting: forget it.
        update::finish_install(&Layout::at(root.clone()));
    }
    let e = Command::new(root.join(program)).args(env::args_os().skip(1)).exec();
    Err(format!("can't start {}: {e}", root.join(program).display()))
}

/// Nothing to add to a new engine before it moves into place.
pub fn prepare_engine(_layout: &Layout, _staged: &Path) -> Result<()> {
    Ok(())
}

pub fn copy_engine(from: &Path, to: &Path) -> Result<()> {
    ctx(copy_dir(from, to), || format!("can't copy Firefox from {}", from.display())).map(|_| ())
}

/// `engine/peeg-browser`: the same program under Peeg's name, for the system monitor. Its contents
/// don't change, so Mozilla's signature for copy-protected video fits it too.
pub fn brand_engine(layout: &Layout) -> Result<bool> {
    let engine = layout.engine();
    let mut changed = false;
    for ext in ["", ".sig"] {
        let from = engine.join(format!("{ENGINE}{ext}"));
        let to = engine.join(format!("{PEEG_ENGINE}{ext}"));
        let Ok(want) = fs::read(&from) else { continue };
        if fs::read(&to).is_ok_and(|have| have == want) {
            continue;
        }
        let tmp = engine.join(format!("peeg-{}.tmp", std::process::id()));
        ctx(fs::copy(&from, &tmp).and_then(|_| fs::rename(&tmp, &to)), || format!("can't write {}", to.display()))?;
        changed = true;
    }
    Ok(changed)
}

// ------------------------------------------------------------------ dialogs and starting programs

fn zenity(args: &[&str]) -> Command {
    let mut cmd = Command::new("zenity");
    // Draw without the graphics driver: with a flaky one, newer versions show an empty window.
    cmd.env("GSK_RENDERER", "cairo");
    cmd.args(args).args(["--title=Peeg Browser", "--width=420"]).stdout(Stdio::null()).stderr(Stdio::null());
    cmd
}

pub fn message(text: &str) {
    eprintln!("{text}");
    let _ = zenity(&["--error", "--no-markup"]).arg(format!("--text={text}")).status();
}

/// Retry / Cancel. True for Retry.
pub fn ask_retry(text: &str) -> bool {
    match zenity(&["--question", "--no-markup", "--ok-label=Retry", "--cancel-label=Cancel"]).arg(format!("--text={text}")).status() {
        Ok(s) => s.success(),
        Err(_) => {
            eprintln!("{text}");
            false
        }
    }
}

pub fn start_peeg(layout: &Layout) -> io::Result<()> {
    Command::new(layout.launcher_exe()).current_dir(&layout.root).spawn().map(|_| ())
}

/// Become the engine, so the panel and the terminal see one program.
pub fn launch_engine(cmd: &mut Command) -> io::Result<()> {
    // The name the engine gives its windows, and uses to find its own open window.
    cmd.env("MOZ_APP_REMOTINGNAME", LAUNCHER).env("MOZ_DESKTOP_FILE_NAME", LAUNCHER);
    Err(cmd.exec())
}

/// First-start progress window.
pub struct Progress {
    window: Child,
    input: ChildStdin,
}

impl Progress {
    pub fn open(title: &str) -> Option<Progress> {
        let mut window = zenity(&["--progress", "--auto-close", "--percentage=0"])
            .arg(format!("--text={title}"))
            .stdin(Stdio::piped())
            .spawn()
            .ok()?;
        let input = window.stdin.take()?;
        Some(Progress { window, input })
    }

    /// Closing the window stops the download.
    pub fn set(&mut self, percent: u64, text: &str) {
        let sent = writeln!(self.input, "{}\n# {text}", percent.min(99)); // 100 would close it
        if sent.is_err() || matches!(self.window.try_wait(), Ok(Some(_))) {
            std::process::exit(CANCELLED);
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        let _ = writeln!(self.input, "100");
        let _ = self.window.kill();
        let _ = self.window.wait();
    }
}

// ------------------------------------------------------------------ checking and unpacking the engine

/// "Mozilla Software Releases <release@mozilla.com>". Mozilla changes the subkey it signs with
/// every two years or so, but it always belongs to this key.
const MOZILLA_KEY: &str = "14F26682D0916CDD81E37B6D61B7B526D98F0353";

/// Mozilla's Linux downloads carry no signature of their own: the signed checksum list covers
/// them, and that needs the version.
pub fn verify_engine_file(_file: &Path, version: Option<&str>) -> Result<()> {
    version.map(|_| ()).ok_or_else(|| "the file must have its original name, like firefox-162.0.2.tar.xz".into())
}

/// Mozilla's checksum list for a release folder, checked against its signature.
pub fn engine_sums(release: &str) -> Result<String> {
    let dir = env::temp_dir().join(format!("peeg-verify-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    ctx(fs::DirBuilder::new().mode(0o700).create(&dir), || format!("can't create {}", dir.display()))?;
    let r = signed_sums(release, &dir);
    let _ = fs::remove_dir_all(&dir);
    r
}

fn signed_sums(release: &str, dir: &Path) -> Result<String> {
    for name in ["SHA512SUMS", "SHA512SUMS.asc", "KEY"] {
        ctx(fs::write(dir.join(name), net::get_text(&format!("{release}/{name}"))?), || format!("can't save {name}"))?;
    }
    let gpg = |args: &[&str]| {
        system("gpg")
            .current_dir(dir)
            .arg("--homedir")
            .arg(dir)
            .args(["--batch", "--no-autostart", "--status-fd", "1"])
            .args(args)
            .output()
            .map_err(|e| format!("can't run gpg: {e}"))
    };
    gpg(&["--import", "KEY"])?;
    let out = gpg(&["--verify", "SHA512SUMS.asc", "SHA512SUMS"])?;
    if !out.status.success() || !signed_by(&String::from_utf8_lossy(&out.stdout), MOZILLA_KEY) {
        return Err("the download's checksum list isn't validly signed by Mozilla".into());
    }
    ctx(fs::read_to_string(dir.join("SHA512SUMS")), || "can't read SHA512SUMS".into())
}

/// Does gpg's status output show a good signature by this primary key?
fn signed_by(status: &str, primary: &str) -> bool {
    let lines = || status.lines().filter_map(|l| l.strip_prefix("[GNUPG:] "));
    lines().any(|l| l.starts_with("GOODSIG ")) && lines().any(|l| l.starts_with("VALIDSIG ") && l.split_whitespace().last() == Some(primary))
}

/// Version of a downloaded engine package, from its file name.
pub fn package_version(file: &Path) -> Option<String> {
    let v = file.file_name()?.to_str()?.strip_prefix("firefox-")?.strip_suffix(".tar.xz")?;
    (!v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')).then(|| v.to_string())
}

/// Unpack an engine package into `dir`. Returns the folder the engine ended up in.
pub fn unpack_engine(package: &Path, dir: &Path) -> Result<PathBuf> {
    ctx(fs::create_dir_all(dir), || format!("can't create {}", dir.display()))?;
    run(system("tar").arg("-xJf").arg(package).arg("-C").arg(dir).arg("--no-same-owner"), "unpacking the engine")?;
    let core = dir.join("firefox");
    core.join(ENGINE).is_file().then_some(core).ok_or_else(|| "unpacking the engine failed".into())
}

// ------------------------------------------------------------------ what's running, what's in use

/// Is a browser running from this engine folder (i.e. Peeg itself, not Firefox)?
pub fn engine_running(engine_dir: &Path) -> bool {
    let (Ok(dir), Ok(processes)) = (engine_dir.canonicalize(), fs::read_dir("/proc")) else { return false };
    processes.flatten().filter(|p| p.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit())).any(|p| {
        let Ok(exe) = fs::read_link(p.path().join("exe")) else { return false };
        // A program that was replaced while running shows up as "<path> (deleted)".
        let name = exe.file_name().and_then(OsStr::to_str).unwrap_or_default().trim_end_matches(" (deleted)");
        exe.parent() == Some(&dir) && [PEEG_ENGINE, ENGINE].contains(&name)
    })
}

// ------------------------------------------------------------------ installing a Peeg update

/// Take the new programs out of the downloaded .deb, let the new Peeg Tool put its files in place
/// (it also records that the update finished), and start Peeg again.
pub fn install_peeg(layout: &Layout, package: &Path, restart: bool) -> Result<()> {
    let dir = layout.updates_dir().join("unpacked");
    let _ = fs::remove_dir_all(&dir);
    let r = run(system("dpkg-deb").arg("-x").arg(package).arg(&dir), "unpacking the Peeg update")
        .and_then(|_| put_programs(&dir.join(SYSTEM_DIR.trim_start_matches('/')), &layout.root));
    let _ = fs::remove_dir_all(&dir);
    r?;
    finish_peeg(layout)?;
    if restart {
        ctx(start_peeg(layout), || "can't start Peeg Browser again".into())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_mozillas_signature_counts() {
        let ok = format!("[GNUPG:] NEWSIG\n[GNUPG:] GOODSIG 678E455D76767AA3 Mozilla\n[GNUPG:] VALIDSIG 827E 2026-12-18 1 0 4 0 1 10 00 {MOZILLA_KEY}\n");
        assert!(signed_by(&ok, MOZILLA_KEY));
        assert!(!signed_by(&ok.replace("GOODSIG", "REVKEYSIG"), MOZILLA_KEY));
        assert!(!signed_by(&ok.replace(MOZILLA_KEY, "0000"), MOZILLA_KEY));
        assert!(!signed_by("", MOZILLA_KEY));
    }

    #[test]
    fn version_from_file_name() {
        assert_eq!(package_version(Path::new("/tmp/firefox-162.0.2.tar.xz")).as_deref(), Some("162.0.2"));
        assert_eq!(package_version(Path::new("firefox-latest/x.tar.xz")), None);
        assert_eq!(package_version(Path::new("firefox-..%2f.tar.xz")), None);
    }

    #[test]
    fn finds_programs_running_from_a_folder() {
        let dir = env::temp_dir().join(format!("peeg-test-run-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::copy("/bin/sleep", dir.join(PEEG_ENGINE)).unwrap();
        assert!(!engine_running(&dir));
        let mut p = Command::new(dir.join(PEEG_ENGINE)).arg("30").spawn().unwrap();
        assert!(engine_running(&dir));
        let _ = p.kill();
        let _ = p.wait();
        assert!(!engine_running(&dir));
        let _ = fs::remove_dir_all(&dir);
    }
}
