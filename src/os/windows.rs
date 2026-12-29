//! Windows: WinHTTP downloads, Authenticode checks, process and file locks, message boxes,
//! and the Inno Setup installer for Peeg's own updates.

use crate::{brand, copy_dir, ctx, net, Layout, Result};
use std::ffi::{c_void, OsStr};
use std::fs;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

// ------------------------------------------------------------------ names

pub const LAUNCHER: &str = "Peeg Browser.exe";
pub const TOOL: &str = "Peeg Tool.exe";
/// Mozilla's program in the engine folder, and Peeg's relabelled copy of it (see brand.rs).
pub const ENGINE: &str = "firefox.exe";
pub const PEEG_ENGINE: &str = "peeg.exe";
/// Where the engine keeps its settings files, inside an engine folder: right there.
pub const GRE: &str = "";
/// And its programs: there too.
pub const PROGRAMS: &str = "";
/// Release downloads are named PeegBrowser-<version>-setup.exe.
pub const PACKAGE: (&str, &str) = ("PeegBrowser-", "-setup.exe");
/// Mozilla's name for this platform in its release folders.
pub const ENGINE_PLATFORM: &str = "win64";
/// Exit code of `peeg-tool engine install --first-run` when its window was closed (not used here).
pub const CANCELLED: i32 = 3;

pub fn engine_package(version: &str) -> String {
    format!("Firefox Setup {version}.exe")
}

pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| Path::new(&a).join("Peeg Browser"))
}

/// Folders that hold a Firefox profiles.ini.
pub fn firefox_data_dirs() -> Vec<PathBuf> {
    std::env::var_os("APPDATA").map(|a| Path::new(&a).join("Mozilla").join("Firefox")).into_iter().collect()
}

/// May Peeg share this profile without being asked to?
pub fn shareable(_profile: &Path) -> bool {
    true
}

pub fn installed_firefox_dirs() -> Vec<PathBuf> {
    ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(|var| std::env::var_os(var))
        .map(|base| Path::new(&base).join("Mozilla Firefox"))
        .collect()
}

/// (Linux switches to the copy in your home folder here.)
pub fn enter_user_copy(_program: &str) -> Result<()> {
    Ok(())
}

/// Nothing to add to a new engine before it moves into place.
pub fn prepare_engine(_layout: &Layout, _staged: &Path) -> Result<()> {
    Ok(())
}

pub fn copy_engine(from: &Path, to: &Path) -> Result<()> {
    ctx(copy_dir(from, to), || format!("can't copy Firefox from {}", from.display())).map(|_| ())
}

pub fn brand_engine(layout: &Layout) -> Result<bool> {
    brand::apply(layout)
}

// ------------------------------------------------------------------ message boxes and starting programs

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

fn message_box(text: &str, kind: u32) -> i32 {
    let (t, c) = (wide(text), wide("Peeg Browser"));
    unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), kind | 0x1_0000) } // MB_SETFOREGROUND
}

pub fn message(text: &str) {
    message_box(text, 0x10); // MB_ICONERROR
}

/// Retry / Cancel. True for Retry.
pub fn ask_retry(text: &str) -> bool {
    message_box(text, 0x5 | 0x40) == 4 // MB_RETRYCANCEL | MB_ICONINFORMATION → IDRETRY
}

/// Start the updater without a console window.
pub fn no_console(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(0x0800_0000)
}

/// Start Peeg Browser again after an update.
pub fn start_peeg(layout: &Layout) -> std::io::Result<()> {
    Command::new(layout.launcher_exe()).current_dir(&layout.root).spawn().map(|_| ())
}

/// Start the engine.
pub fn launch_engine(cmd: &mut Command) -> std::io::Result<()> {
    cmd.spawn().map(|_| ())
}

/// First-start progress window. On Windows, Peeg Tool's own console window shows it.
pub struct Progress;

impl Progress {
    pub fn open(_title: &str) -> Option<Progress> { None }
    pub fn set(&mut self, _percent: u64, _text: &str) {}
}

// ------------------------------------------------------------------ downloads (WinHTTP)

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// An open HTTPS GET response. Redirects are followed by WinHTTP.
pub struct Response {
    session: *mut c_void,
    connect: *mut c_void,
    request: *mut c_void,
    pub length: Option<u64>,
}

