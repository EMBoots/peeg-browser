//! macOS. Here Peeg Browser is one app, like Firefox itself: Mozilla's Firefox.app with Peeg's
//! programs, settings, name and icon in it.
//!
//! ```text
//! Peeg Browser.app/Contents/
//!   Info.plist                name, icon, file types (Mozilla's, with Peeg's name)
//!   MacOS/Peeg Browser        launcher: what macOS starts (questions about the camera show this name)
//!   MacOS/peeg-tool           Peeg Tool
//!   MacOS/peeg-engine         copy of `firefox` with its own signature (see macho.rs)
//!   MacOS/firefox, XUL, …     Mozilla's files, unchanged
//!   Resources/                Mozilla's files plus peeg.cfg, distribution/policies.json …
//!   Resources/peeg/           theme, Welcome page, icons, version.txt
//! ```
//!
//! The download holds a small app, "Install Peeg Browser", with just the launcher and Peeg Tool.
//! Opening it gets Firefox from Mozilla, builds the app above from it, and opens that. An engine
//! update builds a new app next to the old one and swaps them.

use crate::macho;
pub use crate::unix::*;
use crate::{apply_peeg_files, ctx, engine, icns, update, version_newer, write_if_changed, Layout, Result, VERSION};
use std::env;
use std::ffi::{c_void, CString, OsStr};
use std::fs;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

// ------------------------------------------------------------------ names

pub const LAUNCHER: &str = "Contents/MacOS/Peeg Browser";
pub const TOOL: &str = "Contents/MacOS/peeg-tool";
/// Mozilla's program and Peeg's copy of it.
pub const ENGINE: &str = "firefox";
pub const PEEG_ENGINE: &str = "peeg-engine";
/// Where they are inside the app.
pub const PROGRAMS: &str = "Contents/MacOS";
/// Where the engine keeps its settings files, inside the app.
pub const GRE: &str = "Contents/Resources";
/// Release downloads are named PeegBrowser-<version>.dmg.
pub const PACKAGE: (&str, &str) = ("PeegBrowser-", ".dmg");
/// Mozilla's name for this platform in its release folders.
pub const ENGINE_PLATFORM: &str = "mac";
/// Exit code of `peeg-tool engine install --first-run` when its window was closed.
pub const CANCELLED: i32 = 3;

const APP: &str = "Peeg Browser.app";
const INSTALLER: &str = "Install Peeg Browser.app";
const APP_ID: &str = "io.github.emboots.peeg-browser";

pub fn engine_package(version: &str) -> String {
    format!("Firefox {version}.dmg")
}

pub fn data_dir() -> Option<PathBuf> {
    Some(home()?.join("Library/Application Support/Peeg Browser"))
}

/// Folders that hold a Firefox profiles.ini.
pub fn firefox_data_dirs() -> Vec<PathBuf> {
    home().map(|h| h.join("Library/Application Support/Firefox")).into_iter().collect()
}

pub fn installed_firefox_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/Applications/Firefox.app")];
    dirs.extend(home().map(|h| h.join("Applications/Firefox.app")));
    dirs
}

/// The app a program is in: three levels up from Contents/MacOS/peeg-tool.
pub fn root_of(exe: &Path) -> Option<PathBuf> {
    // The installer runs Peeg Tool for the app it's about to make.
    env::var_os("PEEG_APP").map(PathBuf::from).or_else(|| exe.ancestors().nth(3).map(Path::to_path_buf))
}

/// The folder with the running programs, as put_programs() wants it.
fn own_programs() -> Result<PathBuf> {
    let exe = ctx(env::current_exe().and_then(|e| e.canonicalize()), || "can't find own location".into())?;
    exe.ancestors().nth(3).map(Path::to_path_buf).ok_or_else(|| "this program isn't inside its app".into())
}

// ------------------------------------------------------------------ installing

