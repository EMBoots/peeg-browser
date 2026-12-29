"""Temporary: what makes the second Dock icon?"""
import os, plistlib, re, shutil, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from smoke import USER_JS, Browser, wait, write
shots = sys.argv[1]
APP = "/Applications/Peeg Browser.app"
ENGINE = APP + "/Contents/MacOS/peeg-engine"
PLIST = APP + "/Contents/Info.plist"
PROF = os.path.expanduser("~/dockprof")
LSREG = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
write(PROF + "/user.js", USER_JS)
def sh(c, secs=120):
    r = subprocess.run(c, shell=True, capture_output=True, text=True, timeout=secs, stdin=subprocess.DEVNULL)
    return (r.stdout + r.stderr).strip()
WATCH = "MacOS/peeg-engine"
def pids():
    return [int(l.split(None, 1)[0]) for l in sh("ps -axo pid=,comm=").splitlines() if l.endswith(WATCH)]
Browser.main_processes = staticmethod(pids)
def dock(name="Peeg Browser"):
    time.sleep(3)
    return sh("""osascript -e 'tell application "System Events" to tell process "Dock" to get name of every UI element of list 1'""").split(", ").count(name)
def clean():
    sh("pkill peeg-engine; sleep 3; defaults delete com.apple.dock recent-apps; killall Dock; sleep 5")
def restart(b):
    b.js("setTimeout(() => Services.startup.quit(Ci.nsIAppStartup.eAttemptQuit | Ci.nsIAppStartup.eRestart), 100)"); b.sock.close(); time.sleep(5)
    return Browser()
def report(name, f):
    n = []
    try:
        clean()
        n.append(dock())
        f(n)
    except Exception as e:
        n.append(repr(e))
    print(f"DOCK {name}: {n}", flush=True)
    sh(f"screencapture -x '{shots}/dock-{name.split()[0]}.png'")
    if pids(): sh("pkill peeg-engine; sleep 3")
def cycle(cmd, again=2, then_restart=True):
    def f(n):
        for i in range(again):
            sh(cmd); b = Browser(); n.append(dock()); b.quit(); n.append(dock())
        if then_restart:
            sh(cmd); b = restart(Browser()); n.append(dock()); b.quit(); n.append(dock())
    return f
def patched(changes, f):
    def g(n):
        data = open(PLIST, "rb").read()
        d = plistlib.loads(data); d.update(changes)
        try:
            open(PLIST, "wb").write(plistlib.dumps(d)); sh(f"touch '{APP}'; {LSREG} -f '{APP}'"); clean()
            f(n)
        finally:
            open(PLIST, "wb").write(data); sh(f"touch '{APP}'; {LSREG} -f '{APP}'")
    return g
class Fx(Browser):
    def __init__(self):
        self.id = 0
        wait("Firefox answers", self.connect, 60)
        self.sock.settimeout(40)
        self.cmd("WebDriver:NewSession", {"capabilities": {}})
        self.cmd("Marionette:SetContext", {"value": "chrome"})
def stock(n):
    write(PROF + "-fx/user.js", USER_JS)
    start = f"open /Applications/Firefox.app --args -profile '{PROF}-fx'"
    sh(start); b = Fx(); n.append(dock("Firefox")); b.quit(); n.append(dock("Firefox"))
    sh(start); b = Fx(); n.append(dock("Firefox"))
    b.js("setTimeout(() => Services.startup.quit(Ci.nsIAppStartup.eAttemptQuit | Ci.nsIAppStartup.eRestart), 100)"); b.sock.close(); time.sleep(5)
    b = Fx(); n.append(dock("Firefox")); b.quit(); n.append(dock("Firefox"))
def reopened_after(delay):
    def f(n):
        sh(f"open '{APP}'"); b = Browser(); n.append(dock()); b.quit()
        time.sleep(delay)
        sh(f"open '{APP}'"); b = Browser(); n.append(dock()); b.quit(); n.append(dock())
    return f
def update(n):
    tool, ini = APP + "/Contents/MacOS/peeg-tool", APP + "/Contents/Resources/application.ini"
    text = open(ini).read()
    write(ini, re.sub(r"\nVersion=.+", "\nVersion=100.0", text))
    sh(f"'{tool}' update check"); sh(f"'{tool}' update download", 300)
    # Opened with a link, so the waiting update isn't installed yet.
    p = subprocess.Popen([tool, "update", "apply", "--restart"], stdin=subprocess.DEVNULL) if False else None
    sh(f"open '{APP}'"); b = Browser(); n.append(dock()); n.append(b.js("return Services.appinfo.version")); b.quit(); n.append(dock())
def update_while_open(n):
    tool = APP + "/Contents/MacOS/peeg-tool"
    sh(f"open '{APP}'"); b = Browser(); n.append(dock())
    ini = APP + "/Contents/Resources/application.ini"
    write(ini, re.sub(r"\nVersion=.+", "\nVersion=100.0", open(ini).read()))
    sh(f"'{tool}' update check"); sh(f"'{tool}' update download", 300)
    p = subprocess.Popen([tool, "update", "apply", "--restart"], stdin=subprocess.DEVNULL)
    time.sleep(1); b.quit(); p.wait(120)
    b = Browser(); n.append(dock()); b.quit(); n.append(dock())
sh("rm -rf /Applications/Firefox.app; curl -sLo /tmp/fx.dmg 'https://ftp.mozilla.org/pub/firefox/releases/162.0.2/mac/en-US/Firefox%20162.0.2.dmg'; mkdir -p /tmp/fx; hdiutil attach -nobrowse -readonly -mountpoint /tmp/fx /tmp/fx.dmg; ditto /tmp/fx/Firefox.app /Applications/Firefox.app", 300)
for d in 0, 1, 3:
    report(f"2-reopened-after-{d}s", reopened_after(d))
report("3-update-waiting-then-open", update)
report("4-update-while-open", update_while_open)
WATCH = "Firefox.app/Contents/MacOS/firefox"
report("1-mozilla-firefox-restart", stock)
sh("pkill -x firefox")
