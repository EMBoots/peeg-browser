//! Shared code for the Peeg Browser launcher (`peeg`) and Peeg Tool (`peeg-tool`).
//!
//! Program folder (installed to `%LOCALAPPDATA%\Programs\Peeg Browser` by the installer):
//!
//! ```text
//! Peeg Browser.exe   launcher
//! Peeg Tool.exe      engine / update / import tool
//! engine\            Firefox engine (downloaded from Mozilla) plus Peeg's config
//! peeg\              theme stylesheet, Welcome page, icons, version.txt
//! ```
//!
//! Data folder (`%APPDATA%\Peeg Browser`, or the program folder itself in portable mode):
//!
//! ```text
//! peeg.ini           which profile to use
//! profile\           Peeg's own profile (used when not sharing Firefox's)
//! updates\           update downloads and state.json (read by the Update button)
//! ```
//!
//! On Linux the same two folders are `~/.local/share/peeg-browser` (with `peeg-browser` and
//! `peeg-tool` as the programs) and `~/.config/peeg-browser`. On macOS everything in the first one is
//! inside the app, `Peeg Browser.app`, and the second one is `~/Library/Application Support/Peeg Browser`.
//! What differs between the systems is in `os/windows.rs`, `os/linux.rs` and `os/macos.rs`.

#[cfg(windows)]
pub mod brand;
pub mod engine;
#[cfg(any(target_os = "macos", test))]
pub mod macho;
pub mod net;
#[cfg_attr(windows, path = "os/windows.rs")]
#[cfg_attr(target_os = "macos", path = "os/macos.rs")]
#[cfg_attr(not(any(windows, target_os = "macos")), path = "os/linux.rs")]
pub mod os;
pub mod profiles;
#[cfg(unix)]
#[path = "os/unix.rs"]
mod unix;
pub mod update;

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO: &str = "EMBoots/peeg-browser";

pub const POLICIES: &str = include_str!("../assets/policies.json");
pub const AUTOCONFIG: &str = include_str!("../assets/autoconfig.js");
pub const PEEG_CFG: &str = include_str!("../assets/peeg.cfg");
pub const CHROME_CSS: &str = include_str!("../assets/peeg-chrome.css");
pub const ICON: &[u8] = include_bytes!("../assets/peeg.ico");
pub const LOGO: &[u8] = include_bytes!("../assets/peeg-logo.png");
pub const WELCOME_HTML: &str = include_str!("../assets/welcome.html");

/// Standard base64, for embedding the logo in the Welcome page.
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

pub type Result<T> = std::result::Result<T, String>;

pub fn ctx<T>(r: io::Result<T>, what: impl FnOnce() -> String) -> Result<T> {
    r.map_err(|e| format!("{}: {e}", what()))
}

// ------------------------------------------------------------------ layout and settings

/// The engine's settings files, inside an engine folder or app.
pub fn settings_in(engine: &Path) -> PathBuf {
    if os::GRE.is_empty() { engine.to_path_buf() } else { engine.join(os::GRE) }
}

/// One of the engine's programs, inside an engine folder or app. (A plain path, without "..": on macOS
/// the engine finds the app it belongs to by the path it was started with.)
pub fn program_in(engine: &Path, name: &str) -> PathBuf {
    engine.join(os::PROGRAMS).join(name)
}

pub struct Layout {
    /// Program folder: the executables, engine\ and peeg\. On macOS, the app.
    pub root: PathBuf,
    /// Data folder: peeg.ini, profile\, updates\.
    pub data: PathBuf,
}

impl Layout {
    pub fn from_exe() -> Result<Self> {
        let exe = ctx(env::current_exe(), || "can't find own location".into())?;
        #[cfg(target_os = "macos")]
        let root = os::root_of(&exe).ok_or("this program isn't inside its app")?;
        #[cfg(not(target_os = "macos"))]
        let root = exe.parent().ok_or("executable has no folder")?.to_path_buf();
        Ok(Self::at(root))
    }

