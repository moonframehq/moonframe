#!/usr/bin/env bash
# Puts Aro, which the `ghostty` terminal's build needs, in Zig's global cache
# over HTTPS. Zig's own Git transport can fail to reach Codeberg on macOS and
# Linux, or to unpack Aro on Windows. For CI jobs that build libghostty-vt,
# after setup-zig: rev and expected are translate_c's exact pin.
set -euo pipefail

rev=d0c8c4d9c55daa7ef6e40cf0f630a5b5e900989b
expected=aro-0.0.0-JSD1QtuBNwCASyBtNF3pqTl_W3oAJQGEVyFAtrBSE_Pa
checksum=(sha256sum)
if [[ "$(uname -s)" == Darwin ]]; then
  checksum=(shasum -a 256)
fi
cd "$(mktemp -d "${RUNNER_TEMP:-/tmp}/aro.XXXXXXXX")"
if curl -fsSL --retry 3 --retry-all-errors --max-time 60 \
  "https://codeberg.org/ziglang/arocc/archive/$rev.tar.gz" -o aro.tar.gz &&
  echo '42f5ac4d1fb7c55ad4073dc462b02d485ace4da6d7fc29b35acfa99e28f2cb7d  aro.tar.gz' | "${checksum[@]}" -c -; then
  # Zig 0.17 reports the right hash for the tarball but keeps its
  # arocc/ wrapper in the cache, so translate_c rejects it on reuse.
  tar -xzf aro.tar.gz
  actual=$(zig fetch ./arocc)
  if [[ "${actual%$'\r'}" != "$expected" ]]; then
    echo 'Unexpected Aro package hash' >&2
    exit 1
  fi
else
  echo 'Aro archive unavailable or repacked; Zig will fetch the original Git dependency.'
fi
