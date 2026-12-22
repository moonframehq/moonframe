#!/usr/bin/env bash
# Puts any macOS .app bundle in a compressed disk image at DMG beside an
# Applications shortcut, so installing is dragging one onto the other.
set -euo pipefail
[[ $# == 2 ]] || { echo "usage: make-app-dmg.sh APP DMG" >&2; exit 2; }
[[ $(uname -s) == Darwin ]] || { echo "macOS required" >&2; exit 1; }
app=$1
dmg=$2
[[ -d $app/Contents/MacOS ]] || { echo "not an app bundle: $app" >&2; exit 1; }
[[ ! -e $dmg ]] || { echo "refusing to overwrite $dmg" >&2; exit 1; }

volname=$(basename "$app" .app)
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
# ditto keeps the bundle's signature, symlinks and extended attributes.
ditto "$app" "$stage/$(basename "$app")"
ln -s /Applications "$stage/Applications"
# macOS 15's diskimages-helper / Spotlight can hold the temporary volume busy
# during detach, causing hdiutil create to exit 1 transiently on CI runners.
created=false
for attempt in 1 2 3 4 5; do
    rm -f -- "$dmg"
    if hdiutil create -volname "$volname" -srcfolder "$stage" -fs HFS+ -format UDZO "$dmg" >/dev/null; then
        created=true
        break
    fi
    echo "hdiutil create failed (attempt $attempt of 5); retrying in 5s" >&2
    sleep 5
done
[[ $created == true ]] || exit 1
hdiutil verify -quiet "$dmg"
echo "$dmg"
