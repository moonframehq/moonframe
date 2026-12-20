#!/bin/sh
# From the repository root. No mounts, session environment or host devices.
set -eu
[ "$#" -eq 1 ] && [ -f meridian/river/m08/recovery/run.sh ] || {
    echo "usage from checkout root: sh meridian/river/m08/recovery/run.sh NEW_EVIDENCE_DIR" >&2
    exit 2
}
case $1 in
    /*) out=$1 ;;
    *) out=$PWD/$1 ;;
esac
mkdir -m 700 "$out"
image=alpine:edge@sha256:2dea97a48e36f00d50cb2bb9dda99384da355affd1e2041e85dcf20321d9cc83
lab=$(docker run -d --init --cpus 2 "$image" sleep infinity)
cleanup() {
    status=$?
    trap - EXIT HUP INT TERM
    docker cp "$lab:/lab/evidence/." "$out/" || status=1
    docker rm -f "$lab" >/dev/null || status=1
    echo "Recovery evidence in $out"
    exit "$status"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

docker exec "$lab" sh -ec '
    mkdir -p /lab/evidence /lab/crates /lab/types /lab/meridian/river/m08/recovery
    apk add --no-cache river=0.5.2-r0 weston weston-backend-headless weston-shell-kiosk \
        foot font-dejavu grim wtype python3 py3-pillow cargo gcc g++ musl-dev \
        wlr-protocols wayland-dev
    apk info -v > /lab/evidence/packages.txt
    adduser -D lab
'
for file in Cargo.toml crates/meridian-layout crates/moonframe-core crates/moonframe-desktop \
    types/moonframe.d.luau; do
    docker cp "$file" "$lab:/lab/$file"
done
for file in Cargo.toml Cargo.lock src river-window-management-v1.xml studio.py smoke.py \
    pointer.c build-pointer.sh m08/recovery/supervisor.py m08/recovery/scenario.py \
    m08/recovery/test_supervisor.py; do
    docker cp "meridian/river/$file" "$lab:/lab/meridian/river/$file"
done
docker exec "$lab" chown -R lab /lab
docker exec -u lab -w /lab/meridian/river -e CARGO_TARGET_DIR=/lab/target \
    -e CARGO_BUILD_JOBS=2 -e CARGO_PROFILE_DEV_DEBUG=0 "$lab" sh -ec '
    echo "2e53b284c06b710e980eeed9d4ad77fbd1eb9ffdebb23ef5b8394933037d7739  river-window-management-v1.xml" | sha256sum -c -
    cargo build --locked --bin meridian-river
    sh build-pointer.sh
'
docker network disconnect bridge "$lab"
docker exec -u lab -w /lab/meridian/river/m08/recovery "$lab" sh -ec '
    report() {
        log=$1
        shift
        status=0
        "$@" > "/lab/evidence/$log" 2>&1 || status=$?
        cat "/lab/evidence/$log"
        return "$status"
    }
    report tests.log python3 -B -m unittest -v test_supervisor
    report session.log python3 -B -u scenario.py /lab/target/debug/meridian-river /lab/evidence
'
