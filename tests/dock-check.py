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
def pids():
    return [int(l.split(None, 1)[0]) for l in sh("ps -axo pid=,comm=").splitlines() if l.endswith(("MacOS/peeg-engine", "MacOS/firefox"))]
Browser.main_processes = staticmethod(pids)
def dock():
    time.sleep(3)
    return sh("""osascript -e 'tell application "System Events" to tell process "Dock" to get name of every UI element of list 1'""").split(", ").count("Peeg Browser")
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
print("registered:", sh(f"{LSREG} -dump | grep -E '^path: .*Peeg'"))
report("1-open-close-only", cycle(f"open '{APP}'", 3, False))
report("2-direct-engine-as-main", patched({"CFBundleExecutable": "peeg-engine"}, cycle(f"open '{APP}' --args -profile '{PROF}'")))
report("3-one-instance", patched({"LSMultipleInstancesProhibited": True}, cycle(f"open '{APP}'")))
def pinned(n):
    sh("""defaults write com.apple.dock persistent-apps -array-add '<dict><key>tile-data</key><dict><key>file-data</key><dict><key>_CFURLString</key><string>/Applications/Peeg Browser.app</string><key>_CFURLStringType</key><integer>0</integer></dict></dict></dict>'; killall Dock; sleep 5""")
    n.append(dock())
    cycle(f"open '{APP}'")(n)
if os.uname().machine == "arm64":
    report("5-engine-from-shell", lambda n: [cycle(f"open '{APP}'", 1, False)(n), subprocess.Popen([ENGINE, "-profile", PROF], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env={**os.environ, "MOZ_MARIONETTE": "1", "MOZ_REMOTE_ALLOW_SYSTEM_ACCESS": "1"}), Browser().sock.close(), n.append(dock())])
report("4-pinned", pinned)
