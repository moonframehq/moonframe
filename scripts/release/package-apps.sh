#!/usr/bin/env bash
# Packages each app scripts/release/apps.py names in OUT_DIR, from the
# release's executable (a bundle is that executable and the app's files, so
# nothing is compiled per app but its Wasm providers): on macOS a universal
# Title-VERSION-universal-apple-darwin.dmg each and apps.tar for the signing
# job, on Linux a Title-VERSION-TARGET.tar.gz each, on Windows (the Bash of
# Git for Windows) Title-VERSION-x86_64-pc-windows-msvc.zip and -setup.exe
# each. Each is checked headlessly against its own app. Developer ID signing
# happens later, in sign-apps.sh, and Authenticode signing in the release's
# sign-apps-windows job. An app with a `chat` provider ships the pinned
# sheprd-acp (sheprd-acp.sh; bundle-app.sh says where), so its chats need no
# Sheprd installation. On Windows only Simple needs the helper.
#
# APPS names the only ones to package, one per line. BUILT_APP is
# bundle-app.sh's.
set -euo pipefail
[[ $# -ge 2 ]] || { echo "usage: package-apps.sh OUT_DIR BINARY..." >&2; exit 2; }
out=$1
shift
mkdir -p "$out"
out=$(cd "$out" && pwd)

windows=false
case $(uname -s) in
    MINGW* | MSYS* | CYGWIN*) windows=true ;;
esac

# Windows has only `python`, which ends its lines with CRLF.
python=$(command -v python3 || command -v python)
which=(names)
[[ $windows == false ]] || which+=(windows)
apps=${APPS:-$("$python" scripts/release/apps.py "${which[@]}" | tr -d '\r')}
[[ -n $apps ]] || { echo "no app has a [release] table" >&2; exit 1; }
# Catch local overrides before downloading or packaging any release assets.
if [[ ( ${MOONFRAME_REQUIRE_LUMEN:-} == 1 || ${MOONFRAME_REQUIRE_MOLTIS:-} == 1 ) &&
      $apps =~ (^|[[:space:]])simple($|[[:space:]]) ]]; then
    "$python" -B scripts/release/check_moltis.py --pins
fi

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
binary=$work/moonframe
[[ $windows == false ]] || binary=$binary.exe
if [[ $(uname -s) == Darwin ]]; then
    if [[ $# -gt 1 ]]; then
        lipo -create "$@" -output "$binary"
    else
        cp "$1" "$binary"
    fi
    # A signature made for another bundle does not run outside it.
    codesign --remove-signature "$binary"
    codesign --force --sign - "$binary"
else
    cp "$1" "$binary"
    # Older Moonframe archives serve MCP through the host itself.
    helper=$(dirname "$1")/moonframe-mcp
    if [[ $(uname -s) == Linux && -f $helper ]]; then
        export MOONFRAME_MCP_BINARY="$helper"
    fi
fi

# With a user folder, as a bundle's app is only the app with one; without,
# its check would load the built-in app and pass whatever this one holds.
check() {
    local executable=$1 user output
    shift
    user=$(mktemp -d "$work/check.XXXXXX")
    output=$("$@" "$executable" --user "$user" --check)
    echo "$output" | cut -c1-120
    # Windows prints its paths with backslashes.
    [[ $output == *bundle[/\\]app* ]] || { echo "$executable did not load its own app" >&2; exit 1; }
}

# The chats' program, checked as each bundle is: it must run there.
if [[ $windows == false || $apps =~ (^|[[:space:]])simple($|[[:space:]]) ]]; then
    export SHEPRD_ACP
    SHEPRD_ACP=$(scripts/release/sheprd-acp.sh "$work/sheprd-acp" | tail -1)
fi
# Requires the bundle's sheprd-acp in FOLDER when RESOURCES has a `chat`
# provider, and runs it as `check` runs the executable.
chats() {
    local folder=$1 resources=$2 program
    shift 2
    [[ -n $(find "$resources" -path '*/providers/chat/provider.toml' -print -quit) ]] || return 0
    program=$folder/sheprd-acp
    [[ -x $program ]] || { echo "$folder: the app has chats but no sheprd-acp here" >&2; exit 1; }
    "$@" "$program" --version
}

user=$work/user
mkdir -p "$user"
for name in $apps; do
    folder=$("$python" -B scripts/profiles.py find "$name" | tr -d '\r')
    "$binary" --user "$user" app link "$folder" --yes >/dev/null
    bundle=$(DIST=$out MOONFRAME_BINARY=$binary MOONFRAME_USER=$user \
        scripts/bundle-app.sh "$work/bundle" "$name" | tail -1)
    if [[ $(uname -s) == Darwin ]]; then
        codesign --verify --strict "$bundle"
        executable=$bundle/Contents/MacOS/moonframe
        for arch in $(lipo -archs "$executable"); do
            if arch "-$arch" /usr/bin/true 2>/dev/null; then
                check "$executable" arch "-$arch"
                chats "$bundle/Contents/MacOS" "$bundle/Contents/Resources" arch "-$arch"
            else
                echo "skipping the $arch check: this Mac cannot run it" >&2
            fi
        done
    elif [[ $windows == true ]]; then
        check "$bundle/$(basename "$bundle").exe" env
    else
        check "$bundle/bin/moonframe-$name" env
        chats "$bundle/share/moonframe-$name" "$bundle/share" env
    fi
done

# Written over all the platforms' files when the release is put together.
rm -f -- "$out/SHA256SUMS"
if [[ $(uname -s) == Darwin ]]; then
    tar -C "$work/bundle" -cf "$out/apps.tar" .
fi
