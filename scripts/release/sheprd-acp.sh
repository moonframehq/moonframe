#!/usr/bin/env bash
# Fetches the sheprd-acp a released app ships inside its bundle, so its
# `chat` provider runs agents on a machine without Sheprd, into OUT_DIR, and
# prints its path. It is the one inside a pinned Sheprd release, checked
# against the hash pinned here before anything in it is read: on macOS the
# universal, Developer ID signed and notarized build from the app's update
# archive, on Linux the static musl build for this machine.
#
# Bump RELEASE and both hashes together, to a Sheprd release whose chat
# protocol the `chat` provider speaks (herdr-chat-protocol in Cargo.toml).
# The hashes are those in each asset's published .sha256.
set -euo pipefail
[[ $# == 1 ]] || { echo "usage: sheprd-acp.sh OUT_DIR" >&2; exit 2; }

REPOSITORY=sheprd-labs/sheprd
# Live links require acknowledgment of SetShared before contacting a relay.
RELEASE=20261229.564
MACOS_SHA256=a792c9473a034ef8c92c8133d9766e83578f7efe435f0935660f3a3b82c35af4
LINUX_SHA256=c6cfb4d4006b1c480997645d16e1f70f1fc28bfa44b580c76ebee8c229fbe56c

out=$1
mkdir -p "$out"
out=$(cd "$out" && pwd)
case $(uname -s) in
    Darwin)
        asset=sheprd-$RELEASE-macos-universal.app.tar.gz
        sum=$MACOS_SHA256
        member=Sheprd.app/Contents/MacOS/sheprd-acp
        ;;
    Linux)
        asset=sheprd-acp-$RELEASE-linux-musl.tar.gz
        sum=$LINUX_SHA256
        member=$(uname -m)-unknown-linux-musl/sheprd-acp
        ;;
    *)
        echo "sheprd-acp.sh: no sheprd-acp build for $(uname -s)" >&2
        exit 1
        ;;
esac

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
curl --fail --silent --show-error --location --retry 5 --retry-all-errors \
    --output "$work/$asset" \
    "https://github.com/$REPOSITORY/releases/download/v$RELEASE/$asset"
if command -v sha256sum >/dev/null; then
    actual=$(sha256sum "$work/$asset" | cut -d' ' -f1)
else
    actual=$(shasum -a 256 "$work/$asset" | cut -d' ' -f1)
fi
[[ $actual == "$sum" ]] || { echo "$asset: SHA-256 $actual, pinned $sum" >&2; exit 1; }
tar -xzf "$work/$asset" -C "$work" "$member"
program=$out/sheprd-acp
cp "$work/$member" "$program"
chmod 755 "$program"
echo "$program"
