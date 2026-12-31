#!/usr/bin/env bash
# Builds a profile's app (default: simple) that can use the macOS Keychain,
# and signs it with your Developer ID:
#
#   scripts/signed-app.sh [PROFILE]
#
# The Keychain needs both halves. The build has to be told it is a signed one
# (MOONFRAME_SIGNED_BUILD, read at compile time), or it keeps secrets in files;
# and macOS needs a signature that stays the same across rebuilds, or it asks
# again about each item.
#
# The certificate comes from `pass` and lives in a throwaway keychain, so
# nothing is added to yours and codesign never prompts. With
# MACOS_CERTIFICATE_P12_BASE64 and MACOS_CERTIFICATE_PASSWORD set, as after
# `eval "$(just signing-env)"`, `pass` is not asked. It is not notarized: for
# this Mac only.
#
# target/signed changes only once the new app is signed: a run that fails
# leaves the last one that worked.
set +x
set -euo pipefail

[[ $(uname -s) == Darwin ]] || { echo "macOS required" >&2; exit 1; }
profile=${1:-simple}

# First, so a YubiKey is asked for now and not at the end of a long build.
if [[ -z ${MACOS_CERTIFICATE_P12_BASE64:-} || -z ${MACOS_CERTIFICATE_PASSWORD:-} ]]; then
    exports=$(scripts/signing-env.sh)
    eval "$exports"
    unset exports
fi
# Out of the environment before the build: it runs other people's code.
certificate=$MACOS_CERTIFICATE_P12_BASE64
passphrase=$MACOS_CERTIFICATE_PASSWORD
unset MACOS_CERTIFICATE_P12_BASE64 MACOS_CERTIFICATE_PASSWORD

tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
# A wrong passphrase shows now too. This only reads the certificate: no
# keychain holds it while anything is built.
(umask 077 && printf '%s' "$certificate" | base64 -D > "$tmp/certificate.p12")
printf '%s\n' "$passphrase" |
    /usr/bin/openssl pkcs12 -in "$tmp/certificate.p12" -passin stdin -noout
rm "$tmp/certificate.p12"

export MOONFRAME_SIGNED_BUILD=1
cargo build --release --locked -p moonframe-app

keychain=$tmp/signing.keychain-db
# The keychain search list is one for all of the user's programs, saved below
# and put back on exit: one signing run at a time, from any checkout. Held
# until this script exits.
exec 9>"$HOME/Library/Caches/moonframe-signed-app.lock"
if ! /usr/bin/lockf -s -t 0 9; then
    echo "waiting for another signed-app to finish" >&2
    /usr/bin/lockf 9
fi
listed=false
# Beside target/signed, to be moved there whole.
staging=target/signed.new
cleanup() {
    local status=$?
    trap - EXIT
    [[ $listed == false ]] || security list-keychains -d user -s "${original_keychains[@]}" || status=1
    [[ ! -e $keychain ]] || security delete-keychain "$keychain" || status=1
    rm -rf -- "$tmp" "$staging"
    exit "$status"
}
trap cleanup EXIT

# As the release does, the app is found through a user folder of its own.
folder=$(python3 -B scripts/profiles.py find "$profile")
target/release/moonframe --user "$tmp/user" app link "$folder" --yes >/dev/null
rm -rf -- "$staging"
built=$(MOONFRAME_BINARY=target/release/moonframe MOONFRAME_USER=$tmp/user \
    scripts/bundle-app.sh "$staging" "$profile" 9>&- | tail -1)
# The program too goes by the app's name, not `moonframe`: it is what macOS
# shows for the process, and in a Terminal.
title=$(basename "$built" .app)
mv "$built/Contents/MacOS/moonframe" "$built/Contents/MacOS/$title"
plutil -replace CFBundleExecutable -string "$title" "$built/Contents/Info.plist"

# Only now, with all that runs other people's code done: from here to the end
# any program of yours could sign with this keychain.
umask 077
printf '%s' "$certificate" | base64 -D > "$tmp/certificate.p12"
unset certificate
password=$(/usr/bin/openssl rand -hex 32)
security create-keychain -p "$password" "$keychain"
# codesign looks identities up in the user search list.
original_keychains=()
while IFS= read -r line; do
    [[ $line =~ \"(.*)\" ]] && original_keychains+=("${BASH_REMATCH[1]}")
done < <(security list-keychains -d user)
listed=true
security list-keychains -d user -s "$keychain" "${original_keychains[@]}"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
# `security` takes a passphrase only as an argument, which `ps` shows to anyone
# on this Mac: give the certificate a throwaway one. Yours goes to openssl on
# stdin, and the key stays encrypted on the way. The system's openssl writes
# what `security` reads.
THROWAWAY=$(/usr/bin/openssl rand -hex 32)
export THROWAWAY
printf '%s\n' "$passphrase" |
    /usr/bin/openssl pkcs12 -in "$tmp/certificate.p12" -passin stdin -passout env:THROWAWAY -out "$tmp/certificate.pem"
/usr/bin/openssl pkcs12 -export -in "$tmp/certificate.pem" -passin env:THROWAWAY -passout env:THROWAWAY -out "$tmp/throwaway.p12"
export -n THROWAWAY
unset passphrase
security import "$tmp/throwaway.p12" -k "$keychain" -P "$THROWAWAY" -T /usr/bin/codesign >/dev/null
unset THROWAWAY
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null
unset password
rm "$tmp/certificate.p12" "$tmp/certificate.pem" "$tmp/throwaway.p12"
# By hash: the same certificate may also be in your login keychain, and its
# name would then match twice.
identity=$(security find-identity -v -p codesigning "$keychain" |
    awk '/"Developer ID Application: / && !found { print $2; found = 1 }')
[[ -n $identity ]] || { echo "no Developer ID Application identity in that certificate" >&2; exit 1; }

# The umask was for the secrets, not for the app's files.
umask 022
scripts/sign-app.sh "$built" "$identity" >/dev/null

app=target/signed/$title.app
mkdir -p target/signed
rm -rf -- "$app"
mv "$built" "$app"
echo "$app"
echo "start it with: open '$app'" >&2
