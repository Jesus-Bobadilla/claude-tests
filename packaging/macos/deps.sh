#!/usr/bin/env bash
# What is needed to build on macOS. Xcode command line tools must be there already (xcode-select --install).
set -euo pipefail
brew list ffmpeg >/dev/null 2>&1 || brew install ffmpeg
brew list pkgconf >/dev/null 2>&1 || brew install pkgconf
