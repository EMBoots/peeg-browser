//! Peeg Tool: updates, engine setup, import from Firefox, profiles, repair.
//! Double-click it for a menu, or run it with a command (see `help`).
//! The browser's Update button runs `update check|download|apply` in the background.

use peeg::profiles::*;
use peeg::update::{self, State};
use peeg::*;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

const HELP: &str = "\
Peeg Tool

  peeg-tool                       menu
  peeg-tool status                versions, folders, profile in use
  peeg-tool update                check, download and install updates (asks first)
  peeg-tool update check          just check
  peeg-tool update download       download updates so a restart applies them
  peeg-tool update apply [--restart]
                                  install a downloaded update (waits for the browser to close)
  peeg-tool engine install [FILE] download the latest engine from Mozilla, or use a
                                  downloaded Firefox installer
  peeg-tool engine copy-installed copy the installed Firefox in as the engine (offline)
  peeg-tool list                  Firefox profiles on this computer
  peeg-tool use firefox           share Firefox's default profile (the default): same tabs,
                                  bookmarks, passwords and sign-ins as Firefox
  peeg-tool use PROFILE           share a different Firefox profile
  peeg-tool use peeg              use Peeg's own separate profile instead
  peeg-tool import [PROFILE]      copy bookmarks, history, passwords, cookies and open tabs
                                  from a Firefox profile into Peeg's own profile
  peeg-tool repair                rewrite Peeg's config, theme and policies
  peeg-tool shortcuts             Desktop and Start menu shortcuts (portable copies)

PROFILE is a profile name from `list` (e.g. default-release), its folder name, or a full path.
";

fn help() -> String {
    let windows_only = |l: &&str| l.contains("peeg-tool shortcuts");
    HELP.split_inclusive('\n').filter(|l| cfg!(windows) || !windows_only(l)).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quiet = args.iter().any(|a| a == "--quiet");
    #[cfg(target_os = "macos")]
    if args.is_empty() && !io::IsTerminal::is_terminal(&io::stdin()) && os::open_in_terminal() {
        return;
    }
    let code = match run(&args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("\n  Error: {e}\n");
            1
        }
    };
    // Keep the window open when it was double-clicked or opened by the launcher.
    if (args.is_empty() || args.iter().any(|a| a == "--first-run") && code != 0) && !quiet {
        pause();
    }
    std::process::exit(code);
}

fn run(args: &[String]) -> Result<()> {
    os::enter_user_copy(os::TOOL)?;
    let layout = Layout::from_exe()?;
    // Started by the browser, our working folder would be engine\, which would block engine swaps.
    let _ = std::env::set_current_dir(&layout.root);
    let a: Vec<&str> = args.iter().map(String::as_str).filter(|a| !a.starts_with("--")).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    match a.as_slice() {
        [] => menu(&layout),
        ["status"] => status(&layout),
        ["update"] => update_interactive(&layout),
        ["update", "check"] => {
            let s = update::check(&layout)?;
            print_state(&s);
            Ok(())
        }
        ["update", "download"] => {
            let s = update::download(&layout, |_| {})?;
            print_state(&s);
            Ok(())
        }
        ["update", "apply"] => {
            let done = update::apply(&layout, flag("--restart"))?;
            println!("Updating to {done}.");
            Ok(())
        }
        ["engine", "install"] => engine_install(&layout, None, flag("--first-run")),
        ["engine", "install", file] => engine_install(&layout, Some(Path::new(file)), false),
        ["engine", "copy-installed"] => {
            let v = engine::copy_installed(&layout)?;
            println!("Engine is now Firefox {v} (copied from the installed Firefox).");
            Ok(())
        }
        ["list"] => list(&layout),
        ["import"] => import(&layout, None),
        ["import", which] => import(&layout, Some(which)),
        ["use", which] => use_profile(&layout, which),
        ["repair"] => repair(&layout),
        #[cfg(windows)]
        ["shortcuts"] => shortcuts(&layout),
        // For building the .deb.
        #[cfg(target_os = "linux")]
        ["icons", dir] => icons(Path::new(dir)),
        // For building the .dmg.
        #[cfg(target_os = "macos")]
        ["icns", file] => ctx(std::fs::write(file, icns()), || "can't write the icon".into()),
        ["help"] | ["-h"] | ["/?"] => {
            print!("{}", help());
            Ok(())
        }
        _ => Err(format!("unknown command `{}`\n\n{}", args.join(" "), help())),
    }
}

