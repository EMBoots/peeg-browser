"""Temporary: does Mozilla's own Firefox also leave a second Dock icon when it restarts itself?"""
import os, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from smoke import USER_JS, Browser, wait, write
shots = sys.argv[1]
def sh(c):
    r = subprocess.run(c, shell=True, capture_output=True, text=True, timeout=300)
    return (r.stdout + r.stderr).strip()
def dock(when):
    names = sh("""osascript -e 'tell application "System Events" to tell process "Dock" to get name of every UI element of list 1'""")
    print(when, "| Firefox:", names.split(", ").count("Firefox"), "| Peeg:", names.split(", ").count("Peeg Browser"), "|", names[-120:], flush=True)
    sh(f"screencapture -x '{shots}/dock-{when}.png'")
class Fx(Browser):
    def __init__(self):
        self.id = 0
        wait("Firefox answers", self.connect, 60)
        self.sock.settimeout(40)
        self.cmd("WebDriver:NewSession", {"capabilities": {}})
        self.cmd("Marionette:SetContext", {"value": "chrome"})
pids = lambda: sh("pgrep -f '/Applications/Firefox.app/Contents/MacOS/firefox'").split()
print(sh("pkill peeg-engine; sleep 3; curl -sLo /tmp/fx.dmg 'https://ftp.mozilla.org/pub/firefox/releases/162.0.2/mac/en-US/Firefox%20162.0.2.dmg' && mkdir -p /tmp/fx && hdiutil attach -nobrowse -readonly -mountpoint /tmp/fx /tmp/fx.dmg >/dev/null && rm -rf /Applications/Firefox.app && ditto /tmp/fx/Firefox.app /Applications/Firefox.app && ls /Applications | grep -i fire"))
prof = os.path.expanduser("~/Library/Application Support/Firefox/Profiles/stock")
write(prof + "/user.js", USER_JS)
for k in "MOZ_MARIONETTE", "MOZ_REMOTE_ALLOW_SYSTEM_ACCESS":
    sh(f"launchctl setenv {k} 1")
dock("0-before")
start = lambda: subprocess.run(["open", "/Applications/Firefox.app", "--args", "-profile", prof], check=True)
start(); b = Fx(); time.sleep(3); dock("1-started")
old = pids()
b.js("setTimeout(() => Services.startup.quit(Ci.nsIAppStartup.eAttemptQuit | Ci.nsIAppStartup.eRestart), 100)"); b.sock.close()
time.sleep(4); b = Fx(); time.sleep(3); print(old, pids()); dock("2-restarted")
b.js("setTimeout(() => Services.startup.quit(Ci.nsIAppStartup.eAttemptQuit), 100)"); b.sock.close(); time.sleep(6); dock("3-closed")
start(); b = Fx(); time.sleep(3); dock("4-opened-again")
sh("pkill -x firefox")
print(sh("defaults read com.apple.dock recent-apps")[:6000])
