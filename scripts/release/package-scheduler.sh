#!/usr/bin/env bash
# Puts the scheduler BINARY, stripped, in OUT_DIR as
# moonframe-schedulerd-VERSION-TARGET, the name the app downloads it by
# (crates/moonframe-chat/src/scheduler/elsewhere/program.rs), and checks that
# it runs and is what it says.
set -euo pipefail
[[ $# == 3 ]] || { echo "usage: package-scheduler.sh TARGET BINARY OUT_DIR" >&2; exit 2; }
target=$1
binary=$2
out=$3
version=$(scripts/release/version.sh)
packaged="$out/moonframe-schedulerd-$version-$target"
mkdir -p "$out"
cp "$binary" "$packaged"
chmod 755 "$packaged"
strip "$packaged"
case $target in
*-apple-darwin)
    # Stripping breaks the linker's signature, and Apple silicon runs nothing
    # unsigned. It is copied over SSH, which Gatekeeper takes no part in.
    codesign --force --sign - "$packaged"
    ;;
*-linux-musl)
    # Nothing of the system it lands on may be needed.
    if readelf --program-headers "$packaged" | grep -q INTERP; then
        echo "$packaged is not static" >&2
        exit 1
    fi
    ;;
esac
[[ "$("$packaged" --version)" == "$version" ]] || { echo "$packaged is not $version" >&2; exit 1; }
echo "$packaged"
