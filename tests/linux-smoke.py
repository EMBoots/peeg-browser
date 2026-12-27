#!/usr/bin/env python3
"""Drives an installed Peeg Browser on Linux like a user would, and checks what happens.

Run as a normal user inside an X session with a window manager (see .github/workflows/release.yml):
    python3 tests/linux-smoke.py --shots DIR [--update newer.deb]
It sets up Peeg in that user's home folder, so it only runs for one that has no Peeg and no Firefox yet. Needs xdotool, x11-utils (xprop, xwininfo) and imagemagick (import).
"""
import argparse, base64, fcntl, json, os, re, shutil, socket, subprocess, sys, tempfile, time, traceback

ap = argparse.ArgumentParser()
ap.add_argument("--shots", default="shots")
ap.add_argument("--update", help="a newer .deb, for the update test")
args = ap.parse_args()
os.makedirs(args.shots, exist_ok=True)

HOME = os.environ["HOME"]
ROOT = HOME + "/.local/share/peeg-browser"
DATA = HOME + "/.config/peeg-browser"
FIREFOX = HOME + "/.mozilla/firefox"
if any(map(os.path.exists, [ROOT, DATA, FIREFOX])):
    sys.exit("This user already has Peeg or Firefox data. Use a new test user.")
ENV = {k: v for k, v in os.environ.items() if not k.startswith("XDG_")}
ENV.update(MOZ_MARIONETTE="1", MOZ_REMOTE_ALLOW_SYSTEM_ACCESS="1", XDG_CURRENT_DESKTOP="X-Cinnamon")
USER_JS = '''user_pref("marionette.port", 2828);
user_pref("remote.prefs.recommended", false);
user_pref("toolkit.startup.max_resumed_crashes", -1);
user_pref("peeg.debug", true);
user_pref("peeg.update.autoCheck", false);
'''


def wait(what, f, secs=60, every=0.5):
    end = time.time() + secs
    while True:
        try:
            r = f()
            if r:
                return r
        except (OSError, AssertionError, KeyError):
            pass
        if time.time() > end:
            raise AssertionError(f"timed out after {secs} s: {what}")
        time.sleep(every)


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


def read(path):
    with open(path) as f:
        return f.read()


def start(*a, **kw):
    return subprocess.Popen(["peeg-browser", *a], env=ENV, stdout=open(args.shots + "/browser.log", "a"), stderr=subprocess.STDOUT, **kw)


def tool(*a):
    r = subprocess.run(["peeg-tool", *a], env=ENV, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=300)
    print("   ", "peeg-tool", *a, "→", r.returncode, (r.stdout + r.stderr).strip().replace("\n", "\n        "))
    return r


def processes():
    """pid → path of everything running from the engine folder."""
    out = {}
    for p in filter(str.isdigit, os.listdir("/proc")):
        try:
            exe = os.readlink(f"/proc/{p}/exe")
        except OSError:
            continue
        if exe.startswith(ROOT + "/engine/"):
            out[int(p)] = exe
    return out


def main_processes():
    pids = processes()
    def parent(p):
        try:
            return int(read(f"/proc/{p}/stat").rsplit(")", 1)[1].split()[1])
        except OSError:
            return -1
    return [p for p, exe in pids.items() if parent(p) not in pids and not exe.endswith("crashhelper")]


def shot(name):
    subprocess.run(["import", "-window", "root", f"{args.shots}/{name}.png"], check=False)


class Browser:
    """Marionette connection, browser-window context."""

    def __init__(self, secs=60):
        self.sock = wait("the browser answers", lambda: socket.create_connection(("127.0.0.1", 2828), 2), secs)
        self.sock.settimeout(40)
        self.id = 0
        self.recv()
        self.cmd("WebDriver:NewSession", {"capabilities": {}})
        self.cmd("Marionette:SetContext", {"value": "chrome"})
        wait("Peeg's status bar", lambda: self.js("return !!document.getElementById('peeg-statusbar')"), 30)

    def recv(self):
        n = b""
        while (c := self.sock.recv(1)) != b":":
            if not c:
                raise OSError("closed")
            n += c
        data = b""
        while len(data) < int(n):
            data += self.sock.recv(int(n) - len(data))
        return json.loads(data)

    def cmd(self, name, params):
        self.id += 1
        msg = json.dumps([0, self.id, name, params]).encode()
        self.sock.sendall(str(len(msg)).encode() + b":" + msg)
        _, _, err, result = self.recv()
        assert not err, f"{name}: {err}"
        return result

    def js(self, script, *a):
        return self.cmd("WebDriver:ExecuteScript", {"script": script, "args": list(a)})["value"]

    def quit(self):
        try:
            self.js("setTimeout(() => Services.startup.quit(Ci.nsIAppStartup.eAttemptQuit), 100)")
        except OSError:
            pass
        self.sock.close()
        wait("the browser closes", lambda: not main_processes(), 30)


