#!/usr/bin/env bash
# Prints the version of the product in the current directory, the one every
# release asset and tag is named after: the framework's is Cargo.toml's
# [workspace.package] version; an app's is the one all its crates state.
set -euo pipefail
manifests=(Cargo.toml)
[[ -f Cargo.toml ]] || manifests=(crates/*/Cargo.toml)
version=$(for manifest in "${manifests[@]}"; do
    sed -n 's/^version *= *"\(.*\)"/\1/p' "$manifest" | head -1
done | sort -u)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || {
    echo "no single valid version in ${manifests[*]}: '$version'" >&2
    exit 1
}
echo "$version"
