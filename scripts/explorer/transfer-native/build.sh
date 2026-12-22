#!/bin/bash
# Point only Studio's compile-time fixture lookup at the staged guest tree.
set -euo pipefail
out=$1
engine=$2
case "$engine" in
  gpui) args=(-p moonframe --no-default-features --features markdown,alacritty,docs,messaging,studio) ;;
  rune) args=(-p moonframe-rune) ;;
  *) exit 2 ;;
esac
cat > "$out/studio-rustc" <<'WRAPPER'
#!/bin/bash
if [[ ${2:-} == --crate-name && ${3:-} == live_studio ]]; then
    export CARGO_MANIFEST_DIR=app/crates/host
fi
exec "$@"
WRAPPER
chmod +x "$out/studio-rustc"
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
export RUSTC_WRAPPER="$out/studio-rustc"
clang -fobjc-arc -fblocks -c scripts/explorer/visible-native/Mark.m -o "$out/$engine.o"
cargo rustc --locked --offline "${args[@]}" --example live_studio -- \
    -C linker="$PWD/scripts/explorer/presentation/clang" -C link-arg="$out/$engine.o"
cp target/debug/examples/live_studio "$out/$engine-parallel"
grep -aq 'app/crates/host' "$out/$engine-parallel"
