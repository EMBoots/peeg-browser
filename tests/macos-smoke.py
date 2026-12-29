#!/usr/bin/env python3
"""Installs Peeg Browser on a Mac from its .dmg, uses it like a person would, and checks what happens.

    python3 tests/macos-smoke.py --dmg PeegBrowser-x.dmg --update newer.dmg --shots DIR
For test machines only (see .github/workflows/release.yml): it installs into /Applications, and only runs
for a user that has no Peeg and no Firefox data yet. Needs a logged-in desktop.
"""
import argparse, fcntl, json, os, re, shutil, subprocess, sys, tempfile, time
import smoke
from smoke import USER_JS, Browser, failed, read, ready_state, test, wait, write

ap = argparse.ArgumentParser()
ap.add_argument("--dmg", required=True)
ap.add_argument("--update", required=True, help="a newer .dmg, for the update test")
ap.add_argument("--shots", default="shots")
args = ap.parse_args()
os.makedirs(args.shots, exist_ok=True)

HOME = os.environ["HOME"]
ROOT = "/Applications/Peeg Browser.app"
RES = ROOT + "/Contents/Resources"
PROGRAMS = ROOT + "/Contents/MacOS"
DATA = HOME + "/Library/Application Support/Peeg Browser"
FIREFOX = HOME + "/Library/Application Support/Firefox"
APP_ID = "io.github.emboots.peeg-browser"
if any(map(os.path.exists, [ROOT, DATA, FIREFOX])):
    sys.exit("This user already has Peeg or Firefox data. Use a test machine.")


def sh(*a, secs=60, **kw):
    """Run a program; its output, whatever happens."""
    try:
        r = subprocess.run(a, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=secs, **kw)
    except subprocess.TimeoutExpired:
        return f"(no answer from {a[0]} in {secs} s)"
    return (r.stdout + r.stderr).strip()


def tool(*a):
    r = subprocess.run([PROGRAMS + "/peeg-tool", *a], capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=300)
    print("   ", "peeg-tool", *a, "→", r.returncode, (r.stdout + r.stderr).strip().replace("\n", "\n        "))
    return r


def processes():
    """pid → path of everything running from the app."""
    out = {}
    for line in sh("ps", "-axo", "pid=,comm=").splitlines():
        pid, exe = line.split(None, 1)
        if exe.startswith(ROOT + "/"):
            out[int(pid)] = exe
    return out


def main_processes():
    return [p for p, exe in processes().items() if exe in (PROGRAMS + "/peeg-engine", PROGRAMS + "/firefox")]


def shot(name):
    sh("screencapture", "-x", f"{args.shots}/{name}.png", secs=20)


def script(text):
    out = sh("osascript", "-e", text, secs=20)
    print("    osascript:", out)
    return out


def mouse(b, kind, x, y, button=0):
    """A real mouse event at this place on the screen (in the page's units)."""
    n = {"down": "BUTTON_DOWN", "up": "BUTTON_UP", "move": "MOVE"}[kind]
    b.js("""const u = window.windowUtils, s = window.devicePixelRatio;
        u.sendNativeMouseEvent(arguments[0] * s, arguments[1] * s, u["NATIVE_MOUSE_MESSAGE_" + arguments[2]], arguments[3], 0, document.documentElement)""", x, y, n, button)


def click(b, x, y, button=0):
    for kind in "move", "down", "up":
        mouse(b, kind, x, y, button)
        time.sleep(0.1)


Browser.main_processes = staticmethod(main_processes)
smoke.on_failure = lambda name: shot("failed-" + name)
for name in "MOZ_MARIONETTE", "MOZ_REMOTE_ALLOW_SYSTEM_ACCESS":
    subprocess.run(["launchctl", "setenv", name, "1"], check=True)  # for apps started with `open`
