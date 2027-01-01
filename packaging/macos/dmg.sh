#!/usr/bin/env bash
# Builds dist/Montaje-<version>-<arch>.dmg. Needs: brew install ffmpeg pkgconf dylibbundler
# It is signed "ad hoc": enough for the computer that builds it. See docs/COMPILAR.md to sign it for others.
set -euo pipefail
cd "$(dirname "$0")/../.."
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release -p ve-app
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
app=$work/Montaje.app/Contents
mkdir -p "$app/MacOS" "$app/Resources" dist
cp target/release/montaje "$app/MacOS/"
# The libraries of Homebrew are made for the system that installs them.
sed -e "s/@VERSION@/$v/" -e "s/@SYSTEM@/$(sw_vers -productVersion | cut -d. -f1).0/" packaging/macos/Info.plist > "$app/Info.plist"
set=$work/montaje.iconset; mkdir "$set"
for s in 16 32 128 256 512; do
  sips -z $s $s assets/montaje.png --out "$set/icon_${s}x$s.png" >/dev/null
  sips -z $((s*2)) $((s*2)) assets/montaje.png --out "$set/icon_${s}x$s@2x.png" >/dev/null
done
iconutil -c icns "$set" -o "$app/Resources/montaje.icns"
dylibbundler -od -b -x "$app/MacOS/montaje" -d "$app/Frameworks" -p @executable_path/../Frameworks/
codesign --force --deep --sign - "$work/Montaje.app"
ln -s /Applications "$work/Applications"
mkdir "$work/dmg"; mv "$work/Montaje.app" "$work/Applications" "$work/dmg/"
hdiutil create -volname Montaje -srcfolder "$work/dmg" -ov -format UDZO "dist/Montaje-$v-$(uname -m).dmg"
ls -lh dist
