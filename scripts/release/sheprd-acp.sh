#!/usr/bin/env bash
# Fetches the sheprd-acp a released app ships inside its bundle, so its
# `chat` provider runs agents on a machine without Sheprd, into OUT_DIR, and
# prints its path. It is the one inside a pinned Sheprd release, checked
# against the hash pinned here before anything in it is read: on macOS the
# universal, Developer ID signed and notarized build from the app's update
# archive, on Linux the static musl build, on Windows the x64 ZIP.
#
# Bump RELEASE and the hashes together, to a Sheprd release whose chat
# protocol the `chat` provider speaks (herdr-chat-protocol in Cargo.toml).
# The hashes are those in each asset's published .sha256.
set -euo pipefail
[[ $# == 1 ]] || { echo "usage: sheprd-acp.sh OUT_DIR" >&2; exit 2; }

REPOSITORY=sheprd-labs/sheprd
# Live links require acknowledgment of SetShared before contacting a relay.
RELEASE=20261229.564
MACOS_SHA256=a792c9473a034ef8c92c8133d9766e83578f7efe435f0935660f3a3b82c35af4
LINUX_SHA256=c6cfb4d4006b1c480997645d16e1f70f1fc28bfa44b580c76ebee8c229fbe56c
WINDOWS_SHA256=ecb6b0ad78403f68665661061677495487ec0ee5f9c8f50dd1dc4eb7dca892fe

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
    MINGW* | MSYS* | CYGWIN*)
        [[ $(uname -m) == x86_64 ]] || { echo "only Windows x64 is pinned" >&2; exit 1; }
        asset=Sheprd-$RELEASE-x86_64-pc-windows-msvc.zip
        sum=$WINDOWS_SHA256
        member=${asset%.zip}/sheprd-acp.exe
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
if [[ $asset == *.zip ]]; then
    # Git Bash has Python, but tar need not understand ZIP. Extract just
    # the pinned member, never other executables or paths from the archive.
    "$(command -v python3 || command -v python)" -c \
        'import sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as archive:
    archive.extract(sys.argv[2], sys.argv[3])' "$work/$asset" "$member" "$work"
else
    tar -xzf "$work/$asset" -C "$work" "$member"
fi
program=$out/$(basename "$member")
cp "$work/$member" "$program"
chmod 755 "$program"
echo "$program"
