#!/bin/sh
# From the repo root. Never run the scenario in the caller's session.
set -eu
umask 077
src=meridian/river/m08/lock
test -f "$src/lab.py"
if [ "$#" -ne 1 ]; then
    echo "usage: sh $src/run.sh NEW_EVIDENCE_DIR" >&2
    exit 2
fi
case "$1" in
    /*) out=$1 ;;
    *) out=$PWD/$1 ;;
esac
mkdir -m 700 "$out"

lab=$(docker run -d --init --cpus=2 \
    alpine:edge@sha256:2dea97a48e36f00d50cb2bb9dda99384da355affd1e2041e85dcf20321d9cc83 \
    sleep infinity)
cleanup() {
    status=$?
    trap - EXIT HUP INT TERM
    docker cp "$lab:/lab/evidence/." "$out/" || status=1
    docker rm -f "$lab" >/dev/null || status=1
    exit "$status"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

docker exec "$lab" sh -ec '
    mkdir -p /lab/evidence /lab/meridian/river/m08/lock /lab/crates /lab/types
    apk add --no-cache river=0.5.2-r0 weston weston-backend-headless weston-shell-kiosk \
        swaylock foot font-dejavu grim wtype python3 py3-pillow cargo gcc g++ musl-dev
    apk info -v > /lab/evidence/packages.txt
    adduser -D lab
'
docker cp ./Cargo.toml "$lab:/lab/"
docker cp ./types/moonframe.d.luau "$lab:/lab/types/"
for crate in meridian-layout moonframe-core moonframe-desktop; do
    docker cp "./crates/$crate" "$lab:/lab/crates/"
done
for file in Cargo.toml Cargo.lock src studio.py smoke.py river-window-management-v1.xml; do
    docker cp "meridian/river/$file" "$lab:/lab/meridian/river/"
done
for file in coordinator.py lab.py test_lock.py; do
    docker cp "$src/$file" "$lab:/lab/$src/"
done
docker exec "$lab" chown -R lab /lab
docker exec -u lab -w /lab/meridian/river "$lab" sh -ec '
    cd m08/lock
    python3 -B -m unittest -v test_lock
    cd ../..
    CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -j 2 --bin meridian-river
'
docker network disconnect bridge "$lab"
docker exec -u lab -w "/lab/$src" "$lab" env -i PATH=/usr/bin:/bin \
    timeout -k 10 150 python3 -B -u lab.py
