#!/bin/sh
set -eu
xml=/usr/share/wlr-protocols/unstable/wlr-virtual-pointer-unstable-v1.xml
out=${CARGO_TARGET_DIR:-target}
wayland-scanner client-header "$xml" "$out/pointer.h"
wayland-scanner private-code "$xml" "$out/pointer.c"
gcc -I"$out" -Wall -Werror pointer.c "$out/pointer.c" -lwayland-client -o "$out/pointer"
