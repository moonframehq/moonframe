#!/usr/bin/env bash
# Draws the replay in mockups.luau a frame at a time and joins them to a film:
#   film.sh MOONFRAME USER_DIR OUT.mp4    (MOONFRAME built with `capture`)
# FROM=403 draws only from that frame on (a multiple of 13).
set -euo pipefail
bin=$1 user=$2 film=$3
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
last=531 step=13 # 14 frames a message, and a moment on the end

chunk() {
    local from=$1 to=$(($1 + step - 1))
    ((to > last)) && to=$last
    local dir="$work/c$from"
    mkdir -p "$dir"
    sed "s/^local FILM: .*/local FILM = { from = $from, to = $to }/" "$here/mockups.luau" >"$dir/f.luau"
    "$bin" --user "$user" mockup render "$dir/f.luau" --out "$dir/out" --light >"$dir/log" 2>&1 ||
        { tail -5 "$dir/log" >&2; return 1; }
    # Letters in order: a, b, ... z.
    local n=$from png
    for png in "$dir"/out/?.png; do
        mv "$png" "$work/$(printf '%04d' "$n").png"
        n=$((n + 1))
    done
}
export -f chunk
export bin user here work last step
seq "${FROM:-0}" "$step" "$last" | xargs -P 10 -I{} bash -c 'chunk {}'
ffmpeg -v error -y -framerate 20 -start_number "${FROM:-0}" -i "$work/%04d.png" -vf "crop=1920:1360:32:32,format=yuv420p" \
    -c:v libx264 -crf 20 -movflags +faststart "$film"
