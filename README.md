# Peeg Browser

A lean Firefox for Windows, Linux Mint and macOS in Peeg's design language. It has a small Rust launcher and a
tool for updates and for bringing over your Firefox data.

It's real Firefox underneath, so every site works, full uBlock Origin works, and Bitwarden
works. Peeg removes the extras, limits how many background processes Firefox starts, puts idle
tabs to sleep, and restyles the window to match Peeg.

## Installing

### Windows

Download `PeegBrowser-<version>-setup.exe` from the
[latest release](https://github.com/EMBoots/peeg-browser/releases/latest) and run it. It
installs for your Windows user only (no admin needed) into
`%LOCALAPPDATA%\Programs\Peeg Browser`, adds a Start menu shortcut and an optional desktop
shortcut, and registers Peeg as a browser you can pick in **Settings → Default apps**.

During setup the installer downloads the Firefox engine straight from Mozilla. Peeg checks
Mozilla's signature and published checksum before using it. If the download fails, Peeg copies
the engine from your installed Firefox instead.

| | |
|---|---|
| **Peeg Browser** | The browser. |
| **Peeg Tool** | Double-click it for a menu: check for updates, choose which profile Peeg uses, copy data from Firefox, repair. |

Uninstalling Peeg never touches Firefox. It asks whether to also delete Peeg's own data folder.

### Linux Mint, LMDE, Debian, Ubuntu

For 64-bit PCs: Linux Mint 21 or newer, LMDE 6 or newer, Debian 12 or newer, Ubuntu 22.04 or newer.

Download `peeg-browser_<version>_amd64.deb` from the
[latest release](https://github.com/EMBoots/peeg-browser/releases/latest) and double-click it, or:

```
sudo apt install ./peeg-browser_*_amd64.deb
```

**Peeg Browser** and **Peeg Tool** are then in the menu under Internet. The first start downloads the
Firefox engine from Mozilla into your home folder, and checks it against Mozilla's signed checksums.
To make Peeg the default browser, pick it in **Preferred Applications**.

Peeg runs from your home folder, so its updates don't ask for a password. The installed package only
starts it, and doesn't need updating itself.

To remove it: `sudo apt remove peeg-browser`, then delete `~/.local/share/peeg-browser` (the program)
and `~/.config/peeg-browser` (Peeg's own data).

### macOS

For macOS 10.15 or newer, on Apple silicon and Intel Macs.

1. Download `PeegBrowser-<version>.dmg` from the
   [latest release](https://github.com/EMBoots/peeg-browser/releases/latest) and open it.
2. Double-click **Install Peeg Browser**. macOS says it can't check it, because Peeg isn't registered
   with Apple (that costs a yearly fee). Click **Done**.
3. Open **System Settings → Privacy & Security**, scroll down, and click **Open Anyway** next to
   "Install Peeg Browser". On macOS 14 and older you can right-click it and choose **Open** instead.

It downloads the Firefox engine from Mozilla, checks Mozilla's signature and checksum, puts
**Peeg Browser** in your Applications folder and opens it. You only do this once: updates come through the
Update button.

**Peeg Tool** is in the menu bar under **Tools**. To make Peeg the default browser, pick it in **System
Settings → Desktop & Dock → Default web browser**.

What doesn't work: passkeys saved in iCloud Keychain and Touch ID on websites. Apple only allows those for
browsers it has approved. Passkeys in Bitwarden and USB security keys don't need that.

When Peeg restarts itself for Troubleshoot Mode or a language change, the Dock can show a second Peeg icon among
the recent apps. It does nothing, and it goes away as you open other apps. Updates don't cause it.

To remove it, drag **Peeg Browser** to the Trash and delete `~/Library/Application Support/Peeg Browser`
(Peeg's own data).

### Your Firefox data

Peeg opens **your Firefox profile** directly. You get the same tabs (it starts where Firefox
left off), bookmarks, history, passwords, cookies and sign-ins, and everything stays in sync
both ways. Peeg's look, memory settings and extras live in Peeg itself, not in the profile, so
Firefox looks the same as before.

Peeg and Firefox can't have the profile open at the same time. If Firefox is open when you
start Peeg, Peeg asks you to close it first.

uBlock Origin and Bitwarden get added to the profile if it doesn't have them yet, so they show
up in Firefox too. For Vaultwarden, choose "Self-hosted" on Bitwarden's sign-in screen and enter
your server's URL.

Prefer to keep them apart? In **Peeg Tool**:
- **Use Peeg's own separate profile** gives Peeg a fresh profile of its own.
- **Copy Firefox's data into Peeg's own profile** copies bookmarks, history, passwords,
  cookies and open tabs once, then they're separate.
- **Share Firefox's profile** goes back to the default.

If Firefox isn't installed, Peeg uses its own profile.

On Linux:
- Mint gets Firefox updates a little later than Mozilla. If Peeg has already moved to a newer engine,
  Firefox may say its profile was used by a newer version until you install its update in the **Update
  Manager**. If that bothers you, use Peeg's own profile.
- Peeg doesn't share a Firefox ESR profile (Debian's default Firefox) on its own, because ESR couldn't
  open it afterwards.

## What's different from stock Firefox

**Memory.** Measured on the same 6 sites (Wikipedia, GitHub, The Verge, CNN, Reddit, YouTube):

| | processes | committed | resident |
|---|---|---|---|
| Stock Firefox, no extensions | 61 | 3.6 GB | 1.0 GB |
| Peeg, with uBlock Origin and Bitwarden | 17 | 2.4 GB | 0.75 GB |
| Peeg, after "Sleep tabs" | 9 | 1.0 GB | 0.32 GB |

The savings come from:
- 4 content processes instead of 8, and 1 process per site instead of up to 4. Site isolation
  stays on.
- No spare process kept warm in the background, and no hidden preloaded new-tab page.
- Smaller Back/Forward and memory caches.
- Restored tabs load only when you click them.
- uBlock Origin, because ads and trackers are the heaviest part of most pages.
- **Tab sleeping:** background tabs sleep after 15 minutes, or right away with the status bar
  button. Sleeping tabs show dimmed and in italics and reload when clicked. Pinned and private
  tabs, both halves of a split view, and tabs playing media, in a call or sharing your camera or
  microphone never sleep.

**Removed.** Telemetry, studies, sponsored suggestions and shortcuts, the AI chatbot and other
AI features, Firefox View, product promos and nudges ("pin to taskbar", "set as default"),
"recommended extensions", the account sign-in promo, and the welcome and terms screens.

**Home page.** The home page and new tabs show a small **Welcome to Peeg** page. It's a static
page built into Peeg: no scripts, nothing loaded from the web, and no extra process.

**Send to Peeg.** The button right of the address bar sends the product page you're on to your
[Peeg garage](https://github.com/EMBoots/fb-garage)'s shopping list. It fills in the name, price,
picture, part number and link, and you pick the car and part. Peeg finds your garage's address
from your open tabs or history the first time, or asks for it. Right-click the button to open
your garage or change the address.

**Look.** Peeg's colours are used throughout:
- Dark greys #161616 / #232323 / #262626 / #2b2b2b.
- Peeg yellow (#ffcd05) for the active tab's line, the address bar and the picked result.
- Blue (#4772b3) for selections and menus.
- Flat 28px tabs and small 3–8px corners.
- Menus like Peeg's: a solid #1f1f1f popup with a thin border, compact rows, blue highlight,
  and faint shortcut text.
- Short animations for tabs, menus, buttons and address bar results. They're off when the
  system's animations are off (Windows: **Animation effects**, Mint: **Effects**, macOS: **Reduce motion**).

There's also a Peeg status bar showing tab count, sleeping tabs, RAM and updates. Click RAM to
see each tab's memory. The half-circle button switches between dark and light.

### Settings

All of them are in `about:config`, and changes stick:

| setting | default | |
|---|---|---|
| `peeg.tabs.sleepAfterMinutes` | 15 | 0 turns tab sleeping off |
| `peeg.statusbar.enabled` | true | |
| `peeg.update.autoCheck` | true | check for updates at start and every 6 hours (10 minutes after a failed check) |
| `peeg.welcome.newTab` | true | false = blank new tabs (restart to apply) |
| `browser.startup.homepage` | about:peeg | the Welcome page |
| `peeg.send.enabled` | true | false = no "Send to Peeg" button (restart to apply) |
| `peeg.garage.url` | empty | your Peeg garage's address; empty = find it, or ask |
| `dom.ipc.processCount` | 4 | lower = less RAM, higher = more parallel |
| `browser.startup.page` | 3 | 3 = reopen last session, 1 = blank page |
| `signon.rememberSignons` | false | Firefox's password saving (Bitwarden does this) |

## Updates

Updates work like Firefox's. Peeg checks shortly after it starts and then every 6 hours. When
there's an update, a yellow **Update** button appears in the status bar:

1. Click **Update**. It downloads in the background while you keep browsing (**Updating 42%**).
2. Click **Restart to update**. Peeg closes, installs the update, and reopens with your tabs.

If you close Peeg instead, the update is installed the next time you start it.

Two things update:
- **The Firefox engine** (security fixes), downloaded from Mozilla and checked against
  Mozilla's signature and SHA-512 checksums. Firefox's own updater is turned off so the
  two don't fight.
- **Peeg itself** (theme, settings, launcher), downloaded from this repo's GitHub releases and
  checked against the release's `SHA256SUMS.txt`.

Click the Peeg logo in the status bar to check right away, or run **Peeg Tool** and choose
**1) Check for updates**.

### Publishing a Peeg release

Bump `version` in `Cargo.toml`, commit and push, then tag:

```
git tag v0.2.0
git push origin v0.2.0
```

GitHub Actions builds the Windows installer, the `.deb` and the `.dmg`, tests the `.deb` on the systems Mint
and LMDE are built on and the `.dmg` on Apple silicon and Intel Macs, and publishes one release with all of
them. Every Peeg install offers it within 6 hours.

## Folder layout

```
%LOCALAPPDATA%\Programs\Peeg Browser\    the program (replaced by updates)
  Peeg Browser.exe   launcher (Rust)
  Peeg Tool.exe      updates, import, repair (Rust)
  engine\            Firefox engine + Peeg config:
                       peeg.exe                    copy of firefox.exe with Peeg's name and icon, for Task Manager
                       peeg.cfg                    memory settings, tab sleeping, status bar, update button
                       defaults\pref\autoconfig.js
                       distribution\policies.json  installs uBlock Origin + Bitwarden, removes extras
  peeg\              theme (peeg-chrome.css), Welcome page and icons

%APPDATA%\Peeg Browser\                   your data (kept by updates)
  peeg.ini           which profile Peeg uses
  profile\           Peeg's own profile (only if you switch away from sharing Firefox's)
  updates\           update downloads and status
```

On Linux, the program folder is `~/.local/share/peeg-browser` (with `peeg-browser` and `peeg-tool` in it)
and your data is in `~/.config/peeg-browser`.

On macOS, all of the program is inside `Peeg Browser.app`, which is Mozilla's app with Peeg's files added
(`src/os/macos.rs` lists them). Your data is in `~/Library/Application Support/Peeg Browser`.

**Portable mode (Windows and Linux):** put an empty file named `portable` next to the launcher, and the data
lives in that folder instead.

## Building

Needs Rust (stable). With the MSVC build tools, the exes get Peeg's icon and version info. On
the GNU toolchain they build without them.

```
cargo build --release
iscc /DAppVersion=0.1.0 installer\peeg.iss
```

On Linux:

```
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
sh installer/linux/build-deb.sh
```

On a Mac:

```
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --target aarch64-apple-darwin --target x86_64-apple-darwin
sh installer/macos/build-dmg.sh
```

`tests/linux-smoke.sh` and `tests/macos-smoke.py` install Peeg on a test machine and drive the browser like a
user would. What differs between the systems is in `src/os/`.

The theme and settings live in `assets\`. They're built into the exes and written into the
engine at every start, so a rebuild is all it takes to change them.

## Trademarks

Peeg Browser runs on Mozilla Firefox but isn't made or endorsed by Mozilla. It doesn't
redistribute Firefox: it downloads the official build from Mozilla onto your computer. Firefox is a
trademark of the Mozilla Foundation.
