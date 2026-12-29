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
    return [int(l.split(None, 1)[0]) for l in sh("ps -axo pid=,comm=").splitlines() if l.endswith(("MacOS/peeg-engine", "MacOS/Peeg Browser"))]
Browser.main_processes = staticmethod(pids)
def dock(name="Peeg Browser"):
    time.sleep(3)
    return sh("""osascript -e 'tell application "System Events" to tell process "Dock" to get name of every UI element of list 1'""").split(", ").count(name)
def clean():
    sh("pkill -f "MacOS/Peeg Browser"; sleep 3; defaults delete com.apple.dock recent-apps; killall Dock; sleep 5")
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
    if pids(): sh("pkill -f "MacOS/Peeg Browser"; sleep 3")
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
def update_while_open(n):
    tool = APP + "/Contents/MacOS/peeg-tool"
    sh(f"open '{APP}'"); b = Browser(); n.append(dock())
    ini = APP + "/Contents/Resources/application.ini"
    write(ini, re.sub(r"\nVersion=.+", "\nVersion=100.0", open(ini).read()))
    sh(f"'{tool}' update check"); sh(f"'{tool}' update download", 300)
    p = subprocess.Popen([tool, "update", "apply", "--restart"], stdin=subprocess.DEVNULL)
    time.sleep(1); b.quit(); p.wait(120)
    b = Browser(); n.append(dock()); b.quit(); n.append(dock())
def twice(n):
    sh(f"open '{APP}'"); b = Browser(); n.append(dock())
    for i in range(2):
        b = restart(b); n.append(dock())
    n.append(b.js("return Services.focus.activeWindow == window"))
    b.quit(); n.append(dock()); sh(f"open '{APP}'"); b = Browser(); n.append(dock()); b.quit()
for mode in "1", "2", "3":
    sh(f"launchctl setenv PEEG_DOCK {mode}")
    report(f"mode{mode}", twice)
def safe(n):
    sh(f"open '{APP}'"); b = Browser()
    b.js("setTimeout(() => Services.startup.restartInSafeMode(Ci.nsIAppStartup.eAttemptQuit), 100)"); b.sock.close(); time.sleep(8)
    sh(f"screencapture -x '{shots}/safe.png'"); n.append(pids())
sh("launchctl setenv PEEG_DOCK 1")
report("troubleshoot1", safe)