/// In "Install Peeg Browser" (an app without an engine): set up the real app, open it, and stop here.
pub fn enter_user_copy(program: &str) -> Result<()> {
    if program != LAUNCHER {
        return Ok(());
    }
    let here = own_programs()?;
    if engine::version_of(&here.join(GRE)).is_some() {
        return Ok(());
    }
    let app = app_to_install()?;
    let layout = Layout::at(app.clone());
    if engine::installed_version(&layout).is_some() {
        // Already there: bring its programs up to date. (A newer Peeg stays.)
        let have = fs::read_to_string(layout.peeg_dir().join("version.txt")).unwrap_or_default();
        if !version_newer(have.trim(), VERSION) {
            put_programs(&here, &app)?;
            finish_peeg(&layout)?;
        }
    } else {
        // Run the tool from a plain folder: macOS may not let it start from inside a downloaded app.
        let tmp = env::temp_dir().join(format!("peeg-install-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let code = put_programs(&here, &tmp).map(|_| {
            Command::new(tmp.join(TOOL)).args(["engine", "install", "--first-run"]).env("PEEG_APP", &app).status().ok().and_then(|s| s.code())
        });
        let _ = fs::remove_dir_all(&tmp);
        match code? {
            Some(0) => {}
            Some(CANCELLED) => std::process::exit(0),
            _ => return Err("Peeg Browser couldn't be installed.\n\nCheck your internet connection and open Install Peeg Browser again.".into()),
        }
        update::finish_install(&layout);
    }
    ctx(start_peeg(&layout), || format!("can't open {}", app.display()))?;
    std::process::exit(0)
}

/// Where Peeg is, or else where it goes: the Applications folder, or your own if you may not
/// write to that one.
fn app_to_install() -> Result<PathBuf> {
    let own = home().ok_or("this user has no home folder")?.join("Applications");
    let folders = [PathBuf::from("/Applications"), own.clone()];
    if let Some(app) = folders.iter().map(|f| f.join(APP)).find(|a| a.join(LAUNCHER).is_file()) {
        return Ok(app);
    }
    if folders[0].is_dir() && writable(&folders[0]) {
        return Ok(folders[0].join(APP));
    }
    ctx(fs::create_dir_all(&own), || format!("can't create {}", own.display()))?;
    Ok(own.join(APP))
}

fn writable(dir: &Path) -> bool {
    CString::new(dir.as_os_str().as_bytes()).is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::W_OK) } == 0)
}

/// Put Peeg's programs, settings, name and icon into a freshly unpacked Firefox.app.
pub fn prepare_engine(layout: &Layout, staged: &Path) -> Result<()> {
    put_programs(&own_programs()?, staged)?;
    let new = Layout { root: staged.to_path_buf(), data: layout.data.clone() };
    apply_peeg_files(&new)?;
    brand_engine(&new)?;
    unmark(staged);
    Ok(())
}

/// Firefox has macOS mark every file it writes as "downloaded from the web", also through the programs it
/// starts, like Peeg Tool. macOS wouldn't open an update marked like that. Only for files that were
/// checked: against Mozilla's signature, or the checksums of a Peeg release.
fn unmark(app: &Path) {
    let _ = system("/usr/bin/xattr").args(["-dr", "com.apple.quarantine"]).arg(app).output();
}

/// Peeg's name and icon on the app, and `peeg-engine`: the engine's program with a signature that
/// fits the changed app. Mozilla's `firefox` stays as it is: copy-protected video checks it.
pub fn brand_engine(layout: &Layout) -> Result<bool> {
    let contents = layout.root.join("Contents");
    let info = contents.join("Info.plist");
    let text = ctx(fs::read_to_string(&info), || "can't read the app's Info.plist".into())?;
    let mut changed = write_if_changed(&info, info_plist(&text)?.as_bytes())?;
    changed |= write_if_changed(&contents.join("Resources/peeg.icns"), &icns())?;

    // Each language has the app's name once more.
    for entry in ctx(fs::read_dir(contents.join("Resources")), || "can't read the app".into())?.flatten() {
        let names = entry.path().join("InfoPlist.strings");
        if entry.path().extension() == Some(OsStr::new("lproj")) && names.is_file() {
            changed |= write_if_changed(&names, b"CFBundleName = \"Peeg Browser\";\n")?;
        }
    }
    // Mozilla's signature for the app as a whole, and the permissions that went with it.
    for old in ["CodeResources", "embedded.provisionprofile", "_CodeSignature"] {
        let old = contents.join(old);
        if old.is_dir() { let _ = fs::remove_dir_all(&old); } else { let _ = fs::remove_file(&old); }
    }

    let program = ctx(fs::read(layout.firefox_exe()), || "can't read the engine's program".into())?;
    let signed = macho::sign(program, APP_ID)?;
    let target = layout.peeg_exe();
    if !fs::read(&target).is_ok_and(|have| have == signed) {
        // A new file, not new contents: macOS remembers the signature of a file it has run.
        let tmp = target.with_file_name(format!("peeg-{}.tmp", std::process::id()));
        ctx(fs::write(&tmp, signed).and_then(|_| fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))).and_then(|_| fs::rename(&tmp, &target)), || {
            "can't write peeg-engine".into()
        })?;
        changed = true;
    }
    if changed {
        // The Finder and the Dock look at the app's date to see whether name and icon changed.
        let _ = fs::File::open(&layout.root).and_then(|f| f.set_modified(std::time::SystemTime::now()));
    }
    Ok(changed)
}

