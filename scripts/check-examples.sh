#!/usr/bin/env bash
# Loads every Luau app in apps/ and examples/ (scripts/profiles.py lists them)
# headlessly with BINARY (default target/release/moonframe), each linked as
# a profile in a throwaway user folder, so nothing in ~/.config is touched;
# then each HOST given, the apps built on the library (examples/host,
# examples/portable) too.
#
#   scripts/check-examples.sh [BINARY] [HOST...]
set -euo pipefail

binary=${1:-target/release/moonframe}
shift || true
user=$(mktemp -d)
trap 'rm -rf "$user"' EXIT

# Windows has only `python`, which ends its lines with CRLF.
python=$(command -v python3 || command -v python)
folders=$("$python" -B scripts/profiles.py | tr -d '\r')
found=0
for folder in $folders; do
    app=$(basename "$folder")
    "$binary" --user "$user" app link "$folder" --yes >/dev/null
    "$binary" --user "$user" --profile "$app" --check | cut -c1-120
    found=$((found + 1))
done
[ "$found" -gt 0 ] || { echo "no apps in apps/ or examples/" >&2; exit 1; }

for host in "$@"; do
    "$host" --user "$user" --check | cut -c1-120
done
