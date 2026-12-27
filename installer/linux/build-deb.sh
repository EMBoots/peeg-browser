#!/bin/sh
# Builds the .deb for Linux Mint, LMDE, Debian and Ubuntu. Needs dpkg-deb, and the programs built with
#   cargo build --release --target x86_64-unknown-linux-musl
# (musl: one program that runs on every version, whatever its system libraries.)
#
#   installer/linux/build-deb.sh          → installer/Output/peeg-browser_<version>_amd64.deb
set -eu
cd "$(dirname "$0")/../.."
here=installer/linux
bin="${BIN_DIR:-target/x86_64-unknown-linux-musl/release}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"

install -Dm755 "$bin/peeg" "$root/usr/lib/peeg-browser/peeg-browser"
install -Dm755 "$bin/peeg-tool" "$root/usr/lib/peeg-browser/peeg-tool"
mkdir -p "$root/usr/bin"
ln -s ../lib/peeg-browser/peeg-browser "$root/usr/bin/peeg-browser"
ln -s ../lib/peeg-browser/peeg-tool "$root/usr/bin/peeg-tool"
install -Dm644 "$here/peeg-browser.desktop" "$root/usr/share/applications/peeg-browser.desktop"
install -Dm644 "$here/peeg-tool.desktop" "$root/usr/share/applications/peeg-tool.desktop"
install -Dm644 "$here/apparmor" "$root/usr/share/peeg-browser/apparmor"
install -Dm644 README.md "$root/usr/share/doc/peeg-browser/README.md"
"$bin/peeg-tool" icons "$root/usr/share/icons/hicolor"

mkdir "$root/DEBIAN"
install -m755 "$here/postinst" "$here/prerm" "$root/DEBIAN/"
cat > "$root/DEBIAN/control" <<CONTROL
Package: peeg-browser
Version: $version
Architecture: amd64
Maintainer: EMBoots <180552766+EMBoots@users.noreply.github.com>
Section: web
Priority: optional
Homepage: https://github.com/EMBoots/peeg-browser
Installed-Size: $(du -sk --exclude=DEBIAN "$root" | cut -f1)
Depends: curl, ca-certificates, gpg, xz-utils, zenity, libgtk-3-0t64 | libgtk-3-0, libasound2t64 | libasound2, libdbus-1-3, libx11-xcb1, libxtst6, libxrandr2, libxcomposite1, libxcursor1, libxdamage1, libxi6, libpci3
Provides: www-browser
Description: Lean, Peeg-styled browser built on Firefox
 Real Firefox underneath, with fewer background processes, sleeping tabs, no
 extras, uBlock Origin and Bitwarden, in Peeg's design language.
 .
 The engine is downloaded from Mozilla into your home folder on first start,
 and updates itself from there.
CONTROL

mkdir -p installer/Output
out="installer/Output/peeg-browser_${version}_amd64.deb"
dpkg-deb --root-owner-group -Zxz --build "$root" "$out"
