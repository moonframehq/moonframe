#!/usr/bin/env bash
# From apps/lumen, build the standalone CLI without the benchmark fixture.
set -euo pipefail
version=$(../../scripts/release/version.sh)
out="dist/Lumen-$version"
mkdir -p dist
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_PROFILE_RELEASE_STRIP=none
build() {
    cargo build --locked --release --features headless --bin lm --target "$1"
    release="${CARGO_TARGET_DIR:-target}/$1/release"
    bash ../../scripts/release/split-symbols.sh "$release/lm" "$1" symbols
    cp "$release/stripped/lm" "$stage/$1"
}
case $(uname -s) in
    Darwin)
        target=universal-apple-darwin
        rustup target add aarch64-apple-darwin x86_64-apple-darwin
        build aarch64-apple-darwin
        build x86_64-apple-darwin
        lipo -create "$stage/aarch64-apple-darwin" "$stage/x86_64-apple-darwin" -output "$stage/lm"
        codesign --force --sign - "$stage/lm"
        codesign --verify --strict "$stage/lm"
        ;;
    Linux)
        arch=$(dpkg --print-architecture)
        case "$arch" in
            amd64) target=x86_64-unknown-linux-gnu ;;
            arm64) target=aarch64-unknown-linux-gnu ;;
            *) echo "Unsupported architecture: $arch" >&2; exit 1 ;;
        esac
        build "$target"
        mv "$stage/$target" "$stage/lm"
        ;;
    *) echo "Lumen packages require macOS or Linux" >&2; exit 1 ;;
esac
[[ $("$stage/lm" --version) == "lm $version" ]]
# Smoke-test the packaged program without touching a real account or a TTY.
[[ $("$stage/lm" --help 2>&1) == *"lm --codex"* ]]
cp ../../LICENSE README.md "$stage/"
COPYFILE_DISABLE=1 tar -czf "$out-$target.tar.gz" -C "$stage" lm LICENSE README.md
[[ $target == *-linux-gnu ]] || exit 0

# Ask dpkg for the actual minimum library versions used by this build.
pkg=$stage/pkg
mkdir -p "$pkg/DEBIAN" "$stage/debian"
install -Dm755 "$stage/lm" "$pkg/usr/bin/lm"
install -Dm644 ../../LICENSE "$pkg/usr/share/doc/lumen-cli/copyright"
cat > "$stage/debian/control" <<EOF
Source: lumen-cli
Section: devel
Priority: optional
Maintainer: Moonframe <moonframehq@users.noreply.github.com>

Package: lumen-cli
Architecture: $arch
Description: Lumen coding agent for the terminal
EOF
deps=$(cd "$stage" && dpkg-shlibdeps -O pkg/usr/bin/lm)
[[ $deps == shlibs:Depends=?* ]]
{
    sed -e '/^Source:/d' -e '/^$/d' "$stage/debian/control"
    echo "Version: $version"
    echo "Depends: ${deps#shlibs:Depends=}"
    echo "Homepage: https://moonframe.dev/lumen/"
} > "$pkg/DEBIAN/control"
dpkg-deb --root-owner-group --build "$pkg" "dist/lumen-cli_${version}_$arch.deb"
