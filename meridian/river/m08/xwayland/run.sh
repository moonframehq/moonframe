#!/bin/sh
# From the checkout root. Nothing is mounted into this container.
set -eu
umask 077
if [ "$#" -ne 1 ] || [ -z "$1" ]; then
    echo "usage: sh meridian/river/m08/xwayland/run.sh NEW_EVIDENCE_DIR" >&2
    exit 2
fi
src=meridian/river
suite=m08/xwayland
test -f "$src/$suite/scenario.py"
case $1 in
    /*) out=$1 ;;
    *) out=$PWD/$1 ;;
esac
mkdir -m 700 "$out"

lab=$(docker run -d --init --cpus 2 --network bridge \
    alpine:edge@sha256:2dea97a48e36f00d50cb2bb9dda99384da355affd1e2041e85dcf20321d9cc83 \
    sleep infinity)
cleanup() {
    if [ "$copied" = no ]; then
        docker cp "$lab:/lab/evidence/." "$out/" 2>/dev/null || true
    fi
    docker rm -f "$lab" >/dev/null
}
copied=no
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

docker exec "$lab" sh -ec '
    apk add --no-cache river=0.5.2-r0 weston weston-backend-headless weston-shell-kiosk \
        xwayland libx11 gtk+3.0 py3-gobject3 python3 py3-pillow foot font-dejavu \
        grim libxkbcommon-dev cargo gcc g++ musl-dev wlr-protocols wayland-dev
    test -x /usr/bin/Xwayland
    adduser -D lab
    mkdir -p /lab/meridian/river/m08/xwayland /lab/crates /lab/types /lab/evidence /lab/bin
    mkdir -p /tmp/.X11-unix
    chmod 1777 /tmp/.X11-unix
    apk info -v | sort > /lab/evidence/packages.txt
    uname -m > /lab/evidence/architecture.txt
'
docker cp ./Cargo.toml "$lab:/lab/"
docker cp ./types/moonframe.d.luau "$lab:/lab/types/"
for crate in meridian-layout moonframe-core moonframe-desktop; do
    docker cp "./crates/$crate" "$lab:/lab/crates/"
done
for file in Cargo.toml Cargo.lock src studio.py river-window-management-v1.xml \
        build-pointer.sh pointer.c smoke.py "$suite/scenario.py" "$suite/notes.py" \
        "$suite/test_scenario.py" "$suite/keyboard.c" "$suite/keyboard.xml"; do
    docker cp "$src/$file" "$lab:/lab/$src/$file"
done
docker cp "$src/$suite/server.sh" "$lab:/lab/bin/Xwayland"
docker exec "$lab" sh -ec '
    chmod 755 /lab/bin/Xwayland
    chown -R lab /lab
'
guest() {
    docker exec -u lab -w "/lab/$src" -e CARGO_TARGET_DIR=/lab/target \
        -e CARGO_BUILD_JOBS=2 -e CARGO_PROFILE_DEV_DEBUG=0 "$lab" "$@"
}
guest sh -ec '
    python3 -B -m unittest -v m08.xwayland.test_scenario
    mkdir -p "$CARGO_TARGET_DIR"
    cd m08/xwayland
    wayland-scanner client-header keyboard.xml "$CARGO_TARGET_DIR/keyboard.h"
    wayland-scanner private-code keyboard.xml "$CARGO_TARGET_DIR/keyboard-protocol.c"
    gcc -Wall -Werror -I"$CARGO_TARGET_DIR" keyboard.c "$CARGO_TARGET_DIR/keyboard-protocol.c" \
        -lwayland-client -lxkbcommon -o "$CARGO_TARGET_DIR/keyboard"
    cd ../..
    cargo build --locked --bin meridian-river
    sh build-pointer.sh
'
# Keep even the abstract X11 socket in a private network namespace.
docker network disconnect bridge "$lab"
guest sh -ec '
    python3 -B -u -m m08.xwayland.scenario > /lab/evidence/session.log 2>&1 || {
        cat /lab/evidence/session.log
        tail -n 30 /lab/evidence/river.log /lab/evidence/notes.log 2>/dev/null || true
        exit 1
    }
    cat /lab/evidence/session.log
'
docker cp "$lab:/lab/evidence/." "$out/"
copied=yes
echo "Evidence saved in $out"