impl Drop for Response {
    fn drop(&mut self) {
        use windows_sys::Win32::Networking::WinHttp::WinHttpCloseHandle;
        unsafe {
            for h in [self.request, self.connect, self.session] {
                if !h.is_null() {
                    WinHttpCloseHandle(h);
                }
            }
        }
    }
}

impl Read for Response {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use windows_sys::Win32::Networking::WinHttp::WinHttpReadData;
        let mut n = 0u32;
        let want = buf.len().min(u32::MAX as usize) as u32;
        if unsafe { WinHttpReadData(self.request, buf.as_mut_ptr() as *mut c_void, want, &mut n) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(n as usize)
    }
}

pub fn get(url: &str) -> Result<Response> {
    use windows_sys::Win32::Networking::WinHttp::*;

    let rest = url.strip_prefix("https://").ok_or_else(|| format!("not an https address: {url}"))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().map_err(|_| format!("bad address: {url}"))?),
        None => (hostport, 443),
    };
    let fail = |what: &str| format!("can't reach {host} ({what}: {})", std::io::Error::last_os_error());

    unsafe {
        let mut r = Response { session: std::ptr::null_mut(), connect: std::ptr::null_mut(), request: std::ptr::null_mut(), length: None };
        r.session = WinHttpOpen(wide(net::USER_AGENT).as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0);
        if r.session.is_null() {
            return Err(fail("open"));
        }
        WinHttpSetTimeouts(r.session, 20_000, 20_000, 30_000, 60_000);
        r.connect = WinHttpConnect(r.session, wide(host).as_ptr(), port, 0);
        if r.connect.is_null() {
            return Err(fail("connect"));
        }
        r.request = WinHttpOpenRequest(r.connect, wide("GET").as_ptr(), wide(path).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
        if r.request.is_null() {
            return Err(fail("request"));
        }
        if WinHttpSendRequest(r.request, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 {
            return Err(fail("send"));
        }
        if WinHttpReceiveResponse(r.request, std::ptr::null_mut()) == 0 {
            return Err(fail("response"));
        }
        let query_num = |level: u32| -> Option<u64> {
            let mut v = 0u32;
            let mut len = 4u32;
            let ok = WinHttpQueryHeaders(r.request, level | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), &mut v as *mut u32 as *mut c_void, &mut len, std::ptr::null_mut());
            (ok != 0).then_some(v as u64)
        };
        let status = query_num(WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
        if status != 200 {
            return Err(format!("{url} returned HTTP {status}"));
        }
        r.length = query_num(WINHTTP_QUERY_CONTENT_LENGTH);
        Ok(r)
    }
}

// ------------------------------------------------------------------ checking and unpacking the engine

/// Check a file's Authenticode signature with Windows (WinVerifyTrust): it must be valid,
/// and the signing certificate's organization must be `org`.
fn verify_signature(path: &Path, org: &str) -> Result<()> {
    use windows_sys::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_ATTR_TYPE};
    use windows_sys::Win32::Security::WinTrust::*;

    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut file: WINTRUST_FILE_INFO = std::mem::zeroed();
        file.cbStruct = std::mem::size_of::<WINTRUST_FILE_INFO>() as u32;
        file.pcwszFilePath = wide.as_ptr();

        let mut data: WINTRUST_DATA = std::mem::zeroed();
        data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_NONE;
        data.dwUnionChoice = WTD_CHOICE_FILE;
        data.Anonymous.pFile = &mut file;
        data.dwStateAction = WTD_STATEACTION_VERIFY;

        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let status = WinVerifyTrust(std::ptr::null_mut(), &mut action, &mut data as *mut _ as *mut _);

        let mut signer_org = String::new();
        if status == 0 {
            let prov = WTHelperProvDataFromStateData(data.hWVTStateData);
            if !prov.is_null() {
                let sgnr = WTHelperGetProvSignerFromChain(prov, 0, 0, 0);
                if !sgnr.is_null() && !(*sgnr).pasCertChain.is_null() {
                    let cert = (*(*sgnr).pasCertChain).pCert;
                    let oid = b"2.5.4.10\0"; // organization name
                    let mut buf = [0u16; 256];
                    let n = CertGetNameStringW(cert, CERT_NAME_ATTR_TYPE, 0, oid.as_ptr() as *const _, buf.as_mut_ptr(), buf.len() as u32);
                    if n > 1 {
                        signer_org = String::from_utf16_lossy(&buf[..n as usize - 1]);
                    }
                }
            }
        }
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(std::ptr::null_mut(), &mut action, &mut data as *mut _ as *mut _);

        if status != 0 {
            return Err(format!("the download isn't validly signed (code {:#x})", status as u32));
        }
        if signer_org != org {
            return Err(format!("the download is signed by \"{signer_org}\", not {org}"));
        }
    }
    Ok(())
}