volume = tempfile.mkdtemp()
subprocess.run(["hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", volume, args.dmg], check=True, stdout=subprocess.DEVNULL)
INSTALLER = volume + "/Install Peeg Browser.app"


@test
def install():
    """Installs from the .dmg: downloads and checks the engine, builds the app, opens it"""
    write(DATA + "/profile/user.js", USER_JS)
    assert sh("codesign", "--verify", "--deep", "--strict", INSTALLER) == ""
    subprocess.run(["open", INSTALLER], check=True)
    time.sleep(4)
    shot("1-installing")
    b = Browser(150)
    time.sleep(4)
    shot("2-welcome")
    info = b.js("""return {
        url: gBrowser.currentURI.spec, title: document.title, profile: Services.dirsvc.get("ProfD", Ci.nsIFile).path,
        version: Services.appinfo.version, abi: Services.appinfo.XPCOMABI, sandbox: Services.prefs.getIntPref("security.sandbox.content.level"),
        tabsInTitlebar: document.documentElement.hasAttribute("customtitlebar"), autoscroll: Services.prefs.getBoolPref("general.autoScroll"),
        send: !!document.getElementById("peeg-send-button"), policies: Services.policies.status }""")
    print("   ", json.dumps(info, indent=1).replace("\n", "\n    "))
    assert info["url"] == "about:peeg" and "Peeg Browser" in info["title"]
    assert os.path.realpath(info["profile"]) == os.path.realpath(DATA + "/profile")
    assert info["tabsInTitlebar"] and info["autoscroll"] and info["send"]
    assert info["policies"] == 1, "policies.json isn't active"
    assert info["sandbox"] >= 3
    assert (os.uname().machine == "arm64") == ("aarch64" in info["abi"]), "runs through Rosetta"
    b.addons_ready()
    log = read(RES + "/peeg/peeg.log")
    assert "window ready" in log and "rror" not in log.replace("console", ""), log
    b.sock.close()
    left = [f for f in os.listdir("/Applications") if "Peeg" in f]
    assert left == ["Peeg Browser.app"], left
    assert "quarantine" not in sh("xattr", "-r", ROOT)
    # The .dmg isn't needed any more.
    subprocess.run(["hdiutil", "detach", "-force", volume], check=True, stdout=subprocess.DEVNULL)


def diagnose():
    """The browser didn't come up: say as much as possible about why."""
    print("   running:", processes())
    prof = DATA + "/profile"
    peeg, firefox, cfg = PROGRAMS + "/peeg-engine", PROGRAMS + "/firefox", RES + "/peeg.cfg"
    def attempt(what, *cmd):
        with open(args.shots + "/attempt.log", "w+") as out:
            p = subprocess.Popen(cmd, stdout=out, stderr=out, stdin=subprocess.DEVNULL, env={**os.environ, "MOZ_MARIONETTE": "1", "MOZ_REMOTE_ALLOW_SYSTEM_ACCESS": "1"})
            time.sleep(12)
            code = p.poll()
            shot("attempt-" + what)
            print(f"  -- {what}: {'still running' if code is None else code}; {processes()}")
            print("     " + read(out.name)[-3000:].replace("\n", "\n     "), flush=True)
            for pid in main_processes():
                os.kill(pid, 9)
            p.wait(20)
    attempt("version", peeg, "--version")
    attempt("launcher", PROGRAMS + "/peeg-browser")
    attempt("peeg-engine", peeg, "-profile", prof)
    attempt("mozilla", firefox, "-profile", prof)
    os.rename(cfg, cfg + ".off")
    attempt("no-config", peeg, "-profile", prof)
    os.rename(cfg + ".off", cfg)
    for f in "peeg-browser", "peeg-engine", "firefox":
        print("  ", f, sh("codesign", "--verify", "--strict", "-vv", PROGRAMS + "/" + f), sh("otool", "-L", PROGRAMS + "/" + f)[:900])
    print(sh("log", "show", "--last", "9m", "--style", "compact", "--predicate",
        'process BEGINSWITH "peeg" OR eventMessage CONTAINS "peeg-" OR eventMessage CONTAINS "Peeg Browser"', secs=90)[-14000:])


