#!/usr/bin/env bash
# What is needed to build on Debian or Ubuntu. With --tests, also software Vulkan.
set -euo pipefail
pk=(build-essential pkg-config clang libclang-dev libasound2-dev libxkbcommon-dev libwayland-dev
    libavcodec-dev libavformat-dev libavutil-dev libswscale-dev libswresample-dev libavfilter-dev libavdevice-dev ffmpeg)
[[ "${1:-}" == "--tests" ]] && pk+=(mesa-vulkan-drivers libxkbcommon-x11-0)
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "${pk[@]}"
