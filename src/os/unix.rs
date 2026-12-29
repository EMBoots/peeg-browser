//! What Linux and macOS share: downloads with curl, file locks, and swapping in Peeg's programs.

use crate::os::{engine_running, LAUNCHER, TOOL};
use crate::{apply_peeg_files, ctx, net, update, Layout, Result};
use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

pub fn home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute())
}

/// May Peeg share this profile without being asked to? Not one that belongs to Firefox ESR
/// (Debian's default): Peeg's newer engine upgrades a profile, and ESR won't open it after that.
pub fn shareable(profile: &Path) -> bool {
    let text = fs::read_to_string(profile.join("compatibility.ini")).unwrap_or_default();
    let Some(used_by) = text.lines().find_map(|l| l.strip_prefix("LastPlatformDir=")) else { return true };
    let build = fs::read_to_string(Path::new(used_by).join("application.ini")).unwrap_or_default();
    !used_by.contains("esr") && !build.contains("/mozilla-esr")
}

pub fn no_console(cmd: &mut Command) -> &mut Command {
    cmd
}

/// One of the system's own programs, with plain English output.
pub fn system(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.env("LC_ALL", "C").env_remove("LD_PRELOAD").env_remove("LD_LIBRARY_PATH").stdin(Stdio::null());
    cmd
}

/// Run a program to the end; its error output if it fails.
pub fn run(cmd: &mut Command, what: &str) -> Result<()> {
    let out = cmd.output().map_err(|e| format!("{what} failed: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!("{what} failed: {}", String::from_utf8_lossy(&out.stderr).trim()))
}

/// Copy both programs. Each is swapped in whole, so a running one isn't disturbed.
pub fn put_programs(from: &Path, to: &Path) -> Result<()> {
    for name in [TOOL, LAUNCHER] {
        let tmp = to.join(format!("{name}.new"));
        if let Some(dir) = tmp.parent() {
            ctx(fs::create_dir_all(dir), || format!("can't create {}", dir.display()))?;
        }
        // Written, not copied: a copy would also get the "downloaded from the web" mark macOS puts on files.
        ctx(fs::read(from.join(name)).and_then(|d| fs::write(&tmp, d)), || format!("can't copy {name}"))?;
        ctx(fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)), || format!("can't set up {name}"))?;
        ctx(fs::rename(&tmp, to.join(name)), || format!("can't replace {name}"))?;
    }
    Ok(())
}

/// Let the new Peeg Tool put its files in place. It also records that the update finished.
pub fn finish_peeg(layout: &Layout) -> Result<()> {
    if run(Command::new(layout.tool_exe()).args(["repair", "--quiet"]).stdin(Stdio::null()), "finishing the Peeg update").is_err() {
        // The programs are in place, and the launcher writes the rest at every start.
        apply_peeg_files(layout)?;
        update::finish_install(layout);
    }
    Ok(())
}

// ------------------------------------------------------------------ downloads (curl)

/// An open HTTPS GET response. Redirects are followed by curl, to https addresses only.
pub struct Response {
    curl: Child,
    body: BufReader<std::process::ChildStdout>,
    pub length: Option<u64>,
}

impl Drop for Response {
    fn drop(&mut self) {
        let _ = self.curl.kill();
        let _ = self.curl.wait();
    }
}

impl Read for Response {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.body.read(buf)?;
        // At the end, curl knows whether that was everything.
        if n == 0 && !buf.is_empty() && !self.curl.wait()?.success() {
            return Err(io::Error::other(self.error()));
        }
        Ok(n)
    }
}

impl Response {
    fn error(&mut self) -> String {
        let mut text = String::new();
        if let Some(e) = &mut self.curl.stderr {
            let _ = e.read_to_string(&mut text);
        }
        let text = text.trim().trim_start_matches("curl: ");
        if text.is_empty() { "the connection failed".into() } else { text.into() }
    }
}

pub fn get(url: &str) -> Result<Response> {
    let host = url.strip_prefix("https://").ok_or_else(|| format!("not an https address: {url}"))?.split('/').next().unwrap_or_default();
    let mut curl = system("curl")
        .args(["-sS", "-L", "-i", "--suppress-connect-headers", "--proto", "=https", "--proto-redir", "=https"])
        .args(["--connect-timeout", "20", "--speed-limit", "1", "--speed-time", "60", "-A", net::USER_AGENT, "--", url])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run curl: {e}"))?;
    let body = BufReader::with_capacity(256 * 1024, curl.stdout.take().ok_or("can't read from curl")?);
    let mut r = Response { curl, body, length: None };
    match read_head(&mut r.body) {
        Some((200, length)) => {
            r.length = length;
            Ok(r)
        }
        Some((status, _)) => Err(format!("{url} returned HTTP {status}")),
        None => Err(format!("can't reach {host} ({})", r.error())),
    }
}

