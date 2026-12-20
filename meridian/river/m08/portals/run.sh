#!/bin/sh
# Run from the checkout root. Only the disposable container runs portal code.
set -eu
umask 077
src=meridian/river/m08/portals
test "$#" = 1 && test -f "$src/session.py" || {
    echo "usage from checkout root: sh $src/run.sh NEW_EVIDENCE_DIR" >&2
    exit 2
}
case $1 in
    /*) out=$1 ;;
    *) out=$PWD/$1 ;;
esac
mkdir "$out"
lab=$(docker run -d --init --cpus=2 \
    alpine:edge@sha256:2dea97a48e36f00d50cb2bb9dda99384da355affd1e2041e85dcf20321d9cc83 \
    sleep infinity)
cleanup() {
    status=$?
    trap - EXIT HUP INT TERM
    docker cp "$lab:/lab/evidence/." "$out/" || status=1
    docker rm -f "$lab" >/dev/null || status=1
    echo "Portal evidence in $out"
    exit "$status"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

docker exec "$lab" sh -ec '
    mkdir -p /lab/evidence /lab/meridian/river /lab/crates /lab/types /lab/portals
    apk add --no-cache river=0.5.2-r0 weston weston-backend-headless weston-shell-kiosk \
        foot font-dejavu grim wtype wlr-protocols wayland-dev python3 py3-gobject3 py3-pillow cargo gcc g++ musl-dev \
        dbus dconf gsettings-desktop-schemas xdg-desktop-portal xdg-desktop-portal-gtk
    apk info -v > /lab/evidence/packages.txt
    if [ ! -s /etc/machine-id ]; then
        tr -d - < /proc/sys/kernel/random/uuid > /etc/machine-id
    fi
    adduser -D lab
'
docker cp ./Cargo.toml "$lab:/lab/"
docker cp types/moonframe.d.luau "$lab:/lab/types/"
for crate in meridian-layout moonframe-core moonframe-desktop; do
    docker exec "$lab" mkdir "/lab/crates/$crate"
    for item in Cargo.toml src benches build.rs README.md; do
        if test -e "crates/$crate/$item"; then
            docker cp "crates/$crate/$item" "$lab:/lab/crates/$crate/"
        fi
    done
done
for item in Cargo.toml Cargo.lock src river-window-management-v1.xml studio.py build-pointer.sh pointer.c; do
    docker cp "meridian/river/$item" "$lab:/lab/meridian/river/"
done
for file in session.py client.py test_client.py; do
    docker cp "$src/$file" "$lab:/lab/portals/"
done
docker exec "$lab" chown -R lab /lab
docker exec -u lab -w /lab/portals "$lab" sh -ec '
    python3 -B -m unittest -v test_client
    CARGO_PROFILE_DEV_DEBUG=0 cargo build -j 2 --locked \
        --manifest-path ../meridian/river/Cargo.toml --bin meridian-river
    cd ../meridian/river
    sh build-pointer.sh
'
docker network disconnect bridge "$lab"
docker exec -u lab -w /lab/portals "$lab" env -i PATH=/usr/bin:/bin HOME=/home/lab \
    LANG=C.UTF-8 timeout -k 5 150 python3 -Bu session.py
