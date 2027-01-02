#!/usr/bin/env bash
# Builds an app bundle in OUT (default target/bundle): the release binary,
# the built-in app as it ships (scripts/stage-app.sh: Wasm providers
# prebuilt, no sources), and the icon. On macOS it is NAME.app, with an
# Info.plist, signed ad hoc so it runs on this Mac; on Linux a folder laid
# out like a prefix (bin/, share/moonframe/, share/applications/ with a
# .desktop file claiming its URL schemes, share/icons/) to copy under
# /usr/local or ~/.local; on Windows (Git Bash) one folder, TITLE, with
# TITLE.exe and the app's files beside it (app/, bundle/), where the
# executable looks for them.
#
# With no PROFILE it is Moonframe.app, the starter: the user's mods,
# providers and stylesheet live in ~/.config/moonframe, never here.
#
# With PROFILE it is that profile's app, standalone: its app package and the
# packages it requires are staged in Contents/Resources/bundle, it takes the
# app's title, id (dev.moonframe.app.NAME), version (its manifest's
# `version`, else Moonframe's), icon (its manifest's `icon`, else
# icon.png) and URL schemes (its manifest's `schemes`), and it runs as a
# release, without Components… or Inspect Element. What its users add goes in
# ~/.config/moonframe/profiles/NAME. MOONFRAME_USER names another user
# folder to find the profile in.
#
# PAYLOAD=DIR copies DIR as it is beside the app's files, as `payload`: what
# the app needs that isn't Moonframe's (a Python and its libraries, an
# engine). It stays out of the app's own folder, as a package ships source
# only, to be reviewed. Process providers find it as $MOONFRAME_PAYLOAD;
# scripts/sign-app.sh signs what it holds.
#
# MOONFRAME_BINARY bundles a prebuilt executable (the release's universal
# one) instead of building for this Mac. For Linux Simple, set
# MOONFRAME_MCP_BINARY to the moonframe-mcp from the same build.
#
# BUILT_APP=DIR is the built-in app as a release of Moonframe already ships
# it, staged and prebuilt, to use in place of this checkout's.
#
# SHEPRD_ACP names the sheprd-acp (scripts/release/sheprd-acp.sh) an app
# with a `chat` provider ships, where the provider looks first, so its chats
# run without Sheprd installed: beside the executable on macOS and Windows, in
# share/<binary> on Linux, which an update replaces whole. Without it such an
# app finds Sheprd's own, as a linked app does.
#
# MOONFRAME_REQUIRE_LUMEN=1 checks Simple's staged chat helper and Models
# page under a disposable profile. MOONFRAME_REQUIRE_MOLTIS=1 is an alias.
#
# DIST=DIR also writes what a GitHub release of the app carries to DIR: the
# bundle as TITLE-VERSION-TARGET.zip (macOS, TARGET universal-apple-darwin
# for a universal binary; Windows) or .tar.gz (Linux), and its line in
# DIR/SHA256SUMS, so Check for Updates finds the build for each platform
# and verifies it.
set -euo pipefail

out=${1:-target/bundle}
profile=${2:-}
require_lumen=false
if [[ $profile == simple && ( ${MOONFRAME_REQUIRE_LUMEN:-} == 1 || ${MOONFRAME_REQUIRE_MOLTIS:-} == 1 ) ]]; then
    require_lumen=true
fi
exe=moonframe
title=Moonframe
id=dev.moonframe.app
icon=assets/icon.png
version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
binary=${MOONFRAME_BINARY:-}
windows=false
case $(uname -s) in
    MINGW* | MSYS* | CYGWIN*) windows=true ;;
esac

if [ "${3:-}" = --sealed ]; then
    exec python3 scripts/bundle_sealed.py --profile "${profile:?--sealed needs a profile}" --out "$out"
fi

if [ -z "$binary" ]; then
    cargo build --quiet --release --locked -p moonframe-app
    binary="target/release/$exe"
    MOONFRAME_MCP_BINARY=target/release/moonframe-mcp
    [ "$windows" = false ] || binary="$binary.exe"
fi