if failed:
    diagnose()
    sys.exit(1)


@test
def names():
    """Shows up as Peeg: Dock, menu bar, processes, signature"""
    info = sh("lsappinfo", "info", APP_ID)
    print("   ", info.replace("\n", "\n    "))
    assert '"Peeg Browser"' in info and ROOT in info and str(main_processes()[0]) in info
    exes = processes()
    print("   ", sorted(set(os.path.basename(e) for e in exes.values())))
    assert len(main_processes()) == 1 and PROGRAMS + "/peeg-engine" in exes.values()
    assert PROGRAMS + "/peeg-browser" not in exes.values(), "the launcher should have become the engine"
    assert sh("codesign", "--verify", "--strict", PROGRAMS + "/peeg-engine") == ""
    print("   ", sh("codesign", "-dv", PROGRAMS + "/peeg-engine").replace("\n", "\n    "))
    for key, value in ("CFBundleName", "Peeg Browser"), ("CFBundleIconFile", "peeg.icns"), ("CFBundleExecutable", "peeg-browser"):
        assert sh("plutil", "-extract", key, "raw", ROOT + "/Contents/Info.plist") == value
    assert "PNG" in sh("sh", "-c", f"sips -s format png '{RES}/peeg.icns' --out '{args.shots}/icon.png' && file '{args.shots}/icon.png'")
    menus = script(f'tell application "System Events" to tell (first process whose bundle identifier is "{APP_ID}") to get name of every menu item of menu 1 of menu bar item 2 of menu bar 1')
    assert "About Peeg Browser" in menus and "Quit Peeg Browser" in menus and "Firefox" not in menus


@test
def links():
    """A link clicked elsewhere opens in the running window"""
    b = Browser()
    before = b.js("return gBrowser.tabs.length")
    subprocess.run(["open", "-a", ROOT, "https://example.com/"], check=True)
    wait("the tab", lambda: b.js("return gBrowser.tabs.length > arguments[0] && gBrowser.tabs.some(t => t.linkedBrowser.currentURI.spec == 'https://example.com/')", before), 30)
    page = tempfile.mkdtemp() + "/my page.html"
    write(page, "<title>local</title><select><option>one<option>two</select><p style='height:4000px'>")
    subprocess.run(["open", "-a", ROOT, page], check=True)
    wait("the local file", lambda: b.js("return gBrowser.selectedTab.label == 'local'"), 30)
    assert len(main_processes()) == 1
    b.sock.close()


@test
def looks():
    """Menus, address bar and the status bar"""
    b = Browser()
    b.js("window.resizeTo(1000, 650); window.moveTo(10, 40); PanelUI.show()")
    time.sleep(1.5)
    shot("3-app-menu")
    b.js("PanelUI.hide()")
    time.sleep(0.5)
    x, y = b.js("const r = gBrowser.selectedTab.getBoundingClientRect(); return [mozInnerScreenX + r.left + 40, mozInnerScreenY + r.top + 14]")
    click(b, x, y, 2)
    wait("the tab menu", lambda: b.js("return document.getElementById('tabContextMenu').state == 'open'"), 5)
    time.sleep(0.5)
    shot("4-tab-menu")
    b.js("document.getElementById('tabContextMenu').hidePopup(); gURLBar.focus(); gURLBar.search('example')")
    time.sleep(1.5)
    shot("5-address-bar")
    b.js("gURLBar.view.close(); document.getElementById('peeg-sb-theme').click()")
    time.sleep(2)
    shot("6-light")
    b.js("document.getElementById('peeg-sb-theme').click()")
    time.sleep(1)
    mem = b.js("return document.querySelector('#peeg-sb-mem .peeg-mono').textContent")
    print("    memory shown:", mem)
    assert re.search(r"\d+ MB|\d GB", mem)
    b.js("document.getElementById('peeg-sb-sleep').click()")
    wait("tabs asleep", lambda: "asleep" in b.js("return document.getElementById('peeg-sb-tabs').textContent"), 10)
    b.sock.close()


