#!/bin/sh
# Builds the .dmg for macOS, for Apple and Intel processors. Run on a Mac, after
#   cargo build --release --target aarch64-apple-darwin
#   cargo build --release --target x86_64-apple-darwin
#
#   installer/macos/build-dmg.sh          → installer/Output/PeegBrowser-<version>.dmg
#
# The disk image holds "Install Peeg Browser.app": the launcher and Peeg Tool. Opening it downloads
# Firefox from Mozilla and builds Peeg Browser.app from it (see src/os/macos.rs).
set -eu
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
app="$root/Install Peeg Browser.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

both() { lipo -create "target/aarch64-apple-darwin/release/$1" "target/x86_64-apple-darwin/release/$1" -output "$app/Contents/MacOS/$2"; }
both peeg "Peeg Browser"
both peeg-tool peeg-tool
# Not signed by an Apple-registered developer ("-"): the signature only shows the files are undamaged.
codesign --force --sign - --identifier io.github.emboots.peeg-browser.launcher "$app/Contents/MacOS/Peeg Browser"
codesign --force --sign - --identifier io.github.emboots.peeg-browser.tool "$app/Contents/MacOS/peeg-tool"
# What the installer runs is the launcher too; its signature covers this app, so it's a separate copy.
cp "$app/Contents/MacOS/Peeg Browser" "$app/Contents/MacOS/install"
"$app/Contents/MacOS/peeg-tool" icns "$app/Contents/Resources/peeg.icns"
sed "s/@VERSION@/$version/" installer/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"

mkdir -p installer/Output
out="installer/Output/PeegBrowser-$version.dmg"
rm -f "$out"
# (Busy test machines sometimes need a second try.)
for try in 1 2 3; do
    hdiutil create -quiet -volname "Peeg Browser" -srcfolder "$root" -fs HFS+ -format UDZO "$out" && break
    [ $try -lt 3 ] && sleep 5
done
ls -l "$out"
