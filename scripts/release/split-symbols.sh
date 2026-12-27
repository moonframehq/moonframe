#!/usr/bin/env bash
# Splits the symbols off BINARY, a release build for TARGET, into OUT_DIR, so
# what ships is smaller and crash reports can still be read
# (scripts/release/symbolicate.py): NAME-TARGET.dSYM on macOS,
# NAME-TARGET.debug on Linux, and on Windows, where an executable carries no
# symbols, the linker's NAME-TARGET.pdb. The executable to package is a copy,
# stripped/NAME beside BINARY: cargo reuses BINARY for the next build, whose
# symbols must still be there to split off.
set -euo pipefail
[[ $# == 3 ]] || { echo "usage: split-symbols.sh BINARY TARGET OUT_DIR" >&2; exit 2; }
binary=$1
target=$2
out=$3
[[ -f $binary ]] || { echo "no executable: $binary" >&2; exit 1; }
name=$(basename "$binary" .exe)
stripped=$(dirname "$binary")/stripped/$(basename "$binary")
symbols=$out/$name-$target
mkdir -p "$out" "$(dirname "$stripped")"

case $target in
*-apple-*)
    dsymutil "$binary" -o "$symbols.dSYM"
    strip -o "$stripped" "$binary"
    symbols=$symbols.dSYM
    ;;
*-windows-*)
    # The linker names it after the crate, with underscores.
    cp "$(dirname "$binary")/${name//-/_}.pdb" "$symbols.pdb"
    cp "$binary" "$stripped"
    symbols=$symbols.pdb
    ;;
*)
    objcopy --only-keep-debug "$binary" "$symbols.debug"
    strip -o "$stripped" "$binary"
    symbols=$symbols.debug
    ;;
esac
echo "$symbols"