@test
def middle_click():
    """Middle-click scrolling shows its marker and scrolls"""
    b = Browser()
    b.js("gBrowser.selectedTab = gBrowser.tabs.find(t => t.label == 'local')")
    time.sleep(1)
    x, y = b.js("const r = gBrowser.selectedBrowser.getBoundingClientRect(); return [mozInnerScreenX + r.left + 300, mozInnerScreenY + r.top + 200]")
    click(b, x, y, 1)
    wait("the marker", lambda: b.js("return document.getElementById('autoscroller')?.state == 'open'"), 5)
    mouse(b, "move", x, y + 150)
    time.sleep(1.5)
    shot("7-middle-click")
    b.cmd("Marionette:SetContext", {"value": "content"})
    scrolled = b.js("return scrollY")
    b.cmd("Marionette:SetContext", {"value": "chrome"})
    print("    scrolled", scrolled, "px")
    assert scrolled > 100
    b.js("document.getElementById('autoscroller').hidePopup()")
    b.sock.close()


@test
def restart():
    """The browser restarts itself (as after an add-on update), and a link starts it when it's closed"""
    b = Browser()
    old, profile = main_processes(), b.js("return Services.dirsvc.get('ProfD', Ci.nsIFile).path")
    b.js("setTimeout(() => Services.startup.quit(Ci.nsIAppStartup.eAttemptQuit | Ci.nsIAppStartup.eRestart), 100)")
    b.sock.close()
    wait("a new browser", lambda: main_processes() and main_processes() != old, 60)
    b = Browser()
    assert b.js("return Services.dirsvc.get('ProfD', Ci.nsIFile).path") == profile
    assert len(main_processes()) == 1 and processes()[main_processes()[0]].endswith("peeg-engine")
    b.quit()
    subprocess.run(["open", "-a", ROOT, "https://example.com/?closed"], check=True)
    b = Browser()
    wait("the link", lambda: b.js("return [...Services.wm.getEnumerator('navigator:browser')].some(w => w.gBrowser.tabs.some(t => t.linkedBrowser.currentURI.spec.endsWith('?closed')))"), 30)
    b.sock.close()


@test
def update_from_the_browser():
    """The Update button: installs a downloaded update and comes back"""
    newer = re.search(r"-([\d.]+)\.dmg", args.update).group(1)
    dmg = f"{DATA}/updates/PeegBrowser-{newer}.dmg"
    os.makedirs(DATA + "/updates", exist_ok=True)
    shutil.copy(args.update, dmg)
    now = read(RES + "/peeg/version.txt")
    b = Browser()
    engine = b.js("return Services.appinfo.version")
    write(DATA + "/updates/state.json", ready_state(now, engine, newer, dmg))
    b.js("OpenBrowserWindow()")  # reads the state
    wait("the button", lambda: b.js("return document.getElementById('peeg-sb-update').textContent.includes('Restart to update')"), 15)
    old = main_processes()
    shot("8-update-ready")
    b.js("setTimeout(() => document.getElementById('peeg-sb-update').click(), 200)")
    b.sock.close()
    wait("the new version in place", lambda: read(RES + "/peeg/version.txt") == newer, 60)
    wait("a new browser", lambda: main_processes() and main_processes() != old, 60)
    b = Browser()
    state = json.loads(read(DATA + "/updates/state.json"))
    print("   ", state["phase"], state["message"])
    assert state["phase"] == "uptodate" and not os.path.exists(dmg)
    assert newer in tool("status").stdout
    b.quit()