// ------------------------------------------------------------------ console helpers

fn ask(prompt: &str) -> String {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().lock().read_line(&mut s);
    s.trim().to_string()
}

fn pause() {
    ask("\nPress Enter to close.");
}

fn yes(prompt: &str) -> bool {
    matches!(ask(&format!("{prompt} [y/N] ")).to_lowercase().as_str(), "y" | "yes")
}

fn progress_line(label: &str) -> impl FnMut(u64, Option<u64>) + '_ {
    move |done, total| {
        let mb = done / 1_048_576;
        match total {
            Some(t) if t > 0 => print!("\r  {label}  {:>3}%  ({mb} of {} MB)   ", done * 100 / t, t / 1_048_576),
            _ => print!("\r  {label}  {mb} MB   "),
        }
        let _ = io::stdout().flush();
    }
}

fn print_state(s: &State) {
    let or_dash = |v: &str| if v.is_empty() { "-".to_string() } else { v.to_string() };
    println!("  Peeg     {}  (latest {})", s.peeg_current, or_dash(&s.peeg_latest));
    println!("  Engine   Firefox {}  (latest {})", or_dash(&s.engine_current), or_dash(&s.engine_latest));
    let what = match s.phase.as_str() {
        "uptodate" if !s.incomplete.is_empty() => s.message.clone(),
        "uptodate" => "Up to date.".to_string(),
        "available" => format!("Update available: {}.", s.summary()),
        "ready" => format!("Downloaded: {}. Restart Peeg Browser to finish.", s.summary()),
        _ => s.message.clone(),
    };
    println!("  {what}");
}

/// Show Firefox's profiles numbered, return the one picked.
fn pick_profile() -> Result<PathBuf> {
    let profiles = firefox_profiles();
    if profiles.is_empty() {
        return Err("no Firefox profiles found on this computer".into());
    }
    println!();
    for (i, p) in profiles.iter().enumerate() {
        println!("  {}) {}{}", i + 1, p.name, if p.is_default { "   (Firefox's default)" } else { "" });
        println!("     {}", p.path.display());
    }
    let n: usize = ask("\nWhich profile? ").parse().map_err(|_| "no profile picked".to_string())?;
    profiles.get(n.wrapping_sub(1)).map(|p| p.path.clone()).ok_or_else(|| "no such profile".into())
}

// ------------------------------------------------------------------ commands

fn menu(layout: &Layout) -> Result<()> {
    status(layout)?;
    println!(
        "\n  1) Check for updates\n  \
         2) Share Firefox's profile: same tabs, bookmarks and passwords as Firefox (default)\n  \
         3) Share a different Firefox profile\n  \
         4) Use Peeg's own separate profile\n  \
         5) Copy Firefox's data into Peeg's own profile\n  \
         6) Repair Peeg's config and theme\n"
    );
    match ask("Choose 1-6 (Enter to quit): ").as_str() {
        "1" => update_interactive(layout),
        "2" => use_profile(layout, "firefox"),
        "3" => {
            let p = pick_profile()?;
            use_path(layout, &p)
        }
        "4" => use_profile(layout, "peeg"),
        "5" => import(layout, None),
        "6" => repair(layout),
        _ => Ok(()),
    }
}

fn status(layout: &Layout) -> Result<()> {
    println!("\n  Peeg Browser  {VERSION}");
    println!("  Program       {}", layout.root.display());
    println!("  Data          {}", layout.data.display());
    match engine::installed_version(layout) {
        Some(v) => println!("  Engine        Firefox {v}"),
        None => println!("  Engine        not set up yet (downloads on first start)"),
    }
    let p = layout.profile();
    let kind = if layout.uses_own_profile() {
        "Peeg's own"
    } else if layout.follows_firefox() {
        "Firefox's default, shared with Firefox"
    } else {
        "Firefox profile, shared with Firefox"
    };
    let running = if profile_in_use(&p) { "  (open now)" } else { "" };
    println!("  Profile       {kind}: {}{running}", p.display());
    Ok(())
}