/// Firefox's Info.plist with Peeg's name, icon and launcher.
fn info_plist(text: &str) -> Result<String> {
    // The explanations in permission questions ("Only sites you allow within Firefox …") too.
    let mut out = text.replace(">Firefox ", ">Peeg Browser ").replace("within Firefox ", "within Peeg Browser ");
    let about = format!("Peeg Browser {VERSION}");
    for (key, value) in [
        ("CFBundleExecutable", "Peeg Browser"),
        ("CFBundleName", "Peeg Browser"),
        ("CFBundleIdentifier", APP_ID),
        ("CFBundleIconFile", "peeg.icns"),
        ("CFBundleShortVersionString", VERSION),
        ("CFBundleGetInfoString", &about),
    ] {
        let at = value_of(&out, key).ok_or_else(|| format!("Firefox's Info.plist has no {key}"))?;
        out.replace_range(at, value);
    }
    // The icon Firefox brings for newer macOS versions, which would win over ours.
    if let Some(at) = value_of(&out, "CFBundleIconName") {
        let start = out[..at.start].rfind("<key>").unwrap_or(at.start);
        let end = at.end + "</string>".len();
        out.replace_range(start..end, "");
    }
    Ok(out)
}

/// Where the text value of a key is.
fn value_of(plist: &str, key: &str) -> Option<std::ops::Range<usize>> {
    let name = format!("<key>{key}</key>");
    let after = plist.find(&name)? + name.len();
    let start = after + plist[after..].find("<string>")? + "<string>".len();
    if !plist[after..start - "<string>".len()].trim().is_empty() {
        return None; // the value is something else than text
    }
    Some(start..start + plist[start..].find("</string>")?)
}

// ------------------------------------------------------------------ dialogs and starting programs

/// macOS' simple alert windows, which need no app of their own.
mod alert {
    use super::*;
    type Ref = *const c_void;

