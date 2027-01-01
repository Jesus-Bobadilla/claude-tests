#!/usr/bin/env bash
# Builds dist/Montaje-<version>-x86_64.AppImage with FFmpeg and its libraries inside.
set -euo pipefail
cd "$(dirname "$0")/../.."
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(uname -m)
cargo build --release -p ve-app
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
tool=$work/linuxdeploy
curl -fsSL -o "$tool" "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$arch.AppImage"
chmod +x "$tool"
mkdir -p dist
# Icons of Linux are at most 512 pixels wide.
ffmpeg -v error -y -i assets/montaje.png -vf scale=512:512 "$work/montaje.png"
# The sound and graphics drivers must be the ones of the computer where it runs.
APPIMAGE_EXTRACT_AND_RUN=1 LDAI_OUTPUT="dist/Montaje-$v-$arch.AppImage" "$tool" --appdir "$work/AppDir" \
  --executable target/release/montaje --desktop-file packaging/linux/montaje.desktop --icon-file "$work/montaje.png" \
  --exclude-library 'libasound*' --exclude-library 'libvulkan*' --exclude-library 'libva*' --exclude-library 'libdrm*' --output appimage
ls -lh dist
