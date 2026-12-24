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
for file in Cargo.toml Cargo.lock look looks src studio.py \
    river-window-management-v1.xml river-xkb-bindings-v1.xml; do
    docker cp "meridian/river/$file" "$lab:/lab/meridian/river/"
done
if [ "$profile" = m10 ]; then
    # Freeze the validated catalog and its exact sources together before Cargo
    # embeds apps.json. Never copy checkout directories or follow source links.
    python3 -IB - "$lab" <<'PYTHON'
from contextlib import ExitStack
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile

river = Path("meridian/river")


def stage(source, target):
    # Pin each directory as we descend. Check and copy the same open file.
    flags = os.O_RDONLY | os.O_NOFOLLOW
    with ExitStack() as stack:
        parent = None
        for part in source.parent.parts:
            parent = os.open(part, flags | os.O_DIRECTORY, dir_fd=parent)
            stack.callback(os.close, parent)
        fd = os.open(source.name, flags | os.O_NONBLOCK, dir_fd=parent)
        stack.callback(os.close, fd)
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or not info.st_size:
            raise SystemExit(f"unsafe or empty source: {source}")
        with os.fdopen(fd, "rb", closefd=False) as src, target.open("xb") as dst:
            shutil.copyfileobj(src, dst)


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp) / "m14"
    root.mkdir()
    for name in ("registry.py", "apps.json"):
        stage(river / "m14" / name, root / name)
    sys.path.insert(0, str(root))
    from registry import APPS

    for entry in APPS:
        if entry["kind"] in ("panel", "saved"):
            source = Path("apps") / entry["id"] / "main.luau"
            (root / source.parent).mkdir(parents=True)
            stage(river / source, root / source)
    subprocess.run(["docker", "cp", str(root), sys.argv[1] + ":/lab/meridian/river/"], check=True)
PYTHON
fi
docker exec "$lab" chown -R build /lab
docker exec -e "PROFILE=$profile" -u build -w /lab/meridian/river "$lab" sh -ec '
    echo "2e53b284c06b710e980eeed9d4ad77fbd1eb9ffdebb23ef5b8394933037d7739  river-window-management-v1.xml" | sha256sum -c -
    echo "5ac514a178395f69391857f10f8486369baf9b435663a8cd582994154715fd95  river-xkb-bindings-v1.xml" | sha256sum -c -
    set -- meridian-river
    if [ "$PROFILE" = m10 ]; then
        set -- "$@" meridian-ui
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
    docker cp meridian/river/m16/session "$lab:/lab/m16"
    docker cp meridian/river/m15/keys.py "$lab:/lab/keys.py"
    for module in controls render; do
        docker cp "meridian/river/m12/view/$module.py" "$lab:/lab/$module.py"
    done
    docker cp meridian/river/m12/check_apps.py "$lab:/lab/check_apps.py"
    set -- "$@" home-template.raw
fi
docker exec "$lab" sh "/lab/$src/image/build.sh" "$profile"
for file do
    docker cp "$lab:/lab/out/$file" "$out/$file"
    test -s "$out/$file"
done
echo "Meridian image saved in $out"