    #[repr(C)]
    struct Callbacks([u8; 0]);

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFTypeDictionaryKeyCallBacks: Callbacks;
        static kCFTypeDictionaryValueCallBacks: Callbacks;
        static kCFUserNotificationAlertHeaderKey: Ref;
        static kCFUserNotificationAlertMessageKey: Ref;
        static kCFUserNotificationDefaultButtonTitleKey: Ref;
        static kCFUserNotificationAlternateButtonTitleKey: Ref;
        static kCFUserNotificationProgressIndicatorValueKey: Ref;
        fn CFStringCreateWithBytes(alloc: Ref, bytes: *const u8, len: isize, encoding: u32, external: u8) -> Ref;
        fn CFNumberCreate(alloc: Ref, kind: isize, value: *const c_void) -> Ref;
        fn CFDictionaryCreateMutable(alloc: Ref, capacity: isize, keys: *const Callbacks, values: *const Callbacks) -> Ref;
        fn CFDictionarySetValue(dict: Ref, key: Ref, value: Ref);
        fn CFRelease(what: Ref);
        fn CFUserNotificationCreate(alloc: Ref, timeout: f64, flags: usize, error: *mut i32, dict: Ref) -> Ref;
        fn CFUserNotificationUpdate(alert: Ref, timeout: f64, flags: usize, dict: Ref) -> i32;
        fn CFUserNotificationReceiveResponse(alert: Ref, timeout: f64, response: *mut usize) -> i32;
        fn CFUserNotificationCancel(alert: Ref) -> i32;
    }

    pub const STOP: usize = 0;
    pub const NOTE: usize = 1;

    /// Something CoreFoundation gave us to keep.
    struct Owned(Ref);
    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) }
            }
        }
    }

    fn contents(text: &str, buttons: &[&str], progress: Option<f64>) -> Owned {
        unsafe {
            let dict = Owned(CFDictionaryCreateMutable(std::ptr::null(), 0, &raw const kCFTypeDictionaryKeyCallBacks, &raw const kCFTypeDictionaryValueCallBacks));
            let set = |key: Ref, value: Owned| {
                if !value.0.is_null() && !dict.0.is_null() {
                    CFDictionarySetValue(dict.0, key, value.0);
                }
            };
            let string = |s: &str| Owned(CFStringCreateWithBytes(std::ptr::null(), s.as_ptr(), s.len() as isize, 0x0800_0100, 0)); // UTF-8
            set(kCFUserNotificationAlertHeaderKey, string("Peeg Browser"));
            set(kCFUserNotificationAlertMessageKey, string(text));
            for (key, title) in [kCFUserNotificationDefaultButtonTitleKey, kCFUserNotificationAlternateButtonTitleKey].into_iter().zip(buttons) {
                set(key, string(title));
            }
            if let Some(p) = progress {
                set(kCFUserNotificationProgressIndicatorValueKey, Owned(CFNumberCreate(std::ptr::null(), 13, (&raw const p).cast()))); // 13: f64
            }
            dict
        }
    }

    pub struct Alert {
        window: Owned,
        kind: usize,
    }

    impl Alert {
        /// None when there's no desktop to show it on (a remote terminal, say).
        pub fn open(kind: usize, text: &str, buttons: &[&str], progress: Option<f64>) -> Option<Alert> {
            let mut error = 0;
            let window = Owned(unsafe { CFUserNotificationCreate(std::ptr::null(), 0.0, kind, &mut error, contents(text, buttons, progress).0) });
            (!window.0.is_null() && error == 0).then_some(Alert { window, kind })
        }
        /// Which button was clicked. Waits up to `secs` seconds; 0 waits as long as it takes.
        pub fn answer(&self, secs: f64) -> Option<usize> {
            let mut response = 0;
            (unsafe { CFUserNotificationReceiveResponse(self.window.0, secs, &mut response) } == 0).then_some(response & 3)
        }
        pub fn update(&self, text: &str, buttons: &[&str], progress: Option<f64>) {
            unsafe { CFUserNotificationUpdate(self.window.0, 0.0, self.kind, contents(text, buttons, progress).0) };
        }
        pub fn close(&self) {
            unsafe { CFUserNotificationCancel(self.window.0) };
        }
    }
}

pub fn message(text: &str) {
    eprintln!("{text}");
    if let Some(a) = alert::Alert::open(alert::STOP, text, &["OK"], None) {
        a.answer(0.0);
    }
}

/// Retry / Cancel. True for Retry.
pub fn ask_retry(text: &str) -> bool {
    match alert::Alert::open(alert::NOTE, text, &["Retry", "Cancel"], None) {
        Some(a) => a.answer(0.0) == Some(0),
        None => {
            eprintln!("{text}");
            false
        }
    }
}

/// First-start progress window.
pub struct Progress(alert::Alert);

impl Progress {
    pub fn open(title: &str) -> Option<Progress> {
        alert::Alert::open(alert::NOTE, title, &["Cancel"], Some(0.0)).map(Progress)
    }

