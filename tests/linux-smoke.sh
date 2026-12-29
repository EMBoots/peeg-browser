#!/bin/sh
# Installs a Peeg .deb and runs linux-smoke.py for a new test user on a virtual screen. For test
# machines only (CI): run as root.
#   tests/linux-smoke.sh peeg-browser_x_amd64.deb newer.deb SHOTS_DIR
set -eux
deb=$(realpath "$1") newer=$(realpath "$2") shots=$3
here=$(dirname "$(realpath "$0")")
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
# What a desktop has anyway, and the test tools. --no-install-recommends, so that a missing dependency of the .deb shows.
apt-get install -qy --no-install-recommends xvfb xauth xfwm4 dbus dbus-x11 xdotool x11-utils imagemagick python3 procps fonts-ubuntu fonts-dejavu-core adwaita-icon-theme desktop-file-utils ||
  apt-get install -qy --no-install-recommends xvfb xauth xfwm4 dbus dbus-x11 xdotool x11-utils imagemagick python3 procps fonts-dejavu-core adwaita-icon-theme desktop-file-utils
useradd -m tester
work=/home/tester/work
mkdir -p "$work/shots"
cp "$deb" "$newer" "$here/linux-smoke.py" "$here/smoke.py" "$work/"
chown -R tester: "$work"
# Mint 22 and Ubuntu 24.04 have this on; some test machines turn it off. (Older ones never have it.)
if [ -n "${EXPECT_USERNS:-}" ] && [ -f /etc/apparmor.d/abi/4.0 ]; then
    sysctl -w kernel.apparmor_restrict_unprivileged_userns=1
fi
cp "$deb" /tmp/peeg.deb
apt-get install -qy --no-install-recommends /tmp/peeg.deb
desktop-file-validate /usr/share/applications/peeg-browser.desktop /usr/share/applications/peeg-tool.desktop
status=0
runuser -u tester -- env -u XDG_CONFIG_HOME -u XDG_RUNTIME_DIR HOME=/home/tester EXPECT_USERNS="${EXPECT_USERNS:-}" LANG=C.UTF-8 \
    xvfb-run -a -s "-screen 0 1280x800x24 +extension Composite" dbus-run-session -- \
    sh -c "cd $work && (xfwm4 --compositor=on 2>/dev/null &) && sleep 2 && exec python3 -u linux-smoke.py --shots shots --update $(basename "$newer")" || status=$?
mkdir -p "$shots"
cp -r "$work/shots/." "$shots/"
cp /home/tester/.local/share/peeg-browser/peeg/peeg.log "$shots/" || true
apt-get remove -qy peeg-browser
test ! -e /etc/apparmor.d/peeg-browser && test ! -e /usr/bin/peeg-browser
exit $status
