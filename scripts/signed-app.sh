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
# nothing is added to yours and codesign never prompts. To ask `pass` once for
# many builds, run `eval "$(just signing-env)"` and then `signed-app`, which
# gives them to this on stdin (SIGNING_CERTIFICATE=stdin). It is not notarized:
# for this Mac only.
#
# target/signed changes only once the new app is signed: a run that fails
# leaves the last one that worked.
set +x
set -euo pipefail

[[ $(uname -s) == Darwin ]] || { echo "macOS required" >&2; exit 1; }
profile=${1:-simple}

# Never from the environment: the build runs other people's code, and any program
# of yours can look up what this script and `just` started with (`ps -E`), also
# after an `unset`.
if [[ -n ${MACOS_CERTIFICATE_P12_BASE64:-}${MACOS_CERTIFICATE_PASSWORD:-} ]]; then
    echo "the build could read the signing certificate from this shell's environment; first run:" >&2
    echo "  unset MACOS_CERTIFICATE_P12_BASE64 MACOS_CERTIFICATE_PASSWORD" >&2
    exit 1
fi
# First, so a YubiKey is asked for now and not at the end of a long build.
if [[ ${SIGNING_CERTIFICATE:-} == stdin ]]; then
    secrets=$(cat)
    exec </dev/null
else
    secrets=$(scripts/signing-env.sh --plain)
fi
# The certificate on the first line, its passphrase on the second.
certificate=${secrets%%$'\n'*}
passphrase=${secrets#*$'\n'}
[[ $secrets == *$'\n'* && -n $certificate && -n $passphrase ]] ||
    { echo "no signing certificate and passphrase to read" >&2; exit 1; }
unset secrets
# Else a shell that exported these names would have the build inherit them.
export -n certificate passphrase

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
# Another build in this checkout may replace it, with one that can't use the
# Keychain.
program=$tmp/moonframe
cp target/release/moonframe "$program"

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
"$program" --user "$tmp/user" app link "$folder" --yes >/dev/null
rm -rf -- "$staging"
built=$(MOONFRAME_BINARY=$program MOONFRAME_USER=$tmp/user \
    scripts/bundle-app.sh "$staging" "$profile" 9>&- | tail -1)
# The program too goes by the app's name, not `moonframe`: it is what macOS
# shows for the process, and in a Terminal.
title=$(basename "$built" .app)
mv "$built/Contents/MacOS/moonframe" "$built/Contents/MacOS/$title"
# Homebrew's `simple` command and the plugin skill start it by the old name.
ln -s "$title" "$built/Contents/MacOS/moonframe"
plutil -replace CFBundleExecutable -string "$title" "$built/Contents/Info.plist"

# Only now, with all that runs other people's code done: from here to the end
# any program of yours could sign with this keychain.
umask 077
printf '%s' "$certificate" | base64 -D > "$tmp/certificate.p12"
unset certificate
# codesign looks identities up in the user search list. Yours is put back from
# this copy, so without one nothing is changed.
search_list=$(security list-keychains -d user)
original_keychains=()
while IFS= read -r line; do
    [[ $line =~ \"(.*)\" ]] && original_keychains+=("${BASH_REMATCH[1]}")
done <<< "$search_list"
((${#original_keychains[@]})) || { echo "could not read your keychain search list" >&2; exit 1; }

# Runs one `security` command given on stdin: `ps` shows arguments to anyone.
security_quietly() {
    printf '%s\n' "$1" | security -i >/dev/null
}
password=$(/usr/bin/openssl rand -hex 32)
security_quietly "create-keychain -p $password '$keychain'"
listed=true
security list-keychains -d user -s "$keychain" "${original_keychains[@]}"
security set-keychain-settings -lut 3600 "$keychain"
security_quietly "unlock-keychain -p $password '$keychain'"
# `security` reads a passphrase as a word of its command: give the certificate a
# throwaway one that needs no quoting. The key stays encrypted on the way, and
# both passphrases go through pipes. The system's openssl writes what
# `security` reads.
throwaway=$(/usr/bin/openssl rand -hex 32)
/usr/bin/openssl pkcs12 -in "$tmp/certificate.p12" -out "$tmp/certificate.pem" \
    -passin fd:3 -passout fd:4 3< <(printf '%s\n' "$passphrase") 4< <(printf '%s\n' "$throwaway")
/usr/bin/openssl pkcs12 -export -in "$tmp/certificate.pem" -out "$tmp/throwaway.p12" \
    -passin fd:3 -passout fd:4 3< <(printf '%s\n' "$throwaway") 4< <(printf '%s\n' "$throwaway")
unset passphrase
security_quietly "import '$tmp/throwaway.p12' -k '$keychain' -P $throwaway -T /usr/bin/codesign"
unset throwaway
security_quietly "set-key-partition-list -S apple-tool:,apple:,codesign: -s -k $password '$keychain'"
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