    pub fn at(root: PathBuf) -> Self {
        let data = if let Some(d) = env::var_os("PEEG_DATA_DIR") {
            PathBuf::from(d)
        } else if !cfg!(target_os = "macos") && (root.join("portable").exists() || root.join("profile").is_dir()) {
            // (Never on macOS: updates replace the app, and would take the data with it.)
            root.clone()
        } else {
            os::data_dir().unwrap_or_else(|| root.clone())
        };
        Layout { root, data }
    }

    /// What an engine update replaces: the engine folder. On macOS, the whole app.
    pub fn engine_home(&self) -> PathBuf { if cfg!(target_os = "macos") { self.root.clone() } else { self.root.join("engine") } }
    /// The engine's settings files, in there.
    pub fn engine(&self) -> PathBuf { settings_in(&self.engine_home()) }
    /// A folder next to engine_home(), for a new, an old or a half-unpacked engine.
    pub fn beside_engine(&self, what: &str) -> PathBuf {
        let name = self.engine_home().file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.engine_home().with_file_name(if cfg!(target_os = "macos") { format!(".{name}.{what}") } else { format!("{name}.{what}") })
    }
    pub fn firefox_exe(&self) -> PathBuf { program_in(&self.engine_home(), os::ENGINE) }
    /// The same program under Peeg's name (on Windows also with its icon, see brand.rs). This is the one that runs.
    pub fn peeg_exe(&self) -> PathBuf { program_in(&self.engine_home(), os::PEEG_ENGINE) }
    pub fn peeg_dir(&self) -> PathBuf { if cfg!(target_os = "macos") { self.engine() } else { self.root.clone() }.join("peeg") }
    pub fn launcher_exe(&self) -> PathBuf { self.root.join(os::LAUNCHER) }
    pub fn tool_exe(&self) -> PathBuf { self.root.join(os::TOOL) }
    pub fn own_profile(&self) -> PathBuf { self.data.join("profile") }
    pub fn config_file(&self) -> PathBuf { self.data.join("peeg.ini") }
    pub fn updates_dir(&self) -> PathBuf { self.data.join("updates") }

    /// `profile=` from peeg.ini, if set.
    fn profile_setting(&self) -> Option<String> {
        let text = fs::read_to_string(self.config_file()).unwrap_or_default();
        text.lines()
            .filter_map(|l| l.split_once('=').filter(|(k, _)| k.trim().eq_ignore_ascii_case("profile")).map(|(_, v)| v.trim().to_string()))
            .find(|v| !v.is_empty())
    }

    /// The profile Peeg opens. peeg.ini `profile=`:
    /// - not set, or `firefox`: Firefox's default profile, shared live with Firefox
    ///   (Peeg's own profile if Firefox isn't set up on this PC)
    /// - `profile`: Peeg's own, separate profile
    /// - anything else: that profile folder
    pub fn profile(&self) -> PathBuf {
        match self.profile_setting() {
            None => profiles::firefox_default_profile().unwrap_or_else(|| self.own_profile()),
            Some(v) if v.eq_ignore_ascii_case("firefox") => {
                profiles::firefox_default_profile().unwrap_or_else(|| self.own_profile())
            }
            Some(v) => {
                let p = PathBuf::from(v);
                if p.is_absolute() { p } else { self.data.join(p) }
            }
        }
    }

    pub fn uses_own_profile(&self) -> bool {
        same_path(&self.profile(), &self.own_profile())
    }

    /// Following Firefox's default profile (the default setting)?
    pub fn follows_firefox(&self) -> bool {
        !self.uses_own_profile() && self.profile_setting().is_none_or(|v| v.eq_ignore_ascii_case("firefox"))
    }

    /// Point Peeg at another profile folder, or back at its own with `None`.
    pub fn set_profile(&self, p: Option<&Path>) -> Result<()> {
        self.write_profile_setting(&match p {
            Some(p) => p.display().to_string(),
            None => "profile".to_string(),
        })
    }

    /// Share Firefox's default profile (follows it if Firefox's default changes).
    pub fn follow_firefox(&self) -> Result<()> {
        self.write_profile_setting("firefox")
    }

