#!/usr/bin/env bash
# Prints the signing certificate and its passphrase, from `pass`, as exports
# for your shell, so that `just signed-app` needs `pass` no more:
#
#   eval "$(just signing-env)"
#
# Every program started from that shell afterwards inherits them; close it,
# or unset both, when done.
set +x
set -euo pipefail

if [[ -t 1 ]]; then
    echo 'this prints secrets; run: eval "$(just signing-env)"' >&2
    exit 1
fi
command -v pass >/dev/null || { echo "pass is not installed" >&2; exit 1; }
p12_entry=${SIGNING_P12_PASS_ENTRY:-herdr-gpui/developer-id-p12-base64}
passphrase_entry=${SIGNING_PASSPHRASE_PASS_ENTRY:-herdr-gpui/developer-id-p12-passphrase}

echo "Reading the signing certificate from pass: tap your YubiKey if it asks." >&2
certificate=$(pass show "$p12_entry")
passphrase=$(pass show "$passphrase_entry" | awk 'NR==1')
printf 'export MACOS_CERTIFICATE_P12_BASE64=%q\n' "$certificate"
printf 'export MACOS_CERTIFICATE_PASSWORD=%q\n' "$passphrase"
echo "Loaded. Every program run from this shell can now read your signing key: close it when done." >&2
