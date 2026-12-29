"""Temporary: which way of restarting leaves one Dock icon? And is the engine update reliable?"""
import json, os, re, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from smoke import Browser, read, write
shots = sys.argv[1]
APP = "/Applications/Peeg Browser.app"
ENGINE = APP + "/Contents/MacOS/peeg-engine"
def sh(c, secs=300):
    r = subprocess.run(c, shell=True, capture_output=True, text=True, timeout=secs, stdin=subprocess.DEVNULL)
    return (r.stdout + r.stderr).strip()
def pids():
    return [int(l.split(None, 1)[0]) for l in sh("ps -axo pid=,comm=").splitlines() if l.endswith(ENGINE)]
Browser.main_processes = staticmethod(pids)
def dock():
    return sh("""osascript -e 'tell application "System Events" to tell process "Dock" to get name of every UI element of list 1'""").split(", ").count("Peeg Browser")
if pids():
    Browser().quit()
sh("pkill UserNotificationCenter")
for mode in "0", "a", "b", "c":
    try:
        sh(f"launchctl setenv PEEG_DOCK {mode}; defaults delete com.apple.dock recent-apps; killall Dock; sleep 5")
        n = [dock()]
        sh(f"open '{APP}'"); b = Browser(); time.sleep(2); n.append(dock()); old = pids()
        for i in range(2):
            b.js("setTimeout(() => Services.startup.quit(Ci.nsIAppStartup.eAttemptQuit | Ci.nsIAppStartup.eRestart), 100)"); b.sock.close()
            time.sleep(6); b = Browser(); time.sleep(3); n.append(dock())
        new = pids()
        info = sh("lsappinfo info io.github.emboots.peeg-browser | grep -iE 'path|parent'")
        prof = b.js("return Services.dirsvc.get('ProfD', Ci.nsIFile).path")
        front = b.js("return Services.focus.activeWindow == window")
        sh(f"screencapture -x '{shots}/dock-{mode}.png'")
        b.quit(); time.sleep(3); n.append(dock())
        sh(f"open '{APP}'"); b = Browser(); time.sleep(3); n.append(dock()); b.quit()
        print(f"MODE {mode}: before, opened, restarted, restarted, closed, opened: {n}; pids {old} {new}; {prof}; front {front}\n   {info}", flush=True)
    except Exception as e:
        print(f"MODE {mode}: {e!r} {n} {pids()} " + sh("ps -axo pid,ppid,command | grep -i peeg | cut -c1-200"), flush=True)
        sh("pkill peeg-engine; sleep 3")
sh("launchctl unsetenv PEEG_DOCK")
tool, ini = APP + "/Contents/MacOS/peeg-tool", APP + "/Contents/Resources/application.ini"
for i in range(3 if os.uname().machine == "x86_64" else 0):
    try:
        t = time.time()
        write(ini, re.sub(r"\nVersion=.+", "\nVersion=100.0", read(ini)))
        for a in "check", "download", "apply --restart":
            r = sh(f"'{tool}' update {a}")
        first = pids()
        b = Browser()
        print("UPDATE", i, first, pids(), b.js("return Services.appinfo.version"), re.search(r"\nVersion=(.+)", read(ini)).group(1), f"{time.time() - t:.0f} s", r[-100:], flush=True)
        b.quit()
    except Exception as e:
        print("UPDATE", i, repr(e), pids(), flush=True)
