#!/usr/bin/env bash
# Build only test instrumentation. Supply a Linux Simple bundle or prebuilt binaries.
set -euo pipefail
: "${PAINT_DIR:?set PAINT_DIR to a short private temporary directory}"
gui=
case "${1-}" in
  bundle)
    prefix=$(realpath "${2:?supply the Simple bundle directory}")
    executable=$prefix/bin/moonframe-simple
    helper=$prefix/share/moonframe-simple/sheprd-acp
    shift 2
    set -- simple --bundle "$@"
    ;;
  simple) gui=moonframe; executable=${MOONFRAME_BIN:-$MF/target/debug/moonframe} ;;
  sheprd) gui=sheprd; executable=${SHEPRD_BIN:-$S/target/debug/sheprd} ;;
  *) echo 'Usage: run.sh simple|sheprd|bundle DIR [--transport sse|websocket] [--pairs 1..5]' >&2; exit 2 ;;
esac
test -d "$PAINT_DIR" && test -O "$PAINT_DIR" || exit 2
export PAINT_DIR=$(realpath "$PAINT_DIR")
if [[ -n $gui ]]; then
    prefix=$(realpath "${MF:?set MF to the Moonframe checkout}")
    test -f "$prefix/apps/simple/moonframe.toml"
    helper=${ACP_BIN:-$S/target/debug/sheprd-acp}
fi
test -x "$executable"
test -x "$helper"
umask 077
here=$(cd "$(dirname "$0")" && pwd)
run=$(mktemp -d "$PAINT_DIR/r.XXXX")
cp -- "$here"/{bench.py,fixture.py,responses.py,frames.py,session.py,prepare.sh,display.c,isolate.c,present.c} "$run"
if [[ -n $gui ]]; then
    mkdir "$run/bin"
    cp -- "$executable" "$run/bin/$gui"
    cp -- "$helper" "$run/bin/sheprd-acp"
    executable="$run/bin/$gui"
    helper="$run/bin/sheprd-acp"
    trap 'rm -- "$executable" "$helper"' EXIT
fi
cd "$run"
sha256sum "$executable" "$helper" > binaries.sha256
bash prepare.sh
python3 -B -u bench.py "$@" --mf "$prefix" --bin "$(dirname "$executable")" --helper "$helper" --out "$run/evidence"
