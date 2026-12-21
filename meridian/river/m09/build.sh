#!/bin/sh
# Build a disposable ARM64 guest without sharing any host paths with Docker.
set -eu
src=meridian/river/m09
profile=m09
if [ "${1:-}" = --desktop ]; then
    profile=m10
    shift
fi
if [ "$#" -ne 1 ] || [ -z "$1" ] || ! test -f "$src/build.sh"; then
    echo "usage from checkout root: sh $src/build.sh [--desktop] NEW_IMAGE_DIR" >&2
    exit 2
fi
case $1 in
    /*) out=$1 ;;
    *) out=$PWD/$1 ;;
esac
umask 077
mkdir "$out"
lab=$(docker run -d --init --platform linux/arm64 --cpus=4 \
    alpine:edge@sha256:2dea97a48e36f00d50cb2bb9dda99384da355affd1e2041e85dcf20321d9cc83 \
    sleep 1800)
cleanup() {
    docker rm -f "$lab" >/dev/null
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

docker exec "$lab" sh -ec '
    apk add --no-cache cargo gcc g++ musl-dev binutils
    adduser -D build
    mkdir -p /lab/meridian/river/m09 /lab/crates /lab/types /lab/out
'
for file in Cargo.toml crates/meridian-layout crates/moonframe-core crates/moonframe-desktop \
    types/moonframe.d.luau; do
    docker cp "$file" "$lab:/lab/$file"
done
for file in Cargo.toml Cargo.lock src studio.py river-window-management-v1.xml; do
    docker cp "meridian/river/$file" "$lab:/lab/meridian/river/"
done
docker exec "$lab" chown -R build /lab
docker exec -e "PROFILE=$profile" -u build -w /lab/meridian/river "$lab" sh -ec '
    echo "2e53b284c06b710e980eeed9d4ad77fbd1eb9ffdebb23ef5b8394933037d7739  river-window-management-v1.xml" | sha256sum -c -
    set -- meridian-river
    if [ "$PROFILE" = m10 ]; then
        set -- "$@" meridian-tasks meridian-ui
    fi
    for bin do
        CARGO_PROFILE_RELEASE_OPT_LEVEL=1 cargo build -j 4 --release --locked --bin "$bin"
        strip -o "/lab/$bin" "target/release/$bin"
    done
'
for file in image/build.sh boot/init session/session.py; do
    docker exec "$lab" mkdir -p "/lab/$src/${file%/*}"
    docker cp "$src/$file" "$lab:/lab/$src/$file"
done
set -- Image initramfs.gz packages.txt modules.txt
if [ "$profile" = m10 ]; then
    docker exec "$lab" mkdir -p /lab/meridian/river/m10
    for file in home.sh apps/apps.py shell/shell.py session/session.py; do
        docker cp "meridian/river/m10/$file" "$lab:/lab/meridian/river/m10/${file##*/}"
    done
    docker cp meridian/river/apps/tasks/main.luau "$lab:/lab/tasks.luau"
    docker cp meridian/river/m11/view/tasks.py "$lab:/lab/tasks.py"
    docker cp meridian/river/m12/view/render.py "$lab:/lab/render.py"
    docker cp meridian/river/m12/check_apps.py "$lab:/lab/check_apps.py"
    for app in convert tally; do
        docker cp "meridian/river/apps/$app/main.luau" "$lab:/lab/$app.luau"
    done
    set -- "$@" home-template.raw
fi
docker exec "$lab" sh "/lab/$src/image/build.sh" "$profile"
for file do
    docker cp "$lab:/lab/out/$file" "$out/$file"
    test -s "$out/$file"
done
echo "Meridian image saved in $out"