    fn write_profile_setting(&self, value: &str) -> Result<()> {
        let text = format!(
            "# Peeg Browser settings. Change with Peeg Tool, or edit by hand.\n\
             # profile = which profile Peeg opens:\n\
             #   firefox  Firefox's default profile, shared with Firefox (the default)\n\
             #   profile  Peeg's own separate profile\n\
             #   a folder any other profile folder (relative paths are inside this folder)\n\
             profile={value}\n"
        );
        ctx(fs::create_dir_all(&self.data), || "can't create the data folder".into())?;
        ctx(fs::write(self.config_file(), text), || "can't write peeg.ini".into())
    }
}

/// Arguments to pass on to the engine. Windows opens links with `-osint -url "<link>"`. The engine
/// only accepts `-osint` when nothing else is on its command line, and Peeg always adds the
/// profile, so its check is done here instead: exactly those three arguments and a link or file
/// that can't be taken for an option. Anything else is refused, so a link another app didn't
/// quote properly can't smuggle in options.
pub fn link_args(args: Vec<OsString>) -> Result<Vec<OsString>> {
    if !args.iter().any(|a| a.eq_ignore_ascii_case("-osint")) {
        return Ok(args);
    }
    match args.as_slice() {
        [osint, url, link]
            if osint.eq_ignore_ascii_case("-osint")
                && url.eq_ignore_ascii_case("-url")
                && !link.is_empty()
                && !link.to_string_lossy().starts_with(['-', '/']) =>
        {
            Ok(vec!["-url".into(), link.clone()])
        }
        _ => Err("That link couldn't be opened: the app that sent it passed it in a form Peeg Browser doesn't accept.".into()),
    }
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

pub fn copy_dir(src: &Path, dst: &Path) -> io::Result<u64> {
    fs::create_dir_all(dst)?;
    let mut bytes = 0;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        if entry.file_type()?.is_symlink() && !entry.path().exists() {
            continue; // a link to nothing
        }
        let to = dst.join(entry.file_name());
        if fs::metadata(entry.path())?.is_dir() {
            bytes += copy_dir(&entry.path(), &to)?;
        } else {
            bytes += fs::copy(entry.path(), &to)?;
        }
    }
    Ok(bytes)
}

/// Compare dotted versions like "162.0.1" (suffixes such as "b3" or "esr" are ignored).
pub fn version_newer(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim_start_matches('v')
            .split('.')
            .map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0))
            .collect()
    };
    parse(a) > parse(b)
}

// ------------------------------------------------------------------ Peeg's files inside the engine

/// The Peeg icon as a macOS .icns file: a list of (type, length, PNG).
pub fn icns() -> Vec<u8> {
    let mut body = Vec::new();
    // 16 to 256 pixels, and the same images as the double-density version of the size below.
    for (kind, size) in [(b"icp4", 16), (b"ic11", 32), (b"icp5", 32), (b"ic12", 64), (b"icp6", 64), (b"ic07", 128), (b"ic13", 256), (b"ic08", 256)] {
        if let Some(png) = icon_png(size) {
            body.extend_from_slice(kind);
            body.extend_from_slice(&(png.len() as u32 + 8).to_be_bytes());
            body.extend_from_slice(png);
        }
    }
    let mut out = b"icns".to_vec();
    out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
    out.extend(body);
    out
}

/// One size of the Peeg icon as a PNG (peeg.ico holds PNGs).
pub fn icon_png(size: u32) -> Option<&'static [u8]> {
    let count = u16::from_le_bytes(ICON[4..6].try_into().unwrap()) as usize;
    (0..count).map(|i| &ICON[6 + 16 * i..22 + 16 * i]).find(|e| if e[0] == 0 { 256 } else { e[0] as u32 } == size).map(|e| {
        let num = |at: usize| u32::from_le_bytes(e[at..at + 4].try_into().unwrap()) as usize;
        &ICON[num(12)..num(12) + num(8)]
    })
}