app=
packages=()
plugins=()
schemes=()
# A sealed build already resolved its profile before compiling the reduced
# executable, which deliberately has no package-management commands.
app_paths() {
    if [ -n "${MOONFRAME_BUNDLE_PATHS:-}" ]; then
        cat "$MOONFRAME_BUNDLE_PATHS"
    else
        "$binary" ${MOONFRAME_USER:+--user "$MOONFRAME_USER"} app paths "$profile"
    fi
}
# The executable prints Windows paths there, whose backslashes a glob
# would read as escapes: Git Bash's own spelling instead.
posix() {
    if [ "$windows" = true ]; then
        cygpath -u "$1"
    else
        printf '%s\n' "$1"
    fi
}
if [ -n "$profile" ]; then
    while IFS=$'\t' read -r kind value; do
        case $kind in
            name) id="$id.$value" ;;
            title) title=$value ;;
            app) app=$(posix "$value") ;;
            icon) icon=$(posix "$value") ;;
            version) version=$value ;;
            scheme) schemes+=("$value") ;;
            package) packages+=("$(posix "$value")") ;;
            plugin) plugins+=("$(posix "$value")") ;;
        esac
    done < <(app_paths)
    [ -n "$app" ] || { echo "no app in the profile $profile" >&2; exit 1; }
    case $title in
        "" | .* | */* | *'\'* | *'<'* | *'>'* | *'&'* | *:*)
            echo "the app's title \`$title\` cannot name a bundle" >&2
            exit 1
            ;;
    esac
    # Nor can these on Windows.
    if [ "$windows" = true ]; then
        case $title in
            *'"'* | *'*'* | *'?'* | *'|'* | *. | *' ')
                echo "the app's title \`$title\` cannot name a bundle on Windows" >&2
                exit 1
                ;;
        esac
    fi
fi

# Copies SHEPRD_ACP into the folder $1, where the app looks for it, when the
# app staged under $2 has a `chat` provider.
chat_program() {
    local helper=$1/sheprd-acp
    if "$windows"; then
        helper=$helper.exe
        if [[ $profile == simple && -n ${DIST:-} && -z ${SHEPRD_ACP:-} ]]; then
            echo "A Windows Simple archive requires SHEPRD_ACP (scripts/release/sheprd-acp.sh)" >&2
            exit 1
        fi
    fi
    if [ -n "${SHEPRD_ACP:-}" ] && [ -n "$(find "$2" -path '*/providers/chat/provider.toml' -print -quit)" ]; then
        [ -x "$SHEPRD_ACP" ] || { echo "SHEPRD_ACP: no program $SHEPRD_ACP" >&2; exit 1; }
        cp "$SHEPRD_ACP" "$helper"
        chmod 755 "$helper"
    fi
    if "$require_lumen"; then
        python3 -B scripts/release/check_moltis.py --bundle "$helper" "$2"
    fi
}