    /// Its Cancel button stops the download.
    pub fn set(&mut self, percent: u64, text: &str) {
        if self.0.answer(0.01).is_some() {
            std::process::exit(CANCELLED);
        }
        self.0.update(text, &["Cancel"], Some(percent.min(100) as f64 / 100.0));
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Become the engine, so the Dock sees one program.
pub fn launch_engine(cmd: &mut Command) -> io::Result<()> {
    // The engine restarts itself by running this again: the launcher.
    if let Some(programs) = Path::new(cmd.get_program()).parent().map(Path::to_path_buf) {
        cmd.arg0(programs.join("Peeg Browser"));
    }
    Err(cmd.exec())
}

/// Temporary: which of these leaves one Dock icon?
pub fn restarting(layout: &Layout) -> bool {
    let mode = env::var("PEEG_DOCK").unwrap_or_else(|_| "1".into());
    env::remove_var("MOZ_LAUNCHED_CHILD");
    if mode == "3" {
        return false;
    }
    for _ in 0..150 {
        if engine_free(layout) { break; }
        thread::sleep(Duration::from_millis(100));
    }
    eprintln!("restarting, mode {mode}, old one gone: {}", engine_free(layout));
    if mode == "1" {
        return false;
    }
    let mut cmd = Command::new("/usr/bin/open");
    for (key, value) in env::vars().filter(|(k, _)| k.starts_with("MOZ_") || k.starts_with("XRE_")) {
        cmd.arg("--env").arg(format!("{key}={value}"));
    }
    cmd.arg(&layout.root).status().is_ok_and(|s| s.success())
}

/// Open the app the way the Dock does. Right after it closed, macOS may still think it's open.
pub fn start_peeg(layout: &Layout) -> io::Result<()> {
    let mut last = io::Error::other("it didn't start");
    for wait in [0, 1, 2, 4] {
        thread::sleep(Duration::from_secs(wait));
        let out = system("/usr/bin/open").arg(&layout.root).current_dir("/").output()?; // our own folder may just have been replaced
        if out.status.success() {
            return Ok(());
        }
        last = io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Err(last)
}

/// Opened from the browser's menu: Peeg Tool is a text program, so it needs a Terminal window.
pub fn open_in_terminal() -> bool {
    env::current_exe().is_ok_and(|exe| system("/usr/bin/open").args(["-a", "Terminal"]).arg(exe).status().is_ok_and(|s| s.success()))
}

// ------------------------------------------------------------------ checking and unpacking the engine

/// Signed by Mozilla Corporation, with a certificate from Apple. (43AQ936H96 is Mozilla's team at Apple.)
const MOZILLA: &str = "=anchor apple generic and identifier \"org.mozilla.firefox\" and certificate leaf[subject.OU] = \"43AQ936H96\"";

fn verify_app(app: &Path) -> Result<()> {
    run(system("/usr/bin/codesign").args(["--verify", "--deep", "--strict", "-R", MOZILLA]).arg(app), "checking Mozilla's signature")
}

/// The signature is on the app inside the download: unpack_engine checks it before anything is used.
pub fn verify_engine_file(_file: &Path, _version: Option<&str>) -> Result<()> {
    Ok(())
}

pub fn engine_sums(release: &str) -> Result<String> {
    crate::net::get_text(&format!("{release}/SHA512SUMS"))
}

/// Version of a downloaded engine package, from its file name.
pub fn package_version(file: &Path) -> Option<String> {
    let v = file.file_name()?.to_str()?.strip_prefix("Firefox ")?.strip_suffix(".dmg")?;
    (!v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')).then(|| v.to_string())
}

/// An opened disk image.
struct Image(PathBuf);

impl Image {
    fn open(file: &Path) -> Result<Image> {
        let at = env::temp_dir().join(format!("peeg-image-{}", std::process::id()));
        ctx(fs::create_dir_all(&at), || format!("can't create {}", at.display()))?;
        let image = Image(at);
        run(system("/usr/bin/hdiutil").args(["attach", "-readonly", "-nobrowse", "-noautoopen", "-mountpoint"]).arg(&image.0).arg(file), "opening the download")?;
        Ok(image)
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        let _ = system("/usr/bin/hdiutil").args(["detach", "-force"]).arg(&self.0).output();
        let _ = fs::remove_dir(&self.0);
    }
}

pub fn copy_engine(from: &Path, to: &Path) -> Result<()> {
    verify_app(from)?;
    run(system("/usr/bin/ditto").arg("--noqtn").arg(from).arg(to), "copying the engine")
}

/// Unpack an engine package into `dir`. Returns the folder the engine ended up in.
pub fn unpack_engine(package: &Path, dir: &Path) -> Result<PathBuf> {
    let image = Image::open(package)?;
    ctx(fs::create_dir_all(dir), || format!("can't create {}", dir.display()))?;
    let app = dir.join("Firefox.app");
    copy_engine(&image.0.join("Firefox.app"), &app)?;
    Ok(app)
}

// ------------------------------------------------------------------ what's running

/// Is a browser running from this engine (i.e. Peeg itself, not Firefox)?
pub fn engine_running(engine_dir: &Path) -> bool {
    let Ok(dir) = engine_dir.join("../MacOS").canonicalize() else { return false };
    processes().iter().any(|exe| exe.parent() == Some(&dir) && matches!(exe.file_name().and_then(OsStr::to_str), Some("peeg-engine" | "firefox")))
}

/// The program file of every running process.
fn processes() -> Vec<PathBuf> {
    let mut pids = vec![0i32; 16 * 1024];
    let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * size_of::<i32>()) as i32) };
    pids.truncate(n.max(0) as usize);
    pids.iter()
        .filter_map(|&pid| {
            let mut path = vec![0u8; 4096];
            let n = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
            path.truncate(n.max(0) as usize);
            (n > 0).then(|| PathBuf::from(std::ffi::OsString::from_vec(path)))
        })
        .collect()
}

// ------------------------------------------------------------------ installing a Peeg update

/// Take the new programs out of the downloaded disk image, let the new Peeg Tool put its files in
/// place (it also records that the update finished), and start Peeg again.
pub fn install_peeg(layout: &Layout, package: &Path, restart: bool) -> Result<()> {
    let image = Image::open(package)?;
    put_programs(&image.0.join(INSTALLER), &layout.root)?;
    unmark(&layout.root);
    drop(image);
    finish_peeg(layout)?;
    unmark(&layout.root); // it wrote some more
    if restart {
        ctx(start_peeg(layout), || "can't start Peeg Browser again".into())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLIST: &str = "<dict>\n\t<key>CFBundleTypeName</key>\n\t<string>HTML</string>\n\t<key>CFBundleExecutable</key>\n\t<string>firefox</string>\n\t\
        <key>CFBundleGetInfoString</key>\n\t<string>Firefox 162.0.2</string>\n\t<key>CFBundleIconFile</key>\n\t<string>firefox.icns</string>\n\t\
        <key>CFBundleIconName</key>\n\t<string>AppIcon</string>\n\t<key>CFBundleIdentifier</key>\n\t<string>org.mozilla.firefox</string>\n\t\
        <key>CFBundleName</key>\n\t<string>Firefox</string>\n\t<key>CFBundleShortVersionString</key>\n\t<string>162.0.2</string>\n\t\
        <key>NSSupports</key>\n\t<true/>\n\t<key>NSCameraUsageDescription</key>\n\t<string>Only sites you allow within Firefox will be able to use the camera.</string>\n</dict>\n";

    #[test]
    fn renames_the_app() {
        let out = info_plist(PLIST).unwrap();
        for (key, value) in [("CFBundleName", "Peeg Browser"), ("CFBundleExecutable", "Peeg Browser"), ("CFBundleIdentifier", APP_ID), ("CFBundleTypeName", "HTML")] {
            assert_eq!(&out[value_of(&out, key).unwrap()], value);
        }
        assert!(!out.contains("Firefox") && !out.contains("AppIcon") && !out.contains("CFBundleIconName"));
        assert!(out.contains("within Peeg Browser will"));
        assert_eq!(info_plist(&out).unwrap(), out);
        assert_eq!(value_of(PLIST, "NSSupports"), None);
        assert!(info_plist("<dict/>").is_err());
    }

    #[test]
    fn version_from_file_name() {
        assert_eq!(package_version(Path::new("/tmp/Firefox 162.0.2.dmg")).as_deref(), Some("162.0.2"));
        assert_eq!(package_version(Path::new("Firefox ../x.dmg")), None);
    }

    #[test]
    fn finds_programs_running_from_an_app() {
        let app = env::temp_dir().join(format!("peeg-test-run-{}.app", std::process::id()));
        let (programs, res) = (app.join("Contents/MacOS"), app.join(GRE));
        fs::create_dir_all(&programs).unwrap();
        fs::create_dir_all(&res).unwrap();
        // This test program itself, which waits when told to: macOS stops copies of its own programs.
        fs::copy(env::current_exe().unwrap(), programs.join("peeg-engine")).unwrap();
        assert!(!engine_running(&res));
        let mut p = Command::new(programs.join("peeg-engine")).args(["--ignored", "--exact", "os::tests::waits"]).spawn().unwrap();
        thread::sleep(Duration::from_millis(500));
        assert!(engine_running(&res));
        let _ = p.kill();
        let _ = p.wait();
        assert!(!engine_running(&res));
        let _ = fs::remove_dir_all(&app);
    }

    #[test]
    #[ignore]
    fn waits() {
        thread::sleep(Duration::from_secs(20));
    }
}
