//! Peeg Browser, the launcher: finishes a pending update, sets up the engine on first run,
//! keeps Peeg's files in place, and starts the browser. Arguments (URLs, files) pass through.
#![windows_subsystem = "windows"]

use peeg::profiles::{engine_running, profile_in_use};
use peeg::{apply_peeg_files, link_args, os, update, update::State, Layout, Result};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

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
    os::enter_user_copy(os::LAUNCHER)?;
    let layout = Layout::from_exe()?;
    let args = link_args(std::env::args_os().skip(1).collect())?;
    // On a Mac the engine restarts itself (after an add-on, say) through this launcher, with everything it was started with.
    let restarted = cfg!(target_os = "macos") && args.iter().any(|a| a == "-profile");
    #[cfg(target_os = "macos")]
    if restarted && os::restarting(&layout) {
        return Ok(());
    }

    // An update is being installed right now: starting the engine would get in its way.
    // (Not while the browser is open: then the update is waiting for it to close.)
    if update::installing(&layout) && !engine_running(&layout.engine()) {
        wait_until(60, || !update::installing(&layout));
    }

    // A downloaded update is waiting: install it first, like Firefox does on startup.
    // Not while Peeg is open (the start is handed to the open window), and not when a link was
    // clicked: the updater can't pass it on, so the link opens now and the update waits.
    // (macOS hands links to the engine later, so there one that starts Peeg can get lost to an update.)
    if args.is_empty()
        && layout.tool_exe().is_file()
        && State::load(&layout).is_ready(&layout)
        && !engine_running(&layout.engine())
    {
        os::no_console(&mut Command::new(layout.tool_exe()))
            .args(["update", "apply", "--restart", "--quiet"])
            .spawn()
            .map_err(|e| format!("can't start the updater: {e}"))?;
        return Ok(());
    }

    // First run: download the engine from Mozilla (shows a small progress window).
    if !layout.firefox_exe().is_file() {
        let code = Command::new(layout.tool_exe())
            .args(["engine", "install", "--first-run"])
            .status()
            .ok()
            .and_then(|s| s.code());
        if code == Some(os::CANCELLED) {
            return Ok(());
        }
        if code != Some(0) || !layout.firefox_exe().is_file() {
            return Err("Peeg Browser couldn't set up its engine.\n\n\
                        Check your internet connection and start Peeg Browser again."
                .into());
        }
    }
    apply_peeg_files(&layout)?;
    // Not having Peeg's name in the task manager is no reason not to start.
    let _ = os::brand_engine(&layout);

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
            if !os::ask_retry(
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
        if !restarted {
            cmd.arg("-profile").arg(&profile);
        }
        if !own && !restarted {
            // Peeg's engine and your Firefox can be a version apart for a day or two around
            // updates; don't let that block opening the shared profile.
            cmd.arg("-allow-downgrade");
        }
        if cfg!(windows) {
            cmd.current_dir(layout.engine()); // on Linux, "peeg-browser page.html" means a file where you are
        }
        cmd.args(&args)
            // Read by peeg.cfg: where updates and Peeg's own profile live.
            .env("PEEG_DATA_DIR", &layout.data)
            .env("PEEG_OWN_PROFILE", layout.own_profile())
            // Firefox gives every installation a default profile of its own. When the browser restarts itself, that
            // rule beats the profile given here: Peeg would come back with a new, empty profile instead of Firefox's.
            .env("MOZ_LEGACY_PROFILES", "1");
        os::launch_engine(&mut cmd)
    };
    // Mozilla's own program is the way out if Peeg's copy is missing or blocked.
    // (Not on macOS, which stops it in a changed app without a word.)
    start(layout.peeg_exe())
        .or_else(|e| if cfg!(target_os = "macos") { Err(e) } else { start(layout.firefox_exe()) })
        .map_err(|e| format!("can't start the engine: {e}"))?;
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        os::message(&e);
        std::process::exit(1);
    }
}