/// Status and length of the final answer. Before it come the ones that redirected to it.
fn read_head(r: &mut impl BufRead) -> Option<(u32, Option<u64>)> {
    loop {
        let mut line = String::new();
        r.read_line(&mut line).ok()?;
        let status: u32 = line.strip_prefix("HTTP/")?.split_whitespace().nth(1)?.parse().ok()?;
        let (mut length, mut moved) = (None, false);
        loop {
            line.clear();
            if r.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let Some((name, value)) = line.trim_end().split_once(':') else { break };
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().ok();
            }
            moved |= name.eq_ignore_ascii_case("location");
        }
        if !(100..200).contains(&status) && !((300..400).contains(&status) && moved) {
            return Some((status, length));
        }
    }
}

// ------------------------------------------------------------------ what's in use

/// True once the browser is closed.
pub fn engine_free(layout: &Layout) -> bool {
    !engine_running(&layout.engine())
}

/// True while Firefox (or Peeg) has this profile open: it keeps a lock on .parentlock.
pub fn profile_in_use(dir: &Path) -> bool {
    use std::os::fd::AsRawFd;
    let Ok(file) = fs::OpenOptions::new().read(true).write(true).open(dir.join(".parentlock")) else { return false };
    unsafe {
        let mut l: libc::flock = std::mem::zeroed();
        l.l_type = libc::F_WRLCK as _;
        l.l_whence = libc::SEEK_SET as _;
        // "Who would be in the way if I locked this?"
        libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut l) == 0 && l.l_type != libc::F_UNLCK as libc::c_short
    }
}

/// The system lets go of the lock when the file closes, however the program ends.
pub struct Lock(#[allow(dead_code)] fs::File);

pub fn lock(path: &Path) -> Option<Lock> {
    let file = fs::OpenOptions::new().write(true).create(true).truncate(false).open(path).ok()?;
    // Try a few times: locked() below holds it for an instant.
    (0..5).any(|i| {
        thread::sleep(Duration::from_millis(20 * i));
        file.try_lock().is_ok()
    })
    .then(|| Lock(file))
}

pub fn locked(path: &Path) -> bool {
    fs::File::open(path).is_ok_and(|f| f.try_lock_shared().is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_final_answer() {
        let head = |s: &str| {
            let mut r = io::Cursor::new(s.to_string());
            let h = read_head(&mut r);
            let mut rest = String::new();
            r.read_to_string(&mut rest).unwrap();
            (h, rest)
        };
        let two = "HTTP/1.1 302 Found\r\nLocation: https://x/y\r\nContent-Length: 0\r\n\r\nHTTP/2 200 \r\ncontent-length: 5\r\n\r\nHTTP/";
        assert_eq!(head(two), (Some((200, Some(5))), "HTTP/".into()));
        assert_eq!(head("HTTP/2 404 \r\n\r\nno"), (Some((404, None)), "no".into()));
        assert_eq!(head("").0, None);
        assert_eq!(head("HTTP/2 200 \r\ncontent-length: 5\r\n").0, None);
    }

    #[test]
    fn esr_profiles_stay_with_esr() {
        let dir = env::temp_dir().join(format!("peeg-test-esr-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(shareable(&dir));
        fs::write(dir.join("compatibility.ini"), "[Compatibility]\nLastPlatformDir=/usr/lib/firefox\n").unwrap();
        assert!(shareable(&dir));
        fs::write(dir.join("compatibility.ini"), "[Compatibility]\nLastPlatformDir=/usr/lib/firefox-esr\n").unwrap();
        assert!(!shareable(&dir));
        fs::write(dir.join("application.ini"), "SourceRepository=https://hg.mozilla.org/releases/mozilla-esr140\n").unwrap();
        fs::write(dir.join("compatibility.ini"), format!("LastPlatformDir={}\n", dir.display())).unwrap();
        assert!(!shareable(&dir));
        let _ = fs::remove_dir_all(&dir);
    }
}
