#!/bin/sh
# Run from the checkout root. Only copy source files into the disposable lab.
set -eu
out=${1:?provide a new evidence directory}
test -f "./crates/meridian-layout/src/lib.rs"
test -f meridian/river/Cargo.lock
mkdir -m 700 "$out"

lab=$(docker run -d --init --name "meridian-m06-$$" \
    alpine:edge@sha256:2dea97a48e36f00d50cb2bb9dda99384da355affd1e2041e85dcf20321d9cc83 \
    sleep infinity)
cleanup() {
    if [ ! -f "$out/packages.txt" ]; then
        docker cp "$lab:/lab/evidence/." "$out/" 2>/dev/null || true
    fi
    docker rm -f "$lab" >/dev/null
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

docker exec "$lab" sh -ec '
    apk add --no-cache river=0.5.2-r0 weston weston-backend-headless weston-shell-kiosk \
        foot font-dejavu grim wtype python3 py3-pillow cargo gcc g++ musl-dev rustfmt rust-clippy \
        wlr-protocols wayland-dev wlr-randr py3-gobject3 gtk+3.0
    adduser -D lab
    mkdir -p /lab/meridian/river /lab/crates /lab/types /lab/evidence
    apk info -v > /lab/evidence/packages.txt
'
docker cp rustfmt.toml "$lab:/lab/"
docker cp "./Cargo.toml" "$lab:/lab/"
docker cp "./crates/meridian-layout" "$lab:/lab/crates/"
docker cp "./types/moonframe.d.luau" "$lab:/lab/types/"
docker cp "./crates/moonframe-core" "$lab:/lab/crates/"
docker cp "./crates/moonframe-desktop" "$lab:/lab/crates/"
for file in Cargo.toml Cargo.lock src apps sleeve.py sleeve_smoke.py river-window-management-v1.xml smoke.py \
    build-pointer.sh pointer.c motion.py test_motion.py client.py studio.py isolation.py; do
    docker cp "meridian/river/$file" "$lab:/lab/meridian/river/"
done
docker exec "$lab" chown -R lab /lab
docker exec -u lab -w /lab/meridian/river \
    -e CARGO_TARGET_DIR=/lab/target-river -e CARGO_BUILD_JOBS=4 \
    -e CARGO_PROFILE_DEV_DEBUG=0 -e CARGO_PROFILE_TEST_DEBUG=0 "$lab" sh -ec '
    echo "2e53b284c06b710e980eeed9d4ad77fbd1eb9ffdebb23ef5b8394933037d7739  river-window-management-v1.xml" | sha256sum -c -
    python3 -B -m unittest test_motion
    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo test --locked
    cargo build --locked
    binary="$CARGO_TARGET_DIR/debug/meridian-river"
    python3 smoke.py "$binary" /lab/evidence/session
    sh build-pointer.sh
    python3 smoke.py "$binary" /lab/evidence/foot foot
    python3 smoke.py "$binary" /lab/evidence/gtk gtk
    python3 smoke.py "$binary" /lab/evidence/isolation isolation
    python3 smoke.py "$binary" /lab/evidence/sleeve sleeve
'
docker cp "$lab:/lab/evidence/." "$out/"
echo "Evidence saved in $out"
