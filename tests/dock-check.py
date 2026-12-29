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
def update_while_open(n):
    tool = APP + "/Contents/MacOS/peeg-tool"
    sh(f"open '{APP}'"); b = Browser(); n.append(dock())
    ini = APP + "/Contents/Resources/application.ini"
    write(ini, re.sub(r"\nVersion=.+", "\nVersion=100.0", open(ini).read()))
    sh(f"'{tool}' update check"); sh(f"'{tool}' update download", 300)
    p = subprocess.Popen([tool, "update", "apply", "--restart"], stdin=subprocess.DEVNULL)
    time.sleep(1); b.quit(); p.wait(120)
    b = Browser(); n.append(dock()); b.quit(); n.append(dock())
WAIT = f"while pgrep -f 'MacOS/peeg-engine' >/dev/null; do sleep 0.1; done; "
def spawn(b, command):
    b.js("""const p = Cc["@mozilla.org/process/util;1"].createInstance(Ci.nsIProcess);
        const f = Cc["@mozilla.org/file/local;1"].createInstance(Ci.nsIFile); f.initWithPath("/bin/sh"); p.init(f);
        p.runwAsync(["-c", arguments[0]], 2)""", command)
def inside(command, before=""):
    def f(n):
        sh(f"open '{APP}'"); b = Browser(); n.append(dock())
        if before: b.js(before)
        if command:
            spawn(b, command); time.sleep(1); b.quit()
            b = Browser(90)
        else:
            b = restart(b)
        n.append(dock())
        print("   ", sh("lsappinfo info io.github.emboots.peeg-browser | grep -iE 'parent|original'").replace("\n", " "))
        b.quit(); n.append(dock())
    return f
def button(n):
    tool, ini = APP + "/Contents/MacOS/peeg-tool", APP + "/Contents/Resources/application.ini"
    sh(f"open '{APP}'"); b = Browser(); n.append(dock())
    write(ini, re.sub(r"\nVersion=.+", "\nVersion=100.0", open(ini).read()))
    sh(f"'{tool}' update check"); sh(f"'{tool}' update download", 300)
    old = pids()
    b.js("OpenBrowserWindow()")
    wait("the button", lambda: b.js("return document.getElementById('peeg-sb-update').textContent.includes('Restart to update')"), 20)
    b.js("setTimeout(() => document.getElementById('peeg-sb-update').click(), 200)"); b.sock.close()
    wait("a new browser", lambda: pids() and pids() != old, 90)
    b = Browser(); n.append(dock()); n.append(b.js("return Services.appinfo.version")); b.quit(); n.append(dock())
report("a-update-button", button)
report("b-restart", inside(None))
report("c-open-from-inside", inside(WAIT + f"open '{APP}'"))
report("d-open-from-inside-clean-env", inside(WAIT + f"env -i HOME=\"$HOME\" USER=\"$USER\" PATH=/usr/bin:/bin open '{APP}'"))
report("e-restart-clean-env", inside(None, "for (const k of ['__CFBundleIdentifier', 'XPC_SERVICE_NAME', 'XPC_FLAGS', 'PEEG_DATA_DIR']) Services.env.set(k, '')"))
report("f-restart-no-dock-early", inside(None, "Services.env.set('MOZ_LAUNCHED_CHILD', '')"))
print(sh(f"codesign --force --sign - '{APP}/Contents/MacOS/Peeg Browser'; codesign --force --sign - '{APP}'; codesign --verify '{APP}'; {LSREG} -f '{APP}'")[-600:])
report("g-restart-sealed-app", inside(None))
