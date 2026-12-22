//! Peeg Browser.exe: finishes a pending update, sets up the engine on first run,
//! keeps Peeg's files in place, and starts the browser. Arguments (URLs, files) pass through.
#![windows_subsystem = "windows"]

use peeg::{apply_peeg_files, update::State, Layout, Result};
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::Command;

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut core::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

fn message(text: &str) {
    let wide = |s: &str| OsStr::new(s).encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (t, c) = (wide(text), wide("Peeg Browser"));
    unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), 0x10) };
}

fn run() -> Result<()> {
    let layout = Layout::from_exe()?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();

    // A downloaded update is waiting: install it first, like Firefox does on startup.
    // The updater restarts Peeg when it's done (URLs passed now are lost; rare).
    if State::load(&layout).is_ready(&layout) && layout.tool_exe().is_file() {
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

    let profile = layout.profile();
    if layout.uses_own_profile() {
        fs::create_dir_all(&profile).map_err(|e| format!("can't create the profile folder: {e}"))?;
    } else if !profile.is_dir() {
        return Err(format!(
            "The profile in peeg.ini doesn't exist:\n{}\n\nRun Peeg Tool to pick another one.",
            profile.display()
        ));
    }

    Command::new(layout.firefox_exe())
        .arg("-profile")
        .arg(&profile)
        .args(&args)
        .current_dir(layout.engine())
        // Read by peeg.cfg: where updates and Peeg's own profile live.
        .env("PEEG_DATA_DIR", &layout.data)
        .env("PEEG_OWN_PROFILE", layout.own_profile())
        .spawn()
        .map_err(|e| format!("can't start the engine: {e}"))?;
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        message(&e);
        std::process::exit(1);
    }
}
