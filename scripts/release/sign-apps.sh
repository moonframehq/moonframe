#!/usr/bin/env bash
# Signs the apps in APPS_TAR (package-apps.sh) with a Developer ID under the
# hardened runtime, notarizes them in one submission, staples each, and zips
# each into OUT_DIR under the name Check for Updates and the casks look for.
# It never launches them. Credentials come from the environment (the release
# environment's secrets) and live in a throwaway keychain, as in sign-macos.sh.
# VERSION is the apps', this checkout's by default.
set +x
set -euo pipefail
set -E
trap 'printf "sign-apps.sh: failed at line %d\n" "$LINENO" >&2' ERR
[[ $# == 2 ]] || { echo "usage: sign-apps.sh APPS_TAR OUT_DIR" >&2; exit 2; }
[[ $(uname -s) == Darwin ]] || { echo "macOS required" >&2; exit 1; }
for name in MACOS_CERTIFICATE_P12_BASE64 MACOS_CERTIFICATE_PASSWORD MACOS_SIGNING_IDENTITY \
    APPLE_API_PRIVATE_KEY APPLE_API_KEY_ID APPLE_API_ISSUER_ID; do
    [[ -n ${!name:-} ]] || { echo "required environment variable: $name" >&2; exit 1; }
done
[[ $MACOS_SIGNING_IDENTITY == 'Developer ID Application: '* ]] \
    || { echo "a Developer ID Application identity is required" >&2; exit 1; }
version=${VERSION:-$(scripts/release/version.sh)}
entitlements=$(pwd)/assets/macos/Moonframe.entitlements
mkdir -p "$2"
out=$(cd "$2" && pwd)

umask 077
tmp=$(mktemp -d)
keychain=$tmp/signing.keychain-db
original_keychains=()
while IFS= read -r line; do
    [[ $line =~ \"(.*)\" ]] && original_keychains+=("${BASH_REMATCH[1]}")
done < <(security list-keychains -d user)
waits=() # the notarizations under way
cleanup() {
    local status=$? pid
    trap - EXIT
    # They read files deleted below. Each is a shell and the command it runs.
    for pid in ${waits[@]+"${waits[@]}"}; do
        # shellcheck disable=SC2046 # one word for each process
        kill "$pid" $(pgrep -P "$pid") 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
    security list-keychains -d user -s "${original_keychains[@]}" || status=1
    [[ ! -e $keychain ]] || security delete-keychain "$keychain" || status=1
    rm -rf -- "$tmp"
    exit "$status"
}
trap cleanup EXIT

password=$(openssl rand -hex 32)
printf '%s' "$MACOS_CERTIFICATE_P12_BASE64" | base64 -D > "$tmp/certificate.p12"
printf '%s\n' "$APPLE_API_PRIVATE_KEY" > "$tmp/AuthKey.p8"
unset MACOS_CERTIFICATE_P12_BASE64 APPLE_API_PRIVATE_KEY
security create-keychain -p "$password" "$keychain"
# codesign looks identities up in the user search list, not --keychain.
security list-keychains -d user -s "${original_keychains[@]}" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$tmp/certificate.p12" -k "$keychain" -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign >/dev/null
unset MACOS_CERTIFICATE_PASSWORD
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null
unset password
rm "$tmp/certificate.p12"

mkdir "$tmp/bundle"
tar -C "$tmp/bundle" -xf "$1"
sign() {
    codesign --force --sign "$MACOS_SIGNING_IDENTITY" --keychain "$keychain" --timestamp "$@"
}
apps=()
for app in "$tmp"/bundle/*.app; do
    [[ $(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist") == "$version" ]] \
        || { echo "$app: version is not $version" >&2; exit 1; }
    # The chats' program (package-apps.sh), inside out: before the app.
    if [[ -e $app/Contents/MacOS/sheprd-acp ]]; then
        sign --options runtime "$app/Contents/MacOS/sheprd-acp"
    fi
    # What Simple makes Mac apps from. Its kit names it by its hash.
    if [[ -e $app/Contents/Resources/player/kit.json ]]; then
        sign --options runtime "$app/Contents/Resources/player/moonframe-player"
        python3 -B scripts/player_kit.py seal "$app/Contents/Resources/player"
    fi
    sign --options runtime --entitlements "$entitlements" "$app/Contents/MacOS/moonframe"
    sign --options runtime --entitlements "$entitlements" "$app"
    codesign --verify --deep --strict --verbose=2 "$app"
    apps+=("$app")
done
[[ ${#apps[@]} -gt 0 ]] || { echo "no apps in $1" >&2; exit 1; }

# Apple's notary service drops connections now and then; retry those. A
# rejected submission still fails: jq checks the status.
apple() {
    local attempt
    for attempt in 1 2 3 4 5; do
        xcrun "$@" && return 0
        echo "xcrun $1 failed (attempt $attempt of 5); retrying in 30s" >&2
        sleep 30
    done
    return 1
}
notarize() {
    local answer=$1.json
    apple notarytool submit "$1" --key "$tmp/AuthKey.p8" --key-id "$APPLE_API_KEY_ID" \
        --issuer "$APPLE_API_ISSUER_ID" --wait --output-format json > "$answer" || return 1
    jq -e '.status == "Accepted"' "$answer" >/dev/null \
        || { cat "$answer" >&2; echo "$(basename "$1"): notarization was not accepted" >&2; return 1; }
}
ditto -c -k "$tmp/bundle" "$tmp/apps.zip"
notarize "$tmp/apps.zip"

# Apple takes over a minute for each disk image, so they all wait at once.
# Each still starts as soon as it is made, one after the other: hdiutil
# fails now and then when two run together.
images=()
for app in "${apps[@]}"; do
    apple stapler staple "$app"
    spctl --assess --type execute --verbose=2 "$app"
    title=$(basename "$app" .app)
    staged=$tmp/${title// /-}.dmg
    scripts/release/make-dmg.sh "$app" "$staged" >/dev/null
    sign "$staged"
    notarize "$staged" &
    waits+=($!)
    images+=("$staged")
done
failed=0
for pid in "${waits[@]}"; do
    wait "$pid" || failed=1
done
waits=()
[[ $failed == 0 ]] || { echo "not every disk image was notarized" >&2; exit 1; }

for staged in "${images[@]}"; do
    dmg=$out/$(basename "$staged" .dmg)-$version-universal-apple-darwin.dmg
    [[ ! -e $dmg ]] || { echo "refusing to overwrite $dmg" >&2; exit 1; }
    apple stapler staple "$staged"
    spctl --assess --type open --context context:primary-signature --verbose=2 "$staged"
    chmod 644 "$staged"
    mv "$staged" "$dmg"
    echo "$dmg"
done
