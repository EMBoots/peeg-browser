//! Peeg Browser.exe: finishes a pending update, sets up the engine on first run,
//! keeps Peeg's files in place, and starts the browser. Arguments (URLs, files) pass through.
#![windows_subsystem = "windows"]

use peeg::profiles::{engine_running, profile_in_use};
use peeg::{apply_peeg_files, brand, link_args, update, update::State, Layout, Result};
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut core::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

fn message_box(text: &str, kind: u32) -> i32 {
    let wide = |s: &str| OsStr::new(s).encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (t, c) = (wide(text), wide("Peeg Browser"));
    unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), kind | 0x1_0000) } // MB_SETFOREGROUND
}

fn message(text: &str) {
    message_box(text, 0x10); // MB_ICONERROR
}

/// Retry / Cancel. True for Retry.
fn ask_retry(text: &str) -> bool {
    message_box(text, 0x5 | 0x40) == 4 // MB_RETRYCANCEL | MB_ICONINFORMATION → IDRETRY
}

/// Check `f` for up to `secs` seconds; true as soon as it holds.
fn wait_until(secs: u64, f: impl Fn() -> bool) -> bool {
    for _ in 0..secs * 5 {
        if f() {
            return true;
        }
        sleep(Duration::from_millis(200));
    }
    f()
}

fn run() -> Result<()> {
    let layout = Layout::from_exe()?;
    let args = link_args(std::env::args_os().skip(1).collect())?;

    // An update is being installed right now: starting the engine would get in its way.
    // (Not while the browser is open: then the update is waiting for it to close.)
    if update::installing(&layout) && !engine_running(&layout.engine()) {
        wait_until(60, || !update::installing(&layout));
    }

    // A downloaded update is waiting: install it first, like Firefox does on startup.
    // Not while Peeg is open (the start is handed to the open window), and not when a link was
    // clicked: the updater can't pass it on, so the link opens now and the update waits.
    if args.is_empty()
        && layout.tool_exe().is_file()
        && State::load(&layout).is_ready(&layout)
        && !engine_running(&layout.engine())
    {
        Command::new(layout.tool_exe())
            .args(["update", "apply", "--restart", "--quiet"])
            .creation_flags(0x0800_0000) // no console window
            .spawn()
            .map_err(|e| format!("can't start the updater: {e}"))?;
        return Ok(());
    }

    // First run: download the engine from Mozilla (shows a small progress window).
    if !layout.firefox_exe().is_file() {
        let ok = Command::new(layout.tool_exe())
            .args(["engine", "install", "--first-run"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok || !layout.firefox_exe().is_file() {
            return Err("Peeg Browser couldn't set up its engine.\n\n\
                        Check your internet connection and start Peeg Browser again."
                .into());
        }
    }
    apply_peeg_files(&layout)?;
    // Not having Peeg's name in Task Manager is no reason not to start.
    let _ = brand::apply(&layout);

    let profile = layout.profile();
    let own = layout.uses_own_profile();
    if own {
        fs::create_dir_all(&profile).map_err(|e| format!("can't create the profile folder: {e}"))?;
    } else if !profile.is_dir() {
        return Err(format!(
            "The profile in peeg.ini doesn't exist:\n{}\n\nRun Peeg Tool to pick another one.",
            profile.display()
        ));
    } else {
        // Shared with Firefox: only one of them can have it open. If Peeg has it open, the
        // engine hands this start over to the open window (new window / the URL passed).
        // Firefox takes a few seconds to let go after its window closes, so wait before asking.
        let free = || !profile_in_use(&profile) || engine_running(&layout.engine());
        while !wait_until(4, free) {
            if !ask_retry(
                "Firefox is open.\n\n\
                 Peeg Browser uses your Firefox profile (same tabs, bookmarks and passwords), \
                 and only one of them can have it open at a time.\n\n\
                 Close Firefox, then click Retry.",
            ) {
                return Ok(());
            }
        }
    }

    let start = |program: PathBuf| {
        let mut cmd = Command::new(program);
        cmd.arg("-profile").arg(&profile);
        if !own {
            // Peeg's engine and your Firefox can be a version apart for a day or two around
            // updates; don't let that block opening the shared profile.
            cmd.arg("-allow-downgrade");
        }
        cmd.args(&args)
            .current_dir(layout.engine())
            // Read by peeg.cfg: where updates and Peeg's own profile live.
            .env("PEEG_DATA_DIR", &layout.data)
            .env("PEEG_OWN_PROFILE", layout.own_profile())
            .spawn()
    };
    // Mozilla's own firefox.exe is the way out if Peeg's copy is missing or blocked.
    start(layout.peeg_exe())
        .or_else(|_| start(layout.firefox_exe()))
        .map_err(|e| format!("can't start the engine: {e}"))?;
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        message(&e);
        std::process::exit(1);
    }
}
