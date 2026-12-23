#!/usr/bin/env bash
# Fetches the sheprd-acp a released app ships beside its executable, so its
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
RELEASE=20261220.350
MACOS_SHA256=0e1c1402d385b715e7d65a00c42ae1d2a1ed880db47e5121f38f870fce9f2f6c
LINUX_SHA256=a87dd26f74ffda008e823453dd9cbd9574b1d0018fdeac9dabd8b4201d924161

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