@test
def looks_for_updates():
    """Asks Mozilla and GitHub for updates"""
    r = tool("update", "check")
    assert r.returncode == 0 and "latest" in r.stdout


@test
def engine_update():
    """A Firefox engine update: downloads, checks, swaps in, starts again"""
    if main_processes():
        Browser().quit()
    ini = RES + "/application.ini"
    real = re.search(r"\nVersion=(.+)", read(ini)).group(1)
    write(ini, read(ini).replace("\nVersion=" + real, "\nVersion=100.0"))  # an old engine, as far as Peeg Tool can tell
    assert "available" in tool("update", "check").stdout
    assert tool("update", "download").returncode == 0
    assert os.path.isdir("/Applications/.Peeg Browser.app.new")
    assert tool("update", "apply", "--restart").returncode == 0
    b = Browser()
    assert b.js("return Services.appinfo.version") == real and "Version=" + real in read(ini)
    left = [f for f in os.listdir("/Applications") if "Peeg" in f]
    assert left == ["Peeg Browser.app"], left
    assert '"Peeg Browser"' in sh("lsappinfo", "info", APP_ID)
    b.quit()


@test
def shares_firefox():
    """Opens Firefox's profile, and waits while Firefox has it open"""
    if main_processes():
        Browser().quit()
    prof = FIREFOX + "/Profiles/abcd1234.default-release"
    write(prof + "/user.js", USER_JS)
    write(prof + "/compatibility.ini", "[Compatibility]\nLastPlatformDir=/Applications/Firefox.app/Contents/Resources\n")
    write(FIREFOX + "/profiles.ini", "[Install2656FF1E876E9973]\nDefault=Profiles/abcd1234.default-release\nLocked=1\n\n[Profile0]\nName=default-release\nIsRelative=1\nPath=Profiles/abcd1234.default-release\n")
    assert "Firefox's default" in tool("status").stdout
    lock = open(prof + "/.parentlock", "w")  # what a running Firefox does
    fcntl.lockf(lock, fcntl.LOCK_EX)
    assert "open now" in tool("status").stdout
    subprocess.run(["open", ROOT], check=True)
    time.sleep(8)
    shot("9-firefox-is-open")
    assert not main_processes()
    fcntl.lockf(lock, fcntl.LOCK_UN)
    lock.close()
    script('tell application "System Events" to tell process "UserNotificationCenter" to click button "Retry" of window 1')
    b = Browser()
    assert os.path.realpath(b.js("return Services.dirsvc.get('ProfD', Ci.nsIFile).path")) == os.path.realpath(prof)
    # The open browser holds the lock our check looks at, and opening it again just brings it to the front.
    assert "open now" in tool("status").stdout
    subprocess.run(["open", ROOT], check=True)
    time.sleep(2)
    assert len(main_processes()) == 1
    b.sock.close()


@test
def camera_question():
    """macOS asks about the camera in Peeg's name (it ends programs that aren't set up to ask)"""
    b = Browser()
    pid = main_processes()
    b.js("Cc['@mozilla.org/ospermissionrequest;1'].getService(Ci.nsIOSPermissionRequest).requestVideoCapturePermission().catch(() => {}); return 1")
    time.sleep(4)
    shot("10-camera")
    assert main_processes() == pid and b.js("return 1") == 1
    b.sock.close()


print("\n" + ("FAILED: " + "; ".join(failed) if failed else "All passed."))
for p in main_processes():
    os.kill(p, 15)
for src, name in (DATA + "/updates", "updates"), (RES + "/peeg/peeg.log", "peeg.log"), (HOME + "/Library/Logs/DiagnosticReports", "crashes"):
    if os.path.isdir(src):
        shutil.copytree(src, f"{args.shots}/{name}", dirs_exist_ok=True, ignore=shutil.ignore_patterns("*.dmg"))
    elif os.path.exists(src):
        shutil.copy(src, f"{args.shots}/{name}")
sys.exit(1 if failed else 0)
