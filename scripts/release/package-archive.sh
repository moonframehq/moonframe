#!/usr/bin/env bash
# Packages a Linux or Windows release in OUT_DIR: BINARY with the built-in
# app beside it (scripts/stage-app.sh: Wasm providers prebuilt), which is
# where the binary looks for it, plus the license and readme, in
# Moonframe-VERSION-TARGET.tar.gz (Linux) or .zip (Windows).
set -euo pipefail
[[ $# == 3 ]] || { echo "usage: package-archive.sh TARGET BINARY OUT_DIR" >&2; exit 2; }
target=$1
binary=$2
out=$3
version=$(scripts/release/version.sh)
name="Moonframe-$version-$target"
mkdir -p "$out"
out=$(cd "$out" && pwd)

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
root="$work/$name"
mkdir -p "$root"
cp "$binary" "$root/"
# Linux apps are built from this verified tarball, including when the app
# is released separately. Carry the matching MCP entry point with the host.
if [[ $target == *-linux-* && -n ${MOONFRAME_MCP_BINARY:-} ]]; then
    install -m 755 "$MOONFRAME_MCP_BINARY" "$root/moonframe-mcp"
fi
cp LICENSE README.md "$root/"
scripts/stage-app.sh "$root/app" >/dev/null
scripts/stage-starter-plugins.sh "$root/plugins"
# With no folder given, the binary must find the app beside it and load
# every module of it, headlessly.
"$root/$(basename "$binary")" --check --no-user

case $target in
*-windows-*)
    # Git Bash on the Windows runners has Python but no zip.
    python=$(command -v python3 || command -v python)
    (cd "$work" && "$python" -c 'import shutil, sys; shutil.make_archive(sys.argv[1], "zip", ".", sys.argv[2])' "$out/$name" "$name")
    echo "$out/$name.zip"
    scripts/release/build-windows-installer.sh \
        "$root" "Moonframe" "$version" "$(basename "$binary")" "dev.moonframe.app" \
        "$out" "$name-setup" "https://moonframe.dev"
    ;;
*)
    tar -C "$work" -czf "$out/$name.tar.gz" "$name"
    echo "$out/$name.tar.gz"
    ;;
esac
