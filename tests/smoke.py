"""What the Linux and macOS user tests share: waiting, the connection to the browser, the list of results."""
import json, os, socket, time, traceback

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


class Browser:
    """Marionette connection, browser-window context."""
    main_processes = None  # set by the test: a function listing the browser's main processes

    def __init__(self, secs=60):
        self.id = 0
        wait("the browser answers", self.connect, secs)
        self.sock.settimeout(40)
        self.cmd("WebDriver:NewSession", {"capabilities": {}})
        self.cmd("Marionette:SetContext", {"value": "chrome"})
        wait("Peeg's status bar", lambda: self.js("return !!document.getElementById('peeg-statusbar')"), 30)

    def connect(self):
        self.sock = socket.create_connection(("127.0.0.1", 2828), 2)
        return self.recv()  # it hangs up while it's still busy with the previous connection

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
        wait("the browser closes", lambda: not Browser.main_processes(), 30)

    def addons_ready(self):
        """uBlock Origin and Bitwarden are installed and on."""
        wait("uBlock Origin and Bitwarden", lambda: self.js("""
            const { AddonManager } = ChromeUtils.importESModule("resource://gre/modules/AddonManager.sys.mjs");
            return Promise.all(["uBlock0@raymondhill.net", "{446900e4-71c2-419f-a6a7-df9c091e268b}"].map(id => AddonManager.getAddonByID(id)))
              .then(a => a.every(x => x?.isActive))"""), 90, 2)


def keeps_profile_after_restart(b, profile, ini):
    """The browser restarts itself and comes back with the same profile, without changing Firefox's list of profiles."""
    before, old = read(ini), Browser.main_processes()
    b.js("setTimeout(() => Services.startup.quit(Ci.nsIAppStartup.eAttemptQuit | Ci.nsIAppStartup.eRestart), 100)")
    b.sock.close()
    wait("the restarted browser", lambda: Browser.main_processes() and not set(Browser.main_processes()) & set(old), 60)
    b = Browser()
    have = b.js("return Services.dirsvc.get('ProfD', Ci.nsIFile).path")
    assert os.path.realpath(have) == os.path.realpath(profile), f"came back with {have}"
    assert "default-release-1" not in read(ini) and read(ini).count("[Install") == before.count("[Install"), read(ini)
    return b


def ready_state(version, engine, newer, package):
    """state.json as it is once a Peeg update is downloaded."""
    return json.dumps({"phase": "ready", "peeg_current": version, "peeg_latest": newer, "engine_current": engine, "engine_latest": engine, "percent": "",
        "message": f"Restart to update to Peeg {newer}", "peeg_installer": package, "engine_staged": "", "checked": "1", "incomplete": ""})


failed = []
on_failure = lambda name: None  # set by the test: takes a screenshot


def test(f):
    print(f"\n== {f.__doc__}", flush=True)
    t = time.time()
    try:
        f()
        print(f"   ok ({time.time() - t:.1f} s)", flush=True)
    except Exception:
        traceback.print_exc()
        failed.append(f.__doc__)
        on_failure(f.__name__)
