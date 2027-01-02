#!/usr/bin/env bash
# The system libraries GPUI builds against on Ubuntu 24.04 (x86_64 or
# ARM64): X11 and Wayland windows, fonts, and sound. Pass package names
# to install a custom set instead of the default desktop libraries.
set -euo pipefail
# A developer and a CI runner need sudo; root in a container has none.
if [[ $EUID -eq 0 ]]; then sudo=(); else sudo=(sudo); fi
if [[ $# -gt 0 ]]; then
    packages=("$@")
else
    packages=(
        build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev
        libwayland-dev libfreetype6-dev libfontconfig1-dev fonts-dejavu-core libasound2-dev
        libssl-dev unzip
    )
fi
# GitHub's Ubuntu 24.04 runners preinstall third-party repos such as
# packages.microsoft.com, which intermittently return 403 on EC2 runners.
# Restrict apt to official Ubuntu sources in CI without mutating /etc/apt.
apt_opts=()
if [[ -n "${GITHUB_ACTIONS:-}" && -d /etc/apt/sources.list.d ]]; then
    apt_parts="$(mktemp -d)"
    trap 'rm -rf "$apt_parts"' EXIT
    has_ubuntu=false
    shopt -s nullglob
    for src in /etc/apt/sources.list.d/ubuntu*.sources /etc/apt/sources.list.d/ubuntu*.list; do
        ln -s "$src" "$apt_parts/"
        has_ubuntu=true
    done
    shopt -u nullglob
    if [[ $has_ubuntu == true ]] || grep -Eq '^[[:space:]]*deb(-src)?[[:space:]]' /etc/apt/sources.list 2>/dev/null; then
        apt_opts=(-o "Dir::Etc::sourceparts=$apt_parts")
    fi
fi
"${sudo[@]}" apt-get "${apt_opts[@]}" update
# Unattended upgrades can hold the dpkg lock on self-hosted runners.
"${sudo[@]}" apt-get "${apt_opts[@]}" -o DPkg::Lock::Timeout=180 install --no-install-recommends -y "${packages[@]}"