fn update_interactive(layout: &Layout) -> Result<()> {
    println!("\nChecking for updates...");
    let s = update::check(layout)?;
    print_state(&s);
    if s.phase == "uptodate" {
        return Ok(());
    }
    if s.phase != "ready" {
        if !yes(&format!("\nDownload {} now?", s.summary())) {
            return Ok(());
        }
        let mut last = String::new();
        update::download(layout, |st| {
            if st.message != last {
                if !last.is_empty() { println!() }
                last = st.message.clone();
            }
            let pct = if st.percent.is_empty() { String::new() } else { format!("{:>3}%", st.percent) };
            print!("\r  {}  {pct}   ", st.message);
            let _ = io::stdout().flush();
        })?;
        println!("\n  Downloaded and checked.");
    }
    if !yes("\nInstall now? Peeg Browser restarts if it's open (your tabs come back).") {
        println!("It will install the next time you start Peeg Browser.");
        return Ok(());
    }
    if peeg::profiles::profile_in_use(&layout.profile()) {
        println!("Close Peeg Browser now; the update finishes as soon as it's closed.");
    }
    let done = update::apply(layout, true)?;
    println!("Updating to {done}. Peeg Browser starts again when it's done.");
    Ok(())
}

fn engine_install(layout: &Layout, file: Option<&Path>, first_run: bool) -> Result<()> {
    let mut window = None;
    let _lock = if first_run {
        let Ok(lock) = update::lock(layout) else {
            os::message("Peeg Browser is already being set up. It opens when that's done.");
            std::process::exit(os::CANCELLED);
        };
        window = os::Progress::open("Downloading the browser engine (Firefox) from Mozilla. This happens once.");
        println!("\n  Peeg Browser: first start\n\n  Downloading the browser engine (Firefox) from Mozilla. This happens once.\n");
        Some(lock)
    } else {
        None
    };
    if !engine::wait_engine_free(layout, 5) {
        return Err("Peeg Browser is open: close it first".into());
    }
    let r = match file {
        Some(f) => engine::install_from_setup(f, None, layout),
        None => {
            let mut line = progress_line("Downloading");
            engine::install_latest(layout, |done, total| {
                line(done, total);
                if let (Some(w), Some(t)) = (&mut window, total) {
                    let mb = |b: u64| b / 1_048_576;
                    let text = if done < t { format!("Downloading the browser engine (Firefox) from Mozilla: {} of {} MB", mb(done), mb(t)) } else { "Checking and unpacking the engine…".into() };
                    w.set(done * 100 / t.max(1), &text);
                }
            })
        }
    };
    match r {
        Ok(v) => {
            println!("\n  Engine is now Firefox {v} (checked: signed by Mozilla).");
            Ok(())
        }
        Err(e) if engine::find_installed_firefox().is_some() && file.is_none() => {
            println!("\n  Download failed ({e}).\n  Using the Firefox installed on this computer instead.");
            let v = engine::copy_installed(layout)?;
            println!("  Engine is now Firefox {v}.");
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn list(layout: &Layout) -> Result<()> {
    let profiles = firefox_profiles();
    if profiles.is_empty() {
        println!("No Firefox profiles found.");
    }
    let current = layout.profile();
    for p in profiles {
        let mut tags = Vec::new();
        if p.is_default { tags.push("Firefox's default") }
        if same_path(&p.path, &current) { tags.push("used by Peeg") }
        if profile_in_use(&p.path) { tags.push("open now") }
        let tags = if tags.is_empty() { String::new() } else { format!("  ({})", tags.join(", ")) };
        println!("{}{tags}\n    {}", p.name, p.path.display());
    }
    Ok(())
}

fn import(layout: &Layout, which: Option<&str>) -> Result<()> {
    let src = match which {
        Some(w) => resolve_profile(w).ok_or_else(|| format!("no Firefox profile called `{w}`. Try `peeg-tool list`."))?,
        None => pick_profile()?,
    };
    let dst = layout.own_profile();
    println!("\nCopying from  {}\n          to  {}\n", src.display(), dst.display());
    let report = import_profile(&src, &dst)?;
    if report.copied.is_empty() {
        println!("Nothing to copy: that profile is empty.");
    }
    for what in &report.copied {
        println!("  copied  {what}");
    }
    if let Some(b) = report.backup {
        println!("\nPeeg's previous data was moved to {}", b.display());
    }
    if !layout.uses_own_profile() {
        layout.set_profile(None)?;
        println!("\nPeeg now uses its own profile again.");
    }
    println!(
        "\nDone. Your Firefox profile was only read, never changed.\n\
         uBlock Origin and Bitwarden install themselves on first start; sign in to Bitwarden once."
    );
    Ok(())
}

fn use_profile(layout: &Layout, which: &str) -> Result<()> {
    if which.eq_ignore_ascii_case("peeg") || which.eq_ignore_ascii_case("own") {
        layout.set_profile(None)?;
        println!("Peeg will use its own profile: {}", layout.own_profile().display());
        return Ok(());
    }
    if which.eq_ignore_ascii_case("firefox") {
        let p = firefox_default_profile().ok_or("Firefox isn't set up on this computer (no default profile found)")?;
        layout.follow_firefox()?;
        println!(
            "Peeg will share Firefox's profile:\n  {}\n\n\
             Same tabs, bookmarks, passwords and sign-ins as Firefox. Peeg and Firefox can't be open\n\
             at the same time: Peeg asks you to close Firefox if it is.",
            p.display()
        );
        return Ok(());
    }
    let p = resolve_profile(which).ok_or_else(|| format!("no Firefox profile called `{which}`. Try `peeg-tool list`."))?;
    use_path(layout, &p)
}

fn use_path(layout: &Layout, p: &Path) -> Result<()> {
    println!(
        "\nPeeg will share this Firefox profile:\n  {}\n\n\
         Notes:\n  \
         - Peeg and Firefox can't have it open at the same time.\n  \
         - Peeg's look and memory settings stay out of the profile, so Firefox looks the same as before\n    \
         (except the light/dark switch in Peeg's status bar, which Firefox shares).\n  \
         - uBlock Origin and Bitwarden get added to it if they aren't there yet.\n",
        p.display()
    );
    if !yes("Use it?") {
        return Ok(());
    }
    layout.set_profile(Some(p))?;
    println!("Done. Start Peeg Browser to use it.");
    Ok(())
}

fn repair(layout: &Layout) -> Result<()> {
    if !layout.firefox_exe().is_file() {
        return engine_install(layout, None, false);
    }
    let n = apply_peeg_files(layout)?;
    if let Err(e) = os::brand_engine(layout) {
        println!("{e}");
    }
    update::finish_install(layout);
    println!("Peeg files checked: {n} rewritten.");
    Ok(())
}

#[cfg(windows)]
fn shortcuts(layout: &Layout) -> Result<()> {
    use std::process::Command;
    let exe = layout.launcher_exe();
    let icon = layout.peeg_dir().join("peeg.ico");
    apply_peeg_files(layout)?;
    let script = "$s = New-Object -ComObject WScript.Shell; \
         foreach ($dir in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) { \
           $l = $s.CreateShortcut((Join-Path $dir 'Peeg Browser.lnk')); \
           $l.TargetPath = $env:PEEG_EXE; $l.WorkingDirectory = $env:PEEG_DIR; $l.IconLocation = \"$env:PEEG_ICON,0\"; \
           $l.Description = 'Peeg Browser'; $l.Save(); Write-Output \"  $dir\" }";
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("PEEG_EXE", &exe)
        .env("PEEG_DIR", &layout.root)
        .env("PEEG_ICON", &icon)
        .output()
        .map_err(|e| format!("can't run PowerShell: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    println!("Shortcuts created in:\n{}", String::from_utf8_lossy(&out.stdout));
    Ok(())
}

/// The Peeg icon in the sizes and folders Linux menus look in.
#[cfg(target_os = "linux")]
fn icons(dir: &Path) -> Result<()> {
    for size in [16, 24, 32, 48, 64, 96, 128, 256] {
        let to = dir.join(format!("{size}x{size}")).join("apps");
        let png = icon_png(size).ok_or("peeg.ico lacks a size")?;
        ctx(std::fs::create_dir_all(&to), || format!("can't create {}", to.display()))?;
        ctx(std::fs::write(to.join("peeg-browser.png"), png), || "can't write an icon".into())?;
    }
    Ok(())
}
