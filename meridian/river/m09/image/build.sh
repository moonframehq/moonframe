#!/bin/sh
# Run inside the disposable Alpine edge aarch64 builder.
set -eu
umask 022
export LC_ALL=C

lab=/lab
m09=$lab/meridian/river/m09
profile=${1:-m09}
m10=$lab/meridian/river/m10
out=$lab/out
guest=/guest

fail() {
    echo "image: $*" >&2
    exit 1
}

[ -e /.dockerenv ] && [ "$(id -u)" = 0 ] && [ "$(apk --print-arch)" = aarch64 ] ||
    fail "requires root in an Alpine aarch64 container"
for file in "$lab/meridian-river" "$m09/boot/init" "$m09/session/session.py"; do
    [ -s "$file" ] || fail "missing or empty $file"
done

apk add --no-cache cpio gzip kmod python3
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
kernel=$work/kernel
mkdir "$guest" || fail "need a fresh /guest"
trap 'rm -rf "$work" "$guest"' EXIT

# Use the builder's trust anchors and edge repositories, never its installed DB.
for root in "$guest" "$kernel"; do
    mkdir -p "$root/etc/apk"
    cp -R /etc/apk/keys /etc/apk/repositories "$root/etc/apk/"
done
apk -p "$guest" --initdb --no-cache add \
    alpine-baselayout busybox eudev kmod seatd su-exec util-linux \
    font-dejavu foot libgcc python3 river=0.5.2-r0 xkeyboard-config

mkdir -p "$guest/opt/meridian" "$guest/proc" "$guest/sys" "$guest/run" "$guest/tmp"
chmod 1777 "$guest/tmp"
cp "$lab/meridian-river" "$guest/usr/bin/meridian-river"
cp "$m09/boot/init" "$guest/init"
cp "$m09/session/session.py" "$guest/opt/meridian/session.py"
chmod 755 "$guest/init" "$guest/usr/bin/meridian-river"
chmod 644 "$guest/opt/meridian/session.py"
chroot "$guest" /bin/busybox addgroup -g 1000 meridian
chroot "$guest" /bin/busybox adduser -D -u 1000 -G meridian -s /bin/sh meridian
awk -F: '$1 == "meridian" && $2 ~ /^[!*]/ { locked = 1 } END { exit !locked }' \
    "$guest/etc/shadow" || fail "meridian password is not locked"

if [ "$profile" = m10 ]; then
    apk add --no-cache e2fsprogs
    apk -p "$guest" --no-cache add gtk+3.0 py3-cairo py3-gobject3 adwaita-icon-theme \
        font-inter
    dest=$guest/opt/meridian
    mv "$dest/session.py" "$dest/base_session.py"
    for file in session.py shell.py apps.py home.sh; do
        install -m 0644 "$m10/$file" "$dest/$file"
    done
    install -m 0755 "$lab/meridian-ui" "$guest/usr/bin/meridian-ui"
    for module in controls keys render; do
        install -m 0644 "$lab/$module.py" "$dest/$module.py"
    done
    m14=$lab/meridian/river/m14
    [ -d "$m14" ] && [ ! -L "$m14" ] || fail "invalid $m14"
    for file in registry.py apps.json; do
        [ -f "$m14/$file" ] && [ ! -L "$m14/$file" ] && [ -s "$m14/$file" ] ||
            fail "invalid $m14/$file"
        install -m 0644 "$m14/$file" "$dest/$file"
    done
    # Load the installed catalog in isolation. Only validated IDs can be
    # directory names. An invalid catalog must abort even before app checks.
    python3 -IB - "$m14" "$dest" <<'PYTHON'
from pathlib import Path
import shutil
import sys

root, dest = map(Path, sys.argv[1:])
sys.path.insert(0, str(dest))
from registry import APPS

for entry in APPS:
    if entry["kind"] in ("panel", "saved"):
        relative = Path("apps") / entry["id"] / "main.luau"
        source = root / relative
        if source.resolve(strict=True) != source or not source.is_file() or not source.stat().st_size:
            raise SystemExit(f"unsafe or empty source: {source}")
        target = dest / relative
        target.parent.mkdir(parents=True)
        shutil.copyfile(source, target)
        target.chmod(0o644)
PYTHON
    install -m 0644 "$lab/m16/session.py" "$dest/looks_session.py"
    for file in desktop.json foot.ini shellrc; do
        install -m 0644 "$lab/m16/$file" "$dest/$file"
    done
    cp -R "$lab/meridian/river/looks" "$dest/looks"
    chmod -R u=rwX,go=rX "$dest/looks"
    # Run against an empty throwaway home, before creating the real disk.
    mv "$guest/home/meridian" "$work/empty-home"
    mkdir -m 0700 "$guest/home/meridian"
    chown 1000:1000 "$guest/home/meridian"
    touch "$guest/run/meridian-build-check"
    timeout 30 chroot "$guest" /sbin/su-exec meridian /usr/bin/python3 -IB - < "$lab/check_apps.py"
    unlink "$guest/run/meridian-build-check"
    mv "$guest/home/meridian" "$work/test-home"
    mv "$work/empty-home" "$guest/home/meridian"
    # Create only a new, blank template inside Docker. Never format a user's disk.
    truncate -s 64M "$work/home.raw"
    mkfs.ext4 -q -L MeridianHome -E lazy_itable_init=0,lazy_journal_init=0 "$work/home.raw"
    mv "$work/home.raw" "$out/home-template.raw"