pub fn write_if_changed(path: &Path, data: &[u8]) -> Result<bool> {
    if fs::read(path).map(|d| d == data).unwrap_or(false) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        ctx(fs::create_dir_all(dir), || format!("can't create {}", dir.display()))?;
    }
    ctx(fs::write(path, data), || format!("can't write {}", path.display()))?;
    Ok(true)
}

/// Write Peeg's config, policies, theme and icons into place. Cheap when nothing changed,
/// so the launcher runs it every time.
pub fn apply_peeg_files(layout: &Layout) -> Result<usize> {
    let e = layout.engine();
    let p = layout.peeg_dir();
    let welcome = WELCOME_HTML
        .replace("{{LOGO}}", &base64(LOGO))
        .replace("{{VERSION}}", VERSION)
        .replace("{{KEY}}", if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" })
        .replace("{{ENGINE}}", &engine::version_of(&e).unwrap_or_default());
    let mut files: Vec<(PathBuf, &[u8])> = vec![
        (p.join("welcome.html"), welcome.as_bytes()),
        (e.join("defaults").join("pref").join("autoconfig.js"), AUTOCONFIG.as_bytes()),
        (e.join("peeg.cfg"), PEEG_CFG.as_bytes()),
        (e.join("distribution").join("policies.json"), POLICIES.as_bytes()),
        (p.join("peeg-chrome.css"), CHROME_CSS.as_bytes()),
        (p.join("peeg-logo.png"), LOGO),
        (p.join("peeg.ico"), ICON),
        (p.join("version.txt"), VERSION.as_bytes()),
    ];
    // The engine's window icons. On Linux these are used when the system has no icon called peeg-browser.
    // (macOS shows the app's icon.)
    if cfg!(windows) {
        files.push((e.join("browser/chrome/icons/default/main-window.ico"), ICON));
        files.push((e.join("chrome/icons/default/main-window.ico"), ICON));
    } else if cfg!(target_os = "linux") {
        for size in [16, 32, 48, 64, 128] {
            for name in ["default", "peeg-browser"] {
                files.extend(icon_png(size).map(|png| (e.join(format!("browser/chrome/icons/default/{name}{size}.png")), png)));
            }
        }
    }
    let mut n = 0;
    for (path, data) in files {
        if write_if_changed(&path, data)? {
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn icon_sizes() {
        for size in [16u32, 32, 48, 64, 128, 256] {
            let png = icon_png(size).unwrap();
            assert!(png.starts_with(b"\x89PNG") && png[16..20] == size.to_be_bytes(), "{size}");
        }
        assert!(icon_png(17).is_none());
    }

    #[test]
    fn icns_is_complete() {
        let f = icns();
        assert!(f.starts_with(b"icns") && f[4..8] == (f.len() as u32).to_be_bytes());
        let (mut at, mut n) = (8, 0);
        while at < f.len() {
            assert!(f[at + 8..].starts_with(b"\x89PNG"));
            at += u32::from_be_bytes(f[at + 4..at + 8].try_into().unwrap()) as usize;
            n += 1;
        }
        assert_eq!((at, n), (f.len(), 8));
    }

    #[test]
    fn welcome_page_is_filled_in() {
        let page = WELCOME_HTML.replace("{{LOGO}}", &base64(LOGO)).replace("{{VERSION}}", VERSION).replace("{{KEY}}", "Ctrl").replace("{{ENGINE}}", "1.0");
        assert!(!page.contains("{{"));
        assert!(page.contains("Welcome to <span>Peeg</span>"));
        assert!(!page.contains("<script"));
    }

    #[test]
    fn links_from_windows() {
        let v = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(link_args(v(&["-osint", "-url", "https://a.b/?q=1"])).unwrap(), v(&["-url", "https://a.b/?q=1"]));
        assert_eq!(link_args(v(&["https://a.b"])).unwrap(), v(&["https://a.b"]));
        assert_eq!(link_args(v(&[])).unwrap(), v(&[]));
        for bad in [&["-osint", "-url", "x", "-profile", "y"][..], &["-osint", "-url", "-profile"], &["-osint"], &["-url", "x", "-osint"]] {
            assert!(link_args(v(bad)).is_err(), "{bad:?}");
        }
    }
}