/// The engine download must be signed by Mozilla.
pub fn verify_engine_file(file: &Path, _version: Option<&str>) -> Result<()> {
    verify_signature(file, "Mozilla Corporation")
}

/// Mozilla's checksum list for a release folder. (The file itself is signed too, see above.)
pub fn engine_sums(release: &str) -> Result<String> {
    net::get_text(&format!("{release}/SHA512SUMS"))
}

/// Version of a downloaded engine package, from its file name. Not needed here: its signature is enough.
pub fn package_version(_file: &Path) -> Option<String> {
    None
}

/// Unpack an engine package into `dir`. Returns the folder the engine ended up in.
pub fn unpack_engine(package: &Path, dir: &Path) -> Result<PathBuf> {
    let status = Command::new(package)
        .arg(format!("/ExtractDir={}", dir.display()))
        .status()
        .map_err(|e| format!("can't unpack the engine: {e}"))?;
    let core = dir.join("core");
    (status.success() && core.join(ENGINE).is_file()).then_some(core).ok_or_else(|| "unpacking the engine failed".into())
}

// ------------------------------------------------------------------ what's running, what's in use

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

/// Is a browser running from this engine folder (i.e. Peeg itself, not Firefox)?
pub fn engine_running(engine_dir: &Path) -> bool {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    use windows_sys::Win32::System::Threading::*;
    let want = [PEEG_ENGINE, ENGINE].map(|n| engine_dir.join(n));
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut ok = Process32FirstW(snap, &mut entry) != 0;
        while ok && !found {
            let name_len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..name_len]);
            if want.iter().any(|w| w.ends_with(name.to_lowercase())) {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                if !h.is_null() {
                    let mut buf = [0u16; 1024];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0 {
                        let path = PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize]));
                        found = want.iter().any(|w| crate::same_path(&path, w));
                    }
                    CloseHandle(h);
                }
            }
            ok = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
        found
    }
}

/// True while Firefox (or Peeg) has this profile open. Firefox holds parent.lock open
/// with no sharing, so opening it fails exactly while the profile is in use.
pub fn profile_in_use(dir: &Path) -> bool {
    let lock = dir.join("parent.lock");
    lock.exists() && fs::OpenOptions::new().read(true).open(&lock).is_err()
}

/// Windows holds the lock: the file is open with no sharing and deletes itself when closed, so
/// a crash or power cut can't leave it behind.
pub struct Lock(#[allow(dead_code)] fs::File);

pub fn lock(path: &Path) -> Option<Lock> {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .access_mode(0x4000_0000 | 0x0001_0000) // GENERIC_WRITE | DELETE
        .share_mode(0)
        .custom_flags(0x0400_0000) // FILE_FLAG_DELETE_ON_CLOSE
        .open(path)
        .map(Lock)
        .ok()
}

pub fn locked(path: &Path) -> bool {
    path.exists() && fs::File::open(path).is_err()
}

// ------------------------------------------------------------------ installing a Peeg update

#[link(name = "kernel32")]
extern "system" {
    fn SetErrorMode(mode: u32) -> u32;
}

/// Run the downloaded installer. It works silently, its last step (`Peeg Tool repair`) calls
/// `update::finish_install()`, and it starts Peeg again when PEEGRESTART=1. It replaces this
/// program, so the caller has to exit.
pub fn install_peeg(layout: &Layout, package: &Path, restart: bool) -> Result<()> {
    let mut cmd = Command::new(package);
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
    started.map(|_| ()).map_err(|e| format!("can't run the Peeg installer: {e}"))
}
