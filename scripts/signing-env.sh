#!/usr/bin/env bash
# Reads the signing certificate and its passphrase from `pass` once for many
# builds. Prints what gives your shell (bash or zsh) a `signed-app` command,
# `just signed-app` without asking `pass`:
#
#   eval "$(just signing-env)"
#   signed-app [PROFILE]
#
# The shell keeps both in a variable it does not export, and hands them over in
# a pipe: no program has them in its environment or arguments, where a build's
# scripts could read them. Close the shell when done.
#
# With --plain, prints the two instead, a line each, for signed-app.sh.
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
# On one line, however it was wrapped.
certificate=$(pass show "$p12_entry" | tr -d '[:space:]')
passphrase=$(pass show "$passphrase_entry" | awk 'NR==1')
if [[ ${1:-} == --plain ]]; then
    printf '%s\n' "$certificate" "$passphrase"
    exit
fi
# Unset first: a variable exported before would stay so. The older names are
# what this command used to export.
echo 'unset MACOS_CERTIFICATE_P12_BASE64 MACOS_CERTIFICATE_PASSWORD _signing_certificate'
printf '_signing_certificate=%q\n' "$certificate"$'\n'"$passphrase"
cat <<'SHELL'
typeset +x _signing_certificate
signed-app() {
    printf '%s\n' "$_signing_certificate" | SIGNING_CERTIFICATE=stdin just signed-app "$@"
}
SHELL
