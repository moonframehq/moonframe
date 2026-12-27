#!/usr/bin/env bash
# Prints the export that has the media engine build with a Homebrew FFmpeg
# its bindings can read (7, 6 or 5: they import avfft.h, which 8 removed).
# Nothing when PKG_CONFIG_PATH is set or there is none. For `eval`.
set -euo pipefail
[ -z "${PKG_CONFIG_PATH:-}" ] || exit 0
for root in /opt/homebrew /usr/local; do
    for version in 7 6 5; do
        folder="$root/opt/ffmpeg@$version/lib/pkgconfig"
        if [ -f "$folder/libavcodec.pc" ]; then
            printf 'export PKG_CONFIG_PATH=%q\n' "$folder"
            exit 0
        fi
    done
done