failed = []


def test(f):
    print(f"\n== {f.__doc__}", flush=True)
    t = time.time()
    try:
        f()
        print(f"   ok ({time.time() - t:.1f} s)", flush=True)
    except Exception:
        traceback.print_exc()
        failed.append(f.__doc__)
        shot("failed-" + f.__name__)


@test
def first_start():
    """First start: sets itself up, downloads and checks the engine, opens"""
    write(DATA + "/profile/user.js", USER_JS)
    p = start()
    wait("the download window", lambda: subprocess.run(["xdotool", "search", "--name", "Peeg Browser"], capture_output=True).stdout, 20)
    time.sleep(2)
    shot("1-first-start")
    b = Browser(240)
    assert os.path.realpath(f"/proc/{p.pid}/exe") == ROOT + "/engine/peeg-browser", "the launcher should have become the engine"
    assert not os.path.exists(ROOT + "/engine.extract")
    time.sleep(4)
    shot("2-welcome")
    info = b.js("""return {
        url: gBrowser.currentURI.spec, title: document.title, profile: Services.dirsvc.get("ProfD", Ci.nsIFile).path,
        version: Services.appinfo.version, sandbox: Services.prefs.getIntPref("security.sandbox.content.level"),
        tabsInTitlebar: document.documentElement.hasAttribute("customtitlebar"), autoscroll: Services.prefs.getBoolPref("general.autoScroll"),
        send: !!document.getElementById("peeg-send-button"), policies: Services.policies.status, theme: matchMedia("(prefers-color-scheme: dark)").matches,
        alpha: matchMedia("(-moz-gtk-csd-transparency-available)").matches, menu: getComputedStyle(document.getElementById("nav-bar")).backgroundColor,
        userns: Services.sysinfo.getPropertyAsBool("hasUserNamespaces"), seccomp: Services.sysinfo.getPropertyAsBool("hasSeccompBPF") }""")
    print("   ", json.dumps(info, indent=1).replace("\n", "\n    "))
    assert info["url"] == "about:peeg" and "Peeg Browser" in info["title"]
    assert info["profile"] == DATA + "/profile"
    assert info["tabsInTitlebar"] and info["autoscroll"] and info["send"]
    assert info["policies"] == 1, "policies.json isn't active"
    assert info["sandbox"] >= 4
    if os.environ.get("EXPECT_USERNS"):
        assert info["userns"], "the engine can't use user namespaces: the AppArmor profile isn't working"
    wait("uBlock Origin and Bitwarden", lambda: b.js("""
        const { AddonManager } = ChromeUtils.importESModule("resource://gre/modules/AddonManager.sys.mjs");
        return Promise.all(["uBlock0@raymondhill.net", "{446900e4-71c2-419f-a6a7-df9c091e268b}"].map(id => AddonManager.getAddonByID(id)))
          .then(a => a.every(x => x?.isActive))"""), 90, 2)
    log = read(ROOT + "/peeg/peeg.log")
    assert "window ready" in log and "rror" not in log.replace("console", ""), log