# Archives the bundle $1 into $DIST for a release, with its checksum.
dist() {
    [ -n "${DIST:-}" ] || return 0
    local bundle=$1 name target archive setup
    name=$(basename "$bundle")
    mkdir -p "$DIST"
    add_sum() {
        local file=$1 sum
        if [ "$(uname)" = Darwin ]; then
            sum=$(shasum -a 256 "$DIST/$file" | cut -d' ' -f1)
        else
            sum=$(sha256sum "$DIST/$file" | cut -d' ' -f1)
        fi
        touch "$DIST/SHA256SUMS"
        # Every line but this archive's (by its exact name), then its own.
        { awk -v name="$file" '$2 != name && $2 != "*" name' "$DIST/SHA256SUMS"; echo "$sum  $file"; } |
            sort -k2 > "$DIST/SHA256SUMS.new"
        mv "$DIST/SHA256SUMS.new" "$DIST/SHA256SUMS"
        echo "$DIST/$file" >&2
    }
    if [ "$(uname)" = Darwin ]; then
        case $(lipo -archs "$bundle/Contents/MacOS/$exe") in
            *" "*) target=universal-apple-darwin ;;
            arm64) target=aarch64-apple-darwin ;;
            *) target=$(uname -m)-apple-darwin ;;
        esac
        archive="${name%.app}-$version-$target.dmg"
        archive=${archive// /-}
        rm -f "$DIST/$archive"
        scripts/release/make-dmg.sh "$bundle" "$DIST/$archive" >/dev/null
        add_sum "$archive"
    elif [ "$windows" = true ]; then
        archive="$name-$version-$(uname -m)-pc-windows-msvc.zip"
        archive=${archive// /-}
        rm -f "$DIST/$archive"
        # Git Bash has Python but no zip; one top-level folder, as
        # Moonframe's own zip.
        "$(command -v python3 || command -v python)" -c \
            'import shutil, sys; shutil.make_archive(sys.argv[1], "zip", sys.argv[2], sys.argv[3])' \
            "$DIST/${archive%.zip}" "$(dirname "$bundle")" "$name"
        add_sum "$archive"
        setup="${archive%.zip}-setup.exe"
        rm -f "$DIST/$setup"
        scripts/release/build-windows-installer.sh \
            "$bundle" "$name" "$version" "$name.exe" "$id" \
            "$DIST" "${setup%.exe}" "https://moonframe.dev" >/dev/null
        add_sum "$setup"
    else
        archive="$name-$version-$(uname -m)-unknown-linux-gnu.tar.gz"
        archive=${archive// /-}
        rm -f "$DIST/$archive"
        tar -C "$(dirname "$bundle")" -czf "$DIST/$archive" "$name"
        add_sum "$archive"
    fi
}

# Copies PAYLOAD under $1, keeping links, as a Python needs.
payload() {
    if [ -n "${PAYLOAD:-}" ]; then
        [ -d "$PAYLOAD" ] || { echo "PAYLOAD: no folder $PAYLOAD" >&2; exit 1; }
        mkdir -p "$1"
        cp -RP "$PAYLOAD" "$1/payload"
    fi
}

# Stages the app, and the profile's app with its packages, under $1.
stage() {
    payload "$1"
    if [ -n "${MOONFRAME_STAGED_RESOURCES:-}" ]; then
        mkdir -p "$1"
        cp -R "$MOONFRAME_STAGED_RESOURCES"/. "$1"/
        return
    fi
    if [ -n "${BUILT_APP:-}" ]; then
        mkdir -p "$1/app"
        cp -R "$BUILT_APP"/. "$1/app"/
    else
        scripts/stage-app.sh "$1/app" >/dev/null
    fi
    if [ -n "$app" ]; then
        scripts/stage-app.sh "$1/bundle/app" "$app" >/dev/null
        # Spelt so, as macOS's Bash 3.2 calls an empty array unbound.
        for package in ${packages[@]+"${packages[@]}"}; do
            staged="$1/bundle/packages/$(basename "$package")"
            # Two packages of one name would land in one folder, the second
            # quietly over the first.
            if [ -e "$staged" ]; then
                echo "two required packages are named \`$(basename "$package")\`; a bundle needs distinct names" >&2
                exit 1
            fi
            scripts/stage-app.sh "$staged" "$package" >/dev/null
        done
        for plugin in ${plugins[@]+"${plugins[@]}"}; do
            staged="$1/bundle/plugins/$(basename "$plugin")"
            if [ -e "$staged" ]; then
                echo "two shipped plugins are named \`$(basename "$plugin")\`; a bundle needs distinct names" >&2
                exit 1
            fi
            scripts/stage-app.sh "$staged" "$plugin" >/dev/null
        done
        # What git keeps for itself is no part of the app.
        find "$1/bundle" -name .git -prune -exec rm -rf {} +
    elif [ -f app/plugins.toml ]; then
        scripts/stage-starter-plugins.sh "$1/plugins"
    fi
}

if [ "$windows" = true ]; then
    if "$require_lumen"; then
        echo "The pinned Windows chat helper does not include Lumen" >&2
        exit 1
    fi
    # Windows: one folder to unpack anywhere. The executable takes the app's
    # title, and finds its files in its own folder, as Moonframe's own zip.
    bundle="$out/$title"
    rm -rf "$bundle"
    mkdir -p "$bundle"
    cp "$binary" "$bundle/$title.exe"
    stage "$bundle"
    chat_program "$bundle" "$bundle"
    if [[ $profile == simple && -n ${DIST:-} ]]; then
        "$(command -v python3 || command -v python)" -B scripts/release/check_windows_chat.py "$bundle"
    fi
    cp LICENSE "$bundle/LICENSE"
    if [ -n "${MOONFRAME_STAGED_RESOURCES:-}" ]; then
        "$bundle/$title.exe" --no-user --check
    fi
    dist "$bundle"
    echo "$bundle"
    exit 0
fi

if [ "$(uname)" != Darwin ]; then
    # Linux: a prefix. Each app's binary has a name of its own, and finds
    # its files in share/<that name>. The window system matches the
    # window's app id to the .desktop file of that name, which names the
    # icon.
    bin=$exe${profile:+-$profile}
    bundle="$out/$title"
    rm -rf "$bundle"
    mkdir -p "$bundle/bin" "$bundle/share/$bin" "$bundle/share/applications" \
        "$bundle/share/icons/hicolor/512x512/apps"
    cp "$binary" "$bundle/bin/$bin"
    # Keep the original binary name for resources, updates and desktop files.
    if [ "$profile" = simple ]; then
        ln -s "$bin" "$bundle/bin/simple"
    fi
    stage "$bundle/share/$bin"
    chat_program "$bundle/share/$bin" "$bundle/share/$bin"
    if [ "$profile" = simple ] && [ -n "${MOONFRAME_MCP_BINARY:-}" ]; then
        install -m 755 "$MOONFRAME_MCP_BINARY" "$bundle/share/$bin/moonframe-mcp"
        # Only the installer may replace the helper, even with umask 002.
        chmod go-w "$bundle" "$bundle/bin" "$bundle/bin/$bin" "$bundle/share" "$bundle/share/$bin"
    fi
    cp "$icon" "$bundle/share/icons/hicolor/512x512/apps/$id.png"
    if [ -n "${MOONFRAME_STAGED_RESOURCES:-}" ]; then
        "$bundle/bin/$bin" --no-user --check
    fi
    # Its URL schemes (the manifest checked them), which the desktop then
    # opens as `$bin <link>`.
    handlers=
    for scheme in ${schemes[@]+"${schemes[@]}"}; do
        handlers="${handlers}x-scheme-handler/$scheme;"
    done
    cat > "$bundle/share/applications/$id.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=$title
Exec=$bin${handlers:+ %u}
Icon=$id
StartupWMClass=$id
Categories=Development;
${handlers:+MimeType=$handlers}
DESKTOP
    dist "$bundle"
    echo "$bundle"
    exit 0
fi

bundle="$out/$title.app"
rm -rf "$bundle"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
cp "$binary" "$bundle/Contents/MacOS/$exe"
stage "$bundle/Contents/Resources"
chat_program "$bundle/Contents/MacOS" "$bundle/Contents/Resources"

# The icon, at every size Finder and the Dock ask for.
iconset=$(mktemp -d)/AppIcon.iconset
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    sips -z $size $size "$icon" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    [ $double -le 512 ] && sips -z $double $double "$icon" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$bundle/Contents/Resources/AppIcon.icns"
rm -rf "$(dirname "$iconset")"

# The app's URL schemes (its manifest's `schemes`), for macOS to open its
# links with it: CFBundleURLTypes, or nothing when it has none.
url_types() {
    [ ${#schemes[@]} -gt 0 ] || return 0
    local scheme list=
    for scheme in "${schemes[@]}"; do
        case $scheme in
            [a-z]*) ;;
            *) echo "\`$scheme\` is not a URL scheme" >&2; exit 1 ;;
        esac
        case $scheme in
            *[!a-z0-9+.-]*) echo "\`$scheme\` is not a URL scheme" >&2; exit 1 ;;
        esac
        list="$list<string>$scheme</string>"
    done
    printf '\n    <key>CFBundleURLTypes</key><array><dict><key>CFBundleURLName</key><string>%s</string><key>CFBundleURLSchemes</key><array>%s</array></dict></array>' "$id" "$list"
}
urls=$(url_types)
audio_usage=
if [ "$id" = dev.moonframe.app.moonwave ]; then
    audio_usage='
    <key>NSLocalNetworkUsageDescription</key><string>Find HEOS players and stream your selected music to the receiver.</string>'
    native="$bundle/Contents/Resources/payload/moonwave-audio"
    if [ ! -x "$native" ]; then
        echo "Build scripts/moonwave-audio/build.sh and set PAYLOAD to target/moonwave-audio/payload" >&2
        exit 1
    fi
    # The linked example runs from the build tree. The bundle carries its own engine.
    manifest="$bundle/Contents/Resources/bundle/app/providers/music/provider.toml"
    sed 's|^command .*|command = ["../../../../payload/moonwave-audio"]|' "$manifest" >"$manifest.tmp"
    mv "$manifest.tmp" "$manifest"
fi

# An app that ships the `location` provider: what macOS says as it asks.
location_usage=
if [ -n "$(find "$bundle/Contents/Resources" -path '*/providers/location/provider.toml' -print -quit)" ]; then
    location_usage="
    <key>NSLocationUsageDescription</key><string>$title uses where you are when its agent needs it, such as to start a trip from here.</string>
    <key>NSLocationWhenInUseUsageDescription</key><string>$title uses where you are when its agent needs it, such as to start a trip from here.</string>"
fi

# The same for one that ships `calendars`; macOS 13 reads the older key.
calendars_usage=
if [ -n "$(find "$bundle/Contents/Resources" -path '*/providers/calendars/provider.toml' -print -quit)" ]; then
    calendars_usage="
    <key>NSCalendarsFullAccessUsageDescription</key><string>$title shows your events in the windows you allow, and tells them to its agent when you allow that.</string>
    <key>NSCalendarsUsageDescription</key><string>$title shows your events in the windows you allow, and tells them to its agent when you allow that.</string>"
fi

cat > "$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$title</string>
    <key>CFBundleDisplayName</key><string>$title</string>
    <key>CFBundleIdentifier</key><string>$id</string>
    <key>CFBundleExecutable</key><string>$exe</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSCameraUsageDescription</key><string>Film Lab imports pictures from a camera you select.</string>
    <key>NSMicrophoneUsageDescription</key><string>$title listens only while you dictate or talk with a chat.</string>
    <key>NSSpeechRecognitionUsageDescription</key><string>$title turns what you dictate into text on this Mac.</string>$urls$audio_usage$location_usage$calendars_usage
</dict>
</plist>
PLIST

cp LICENSE "$bundle/Contents/Resources/LICENSE"

if [ -n "${MOONFRAME_STAGED_RESOURCES:-}" ]; then
    "$bundle/Contents/MacOS/$exe" --no-user --check
fi

codesign --force --deep --sign - "$bundle" 2>/dev/null
dist "$bundle"
echo "$bundle"
