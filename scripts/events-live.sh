#!/usr/bin/env bash
# The `events` provider with the real relay, ntfy.sh and GitHub, and made-up
# events (crates/moonframe-events/tests/live.rs). Linux: it runs on a session
# bus, a keyring and folders of its own, never the user's.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo test -p moonframe-events --test live --no-run
home="$(mktemp -d)"
trap 'rm -rf "$home"' EXIT
mkdir -m 700 "$home/run"

CARGO="$(command -v cargo)" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" \
CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" EVENTS_LIVE=1 \
HOME="$home" XDG_RUNTIME_DIR="$home/run" XDG_STATE_HOME="$home/state" \
XDG_DATA_HOME="$home/data" XDG_CONFIG_HOME="$home/config" XDG_CACHE_HOME="$home/cache" \
    dbus-run-session -- bash -c '
        printf test | gnome-keyring-daemon --unlock --components=secrets >/dev/null
        "$CARGO" test -p moonframe-events --test live -- --ignored --nocapture
    '