fi

# Keep kernel packaging hooks (including mkinitfs) out of the direct-boot guest.
apk -p "$kernel" --initdb --no-cache --no-scripts add linux-virt
apk -p "$guest" info -v > "$work/packages"
apk -p "$kernel" info -v > "$work/kernel-packages"
grep '^linux-virt-' "$work/kernel-packages" >> "$work/packages"
sort "$work/packages" > "$work/packages.txt"

image=$kernel/boot/vmlinuz-virt
# Alpine ARM64 also ships EFI zboot kernels. QEMU direct boot needs
# the payload, not the surrounding PE executable.
python3 - "$image" "$work/Image" <<'PYTHON'
import gzip
from pathlib import Path
import struct
import sys

data = Path(sys.argv[1]).read_bytes()
if data[4:8] == b"zimg":
    start, size = struct.unpack_from("<II", data, 8)
    if data[24:28] != b"gzip" or start + size > len(data):
        raise SystemExit("unsupported EFI zboot payload")
    data = data[start:start + size]
if data.startswith(bytes.fromhex("1f8b")):
    data = gzip.decompress(data)
if data[56:60] != b"ARMd":
    raise SystemExit("unexpected linux-virt image format")
Path(sys.argv[2]).write_bytes(data)
PYTHON

set -- "$kernel"/lib/modules/*-virt
[ "$#" = 1 ] && [ -d "$1" ] || fail "expected one linux-virt module tree"
release=${1##*/}
tree=/lib/modules/$release
config=$kernel/boot/config-$release
for option in DEVTMPFS SERIAL_AMBA_PL011_CONSOLE; do
    grep -qx "CONFIG_$option=y" "$config" || fail "$option must be built in"
done

# Resolve against the packaged release, never the Docker host's uname -r.
# The packaged absolute symlink targets /boot in the guest. depmod
# runs in the builder and only needs the modules in this temporary tree.
if [ -L "$kernel$tree/vmlinuz" ]; then
    unlink "$kernel$tree/vmlinuz"
fi
depmod -b "$kernel" "$release"
set -- virtio_gpu virtio_pci virtio_input evdev virtio_mmio
if [ "$profile" = m10 ]; then
    set -- "$@" virtio_blk ext4
fi
if grep -q '^CONFIG_HW_RANDOM_VIRTIO=[my]$' "$config"; then
    set -- "$@" virtio_rng
fi
for driver do
    modprobe -d "$kernel" -S "$release" --show-depends "$driver" >> "$work/deps"
done
mkdir -p "$guest$tree"
cp "$kernel$tree/modules.builtin" "$kernel$tree/modules.builtin.modinfo" "$guest$tree/"
awk '$1 == "insmod" { print $2 }' "$work/deps" > "$work/paths"
while IFS= read -r path; do
    case "$path" in
        "$kernel$tree"/*) relative=${path#"$kernel"} ;;
        *) fail "unexpected module path $path" ;;
    esac
    mkdir -p "$guest${relative%/*}"
    cp "$path" "$guest$relative"
done < "$work/paths"
cp "$kernel$tree/modules.order" "$guest$tree/"
depmod -b "$guest" "$release"
{
    echo "kernel $release"
    echo "built-in devtmpfs PL011 console=ttyAMA0,115200"
    for driver do
        echo "modprobe $driver"
        modprobe -d "$guest" -S "$release" --show-depends "$driver" > "$work/resolved"
        sed 's|^insmod /guest/|insmod /|' "$work/resolved"
    done
    chroot "$guest" /bin/sh -ec '
        export PATH=/usr/sbin:/usr/bin:/sbin:/bin
        for tool in modprobe udevd udevadm seatd su-exec python3 river foot meridian-river; do
            command -v "$tool"
        done
    '
} > "$work/modules.txt"

# The kernel opens /dev/console before /init can mount devtmpfs. Write these
# newc records directly so the builder never needs mknod or a mounted /dev.
device_entries() {
    # Header is 110 bytes. Each NUL-terminated pathname ends on a 4-byte boundary.
    header='070701%08x%08x%08x%08x%08x%08x%08x%08x%08x%08x%08x%08x%08x'
    printf "$header" 1 0040755 0 0 2 0 0 0 0 0 0 4 0
    printf 'dev\000\000\000'
    printf "$header" 2 0020600 0 0 1 0 0 0 0 5 1 12 0
    printf 'dev/console\000\000\000'
    printf "$header" 3 0020666 0 0 1 0 0 0 0 1 3 9 0
    printf 'dev/null\000\000'
}
(
    cd "$guest"
    find . -path ./dev -prune -o -print0 > "$work/files"
    device_entries > "$work/initramfs"
    cpio -0 -o -H newc < "$work/files" >> "$work/initramfs"
)
gzip -1 -c "$work/initramfs" > "$work/initramfs.gz"
for name in Image initramfs.gz packages.txt modules.txt; do
    mv -f "$work/$name" "$out/$name"
done
cat "$out/modules.txt"