@test
def names():
    """Shows up as Peeg: windows, icon, processes"""
    wins = subprocess.run("xdotool search --class peeg-browser", shell=True, capture_output=True, text=True).stdout.split()
    props = "\n".join(subprocess.run(["xprop", "-id", w, "WM_CLASS", "_NET_WM_NAME", "_GTK_APPLICATION_ID"], capture_output=True, text=True).stdout for w in wins)
    print("   ", props.strip().replace("\n", "\n    "))
    assert re.search(r'WM_CLASS.*"Navigator", "peeg-browser"', props), "window class doesn't match the menu entry"
    nav = next(w for w in wins if "Navigator" in subprocess.run(["xprop", "-id", w, "WM_CLASS"], capture_output=True, text=True).stdout)
    icon = subprocess.run(["xprop", "-id", nav, "-notype", "32x", "_NET_WM_ICON"], capture_output=True, text=True).stdout
    pixels = [int(x, 16) for x in re.findall(r"0xff[0-9a-f]{6}", icon)]
    yellow = sum(1 for p in pixels if (p >> 16 & 255) > 240 and 190 < (p >> 8 & 255) < 220 and (p & 255) < 30)
    print(f"    icon: {len(pixels)} solid pixels, {yellow} Peeg yellow")
    assert pixels and yellow > len(pixels) / 2, "the window doesn't have Peeg's icon"
    exes = processes()
    print("   ", sorted(set(exes.values())), read(f"/proc/{main_processes()[0]}/comm").strip())
    assert not [e for e in exes.values() if os.path.basename(e).startswith("firefox")]
    assert len(main_processes()) == 1


@test
def second_start():
    """A link clicked elsewhere opens in the running window"""
    b = Browser()
    before = b.js("return gBrowser.tabs.length")
    p = start("https://example.com/")
    assert p.wait(30) == 0
    wait("the tab", lambda: b.js("return gBrowser.tabs.length > arguments[0] && gBrowser.tabs.some(t => t.linkedBrowser.currentURI.spec == 'https://example.com/')", before), 30)
    assert len(main_processes()) == 1
    page = tempfile.mkdtemp() + "/my page.html"
    write(page, "<title>local</title><select><option>one<option>two</select><p style='height:4000px'>")
    assert start("my page.html", cwd=os.path.dirname(page)).wait(30) == 0
    wait("the local file", lambda: b.js("return gBrowser.selectedTab.label == 'local'"), 30)
    b.sock.close()


@test
def looks():
    """Menus, address bar and the status bar"""
    b = Browser()
    b.js("window.resizeTo(1100, 700); PanelUI.show()")
    time.sleep(1.5)
    shot("3-app-menu")
    b.js("PanelUI.hide()")
    time.sleep(0.5)
    x, y = b.js("const r = gBrowser.selectedTab.getBoundingClientRect(); return [Math.round(mozInnerScreenX + r.left + 40), Math.round(mozInnerScreenY + r.top + 14)]")
    subprocess.run(["xdotool", "mousemove", str(x), str(y), "click", "3"], check=True)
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
    b.js("window.moveTo(0, 0); gBrowser.selectedTab = gBrowser.tabs.find(t => t.label == 'local'); return 1")
    time.sleep(1)
    x, y = b.js("const r = gBrowser.selectedBrowser.getBoundingClientRect(); return [Math.round(mozInnerScreenX + r.left + 300), Math.round(mozInnerScreenY + r.top + 200)]")
    subprocess.run(["xdotool", "mousemove", str(x), str(y), "click", "2"], check=True)
    wait("the marker", lambda: b.js("return document.getElementById('autoscroller')?.state == 'open'"), 5)
    subprocess.run(["xdotool", "mousemove", str(x), str(y + 150)], check=True)
    time.sleep(1.5)
    shot("7-middle-click")
    subprocess.run(["xdotool", "click", "1"], check=True)
    b.cmd("Marionette:SetContext", {"value": "content"})
    scrolled = b.js("return scrollY")
    print("    scrolled", scrolled, "px")
    assert scrolled > 100
    b.sock.close()


