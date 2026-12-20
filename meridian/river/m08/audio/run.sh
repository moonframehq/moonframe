#!/bin/sh
# Only the package installation needs a network. No mounts or devices.
set -eu
test "$#" = 1 || { echo "usage: sh $0 NEW_EVIDENCE_DIR" >&2; exit 2; }
out=${1:?provide a new evidence directory}
case "$out" in /*) ;; *) out=./$out ;; esac
here=meridian/river/m08/audio
player=meridian/river/src/bin/sleeve/player.rs
test -f "$player"
mkdir -m 700 "$out"
lab=$(docker run -d --rm --init --cpus=2 \
    alpine:edge@sha256:2dea97a48e36f00d50cb2bb9dda99384da355affd1e2041e85dcf20321d9cc83 \
    sleep 600)
cleanup() {
    status=$?
    trap - EXIT
    docker cp "$lab:/lab/evidence/." "$out/" || status=1
    docker rm -f "$lab" >/dev/null || status=1
    exit "$status"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
docker exec "$lab" sh -ec '
    mkdir -p /lab/evidence
    timeout -k 5 240 apk add --no-cache pipewire pipewire-tools wireplumber dbus python3 rust gcc musl-dev
    apk info -v > /lab/evidence/packages.txt
    adduser -D lab
    chown -R lab /lab
'
docker network disconnect bridge "$lab"
for file in "$player" "$here/route.py" "$here/scenario.py" "$here/test_route.py"; do
    docker cp "$file" "$lab:/lab/"
done
docker exec -u lab -w /lab "$lab" env -i PATH=/usr/bin:/bin HOME=/home/lab \
    XDG_RUNTIME_DIR=/lab/runtime PIPEWIRE_RUNTIME_DIR=/lab/runtime \
    timeout -k 3 90 sh -ec '
    umask 077
    mkdir runtime
    test ! -e /dev/snd
    # Build the existing pure M07 recording function without a second Cargo workspace.
    sed -n "/^const RATE:/p; /^const FRAMES:/p; /^fn recording()/,/^}/p" player.rs > fixture.rs
    echo "fn main() { std::fs::write(\"tidal.wav\", recording()).unwrap(); }" >> fixture.rs
    rustc -C codegen-units=1 fixture.rs
    ./fixture
    python3 -B -m unittest -v test_route
    dbus-run-session -- python3 -B -u scenario.py
'
echo "Verified Meridian audio. Saving evidence in $out"
