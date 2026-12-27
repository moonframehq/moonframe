#!/usr/bin/env bash
# Puts any macOS .app bundle, Moonframe's or an app's, in a compressed disk
# image at DMG beside an Applications shortcut, so installing is dragging one
# onto the other, in a window laid out by assets/macos/dmg: no toolbar, the
# two icons over a background drawn for this app from its name and icon
# (scripts/draw-dmg-background.swift), and its icon on the volume. dmgbuild
# (pinned by hash in requirements.txt there) writes that layout against the
# volume it builds; it needs no Finder or AppleScript, so it runs headless
# on CI. Runs from any folder: the products of apps/ use it too.
set -euo pipefail
[[ $# == 2 ]] || { echo "usage: make-dmg.sh APP DMG" >&2; exit 2; }
[[ $(uname -s) == Darwin ]] || { echo "macOS required" >&2; exit 1; }
app=$1
dmg=$2
[[ -d $app/Contents/MacOS ]] || { echo "not an app bundle: $app" >&2; exit 1; }
[[ ! -e $dmg ]] || { echo "refusing to overwrite $dmg" >&2; exit 1; }
root=$(cd "$(dirname -- "$0")/../.." && pwd)
layout=$root/assets/macos/dmg
icon=$app/Contents/Resources/AppIcon.icns
[[ -f $icon ]] || { echo "the app has no icon: $icon" >&2; exit 1; }
name=$(basename "$app" .app)

work=$(mktemp -d)
trap 'wait; rm -rf -- "$work"' EXIT
# Installed while Swift compiles the drawing: each takes several seconds.
{
    python3 -m venv "$work/venv"
    "$work/venv/bin/python" -m pip install --quiet --disable-pip-version-check --no-cache-dir \
        --require-hashes --no-deps --only-binary :all: -r "$layout/requirements.txt"
} &
tools=$!
swift "$root/scripts/draw-dmg-background.swift" "$name" "$icon" "$work"
tiffutil -cathidpicheck "$work/background.png" "$work/background@2x.png" -out "$work/background.tiff" 2>/dev/null
wait "$tools"
# macOS 15's diskimages-helper / Spotlight can hold the temporary volume busy
# during detach, failing the build now and then on CI runners.
created=false
for attempt in 1 2 3 4 5; do
    rm -f -- "$dmg"
    if "$work/venv/bin/dmgbuild" -s "$layout/settings.py" \
        -D app="$app" -D icon="$icon" -D background="$work/background.tiff" "$name" "$dmg" >/dev/null; then
        created=true
        break
    fi
    echo "dmgbuild failed (attempt $attempt of 5); retrying in 5s" >&2
    sleep 5
done
[[ $created == true ]] || exit 1
hdiutil verify -quiet "$dmg"
echo "$dmg"