@test
def update_from_the_browser():
    """The Update button: installs a downloaded update and comes back"""
    if not args.update:
        print("    skipped: no newer .deb given")
        return
    newer = re.search(r"_([\d.]+)_amd64", args.update).group(1)
    deb = f"{DATA}/updates/peeg-browser_{newer}_amd64.deb"
    os.makedirs(DATA + "/updates", exist_ok=True)
    shutil.copy(args.update, deb)
    now = read(ROOT + "/peeg/version.txt")
    b = Browser()
    engine = b.js("return Services.appinfo.version")
    write(DATA + "/updates/state.json", json.dumps({"phase": "ready", "peeg_current": now, "peeg_latest": newer, "engine_current": engine,
        "engine_latest": engine, "percent": "", "message": f"Restart to update to Peeg {newer}", "peeg_installer": deb, "engine_staged": "", "checked": "1", "incomplete": ""}))
    b.js("OpenBrowserWindow()")  # reads the state
    wait("the button", lambda: b.js("return document.getElementById('peeg-sb-update').textContent.includes('Restart to update')"), 15)
    old = main_processes()
    shot("8-update-ready")
    b.js("setTimeout(() => document.getElementById('peeg-sb-update').click(), 200)")
    b.sock.close()
    wait("the new version in place", lambda: read(ROOT + "/peeg/version.txt") == newer, 60)
    wait("a new browser", lambda: main_processes() and main_processes() != old, 60)
    b = Browser()
    state = json.loads(read(DATA + "/updates/state.json"))
    print("   ", state["phase"], state["message"])
    assert state["phase"] == "uptodate" and not os.path.exists(deb)
    wait("tabs back", lambda: b.js("return [...Services.wm.getEnumerator('navigator:browser')].some(w => w.gBrowser.tabs.some(t => t.label.includes('Example')))"), 20)
    b.quit()
    # The older .deb in /usr must not put the older version back.
    assert "0.1." not in tool("status").stdout.split("Program")[0]
    if main_processes():
        raise AssertionError("still running")


@test
def looks_for_updates():
    """Asks Mozilla and GitHub for updates"""
    r = tool("update", "check")
    assert r.returncode == 0 and "latest" in r.stdout


@test
def shares_firefox():
    """Opens Firefox's profile, and waits while Firefox has it open"""
    if main_processes():
        Browser().quit()
    prof = FIREFOX + "/abcd1234.default-release"
    write(prof + "/user.js", USER_JS)
    write(prof + "/compatibility.ini", "[Compatibility]\nLastPlatformDir=/usr/lib/firefox\n")
    write(FIREFOX + "/profiles.ini", "[Install4F96D1932A9F858E]\nDefault=abcd1234.default-release\nLocked=1\n\n[Profile0]\nName=default-release\nIsRelative=1\nPath=abcd1234.default-release\n")
    assert "Firefox's default" in tool("status").stdout
    lock = open(prof + "/.parentlock", "w")  # what a running Firefox does
    fcntl.lockf(lock, fcntl.LOCK_EX)
    assert "open now" in tool("status").stdout
    p = start()
    wait("the question", lambda: subprocess.run(["pgrep", "-f", "zenity.*--question"], capture_output=True).stdout, 15)
    time.sleep(1)
    shot("9-firefox-is-open")
    assert not main_processes()
    fcntl.lockf(lock, fcntl.LOCK_UN)
    lock.close()
    # Click Retry: the right-hand button at the bottom.
    win = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "Peeg Browser"], capture_output=True, text=True).stdout.split()[-1]
    geo = dict(l.split("=") for l in subprocess.run(["xdotool", "getwindowgeometry", "--shell", win], capture_output=True, text=True).stdout.split())
    x, y, w, h = (int(geo[k]) for k in ("X", "Y", "WIDTH", "HEIGHT"))
    print("    dialog at", x, y, w, h)
    subprocess.run(["xdotool", "mousemove", str(x + w * 3 // 4), str(y + h - 24), "click", "1"], check=True)
    b = Browser()
    assert b.js("return Services.dirsvc.get('ProfD', Ci.nsIFile).path") == prof
    # The open browser holds the lock our check looks at, and starting again still goes to its window.
    assert "open now" in tool("status").stdout
    assert start("--new-window").wait(30) == 0
    assert len(main_processes()) == 1
    b.quit()
    assert "open now" not in tool("status").stdout


print("\n" + ("FAILED: " + "; ".join(failed) if failed else "All passed."))
for p in main_processes():
    os.kill(p, 15)
shutil.copytree(DATA + "/updates", args.shots + "/updates", dirs_exist_ok=True) if os.path.isdir(DATA + "/updates") else None
sys.exit(1 if failed else 0)
