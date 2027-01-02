#!/usr/bin/env bash
# Bundled apps on the newest Moonframe in production, for a release of one alone
# (release-app.yml) or of them all (release-bundled-apps.yml): nothing of
# Moonframe's is built, or changed.
#
#   released-app.sh check APP              its types, that it loads, and that its plugins install
#   released-app.sh package APP VERSION OUT_DIR [TAG]
#   released-app.sh package-all OUT_DIR TAG
#
# Both are made from Moonframe's published package for this platform, verified
# as a user would. `package-all` takes a checkout of TAG's own commit, and its
# version. One app is made in a tree in target/released-app: that release's
# commit, with this checkout's app, the packages and plugins it names, and the
# scripts that package it. The app states VERSION itself there, as its
# executable says the version of the Moonframe it came with. TAG names that
# Moonframe, so that every platform's is on the same one;
# target/released-app/version says which it was. Needs every tag, and GH_TOKEN.
set -euo pipefail
usage() { echo "usage: released-app.sh check APP | package APP VERSION OUT_DIR [TAG] | package-all OUT_DIR TAG" >&2; exit 2; }
[[ $# -ge 2 ]] || usage
what=$1
app=$2
case "$what $#" in
    "check 2") ;;
    "package 4" | "package 5")
        version=$3
        [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "not a release version: $version" >&2; exit 2; }
        mkdir -p "$4"
        out=$(cd "$4" && pwd)
        ;;
    "package-all 3")
        app="every app"
        mkdir -p "$2"
        out=$(cd "$2" && pwd)
        ;;
    *) usage ;;
esac
repo=${GITHUB_REPOSITORY:-moonframehq/moonframe}
python=$(command -v python3 || command -v python)

if [[ $what == package-all ]]; then
    tag=$3
else
    folder=$("$python" -B scripts/profiles.py find "$app" | tr -d '\r')
    parts=$("$python" -B scripts/release/apps.py parts "$app" | tr -d '\r')
    tag=${5:-$(scripts/release/gh-api.sh --paginate "repos/$repo/releases?per_page=100" \
    --jq '.[] | select((.draft or .prerelease) | not) | .tag_name' |
    grep -xE 'v[0-9]+\.[0-9]+\.[0-9]+' | sort -V | tail -n 1)}
fi
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "no Moonframe in production: '$tag'" >&2; exit 1; }
echo "$app on Moonframe $tag" >&2

work=target/released-app
[[ ! -e $work/tree ]] || git worktree remove --force "$work/tree"
rm -rf -- "$work"
mkdir -p "$work/download" "$work/moonframe"
echo "${tag#v}" > "$work/version"

case $(uname -s) in
    Darwin) file=Moonframe-${tag#v}-universal-apple-darwin.dmg ;;
    Linux) file=Moonframe-${tag#v}-$(uname -m)-unknown-linux-gnu.tar.gz ;;
    *) file=Moonframe-${tag#v}-x86_64-pc-windows-msvc.zip ;;
esac
gh release download "$tag" --repo "$repo" --dir "$work/download" --pattern "$file"
gh attestation verify "$work/download/$file" --repo "$repo" \
    --signer-workflow "$repo/.github/workflows/release.yml" \
    --source-ref refs/heads/main --source-digest "$(git rev-parse "$tag^{commit}")" >&2
case $file in
    *.dmg)
        mkdir "$work/mount"
        hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/mount" "$work/download/$file"
        cp -R "$work/mount/Moonframe.app" "$work/moonframe/"
        hdiutil detach -quiet "$work/mount" || hdiutil detach -quiet -force "$work/mount"
        binary=$work/moonframe/Moonframe.app/Contents/MacOS/moonframe
        built=$work/moonframe/Moonframe.app/Contents/Resources/app
        ;;
    *.tar.gz)
        tar -xzf "$work/download/$file" -C "$work/moonframe" --strip-components=1
        binary=$work/moonframe/moonframe
        built=$work/moonframe/app
        ;;
    *)
        "$python" -c 'import shutil, sys; shutil.unpack_archive(sys.argv[1], sys.argv[2])' \
            "$work/download/$file" "$work/moonframe"
        binary=$work/moonframe/${file%.zip}/moonframe.exe
        built=$work/moonframe/${file%.zip}/app
        ;;
esac
[[ -x $binary && -d $built ]] || { echo "$file does not hold Moonframe" >&2; exit 1; }
# What Simple makes Mac apps from. A Moonframe from before it has none, and
# Simple on it does not offer to.
player=moonframe-player-${tag#v}-universal-apple-darwin
if [[ $(uname -s) == Darwin && ( $app == simple && $what == package || $what == package-all ) ]]; then
    assets=$(gh release view "$tag" --repo "$repo" --json assets --jq '.assets[].name')
    if grep -qxF "$player" <<<"$assets"; then
        gh release download "$tag" --repo "$repo" --dir "$work/download" --pattern "$player"
        gh attestation verify "$work/download/$player" --repo "$repo" \
            --signer-workflow "$repo/.github/workflows/release.yml" \
            --source-ref refs/heads/main --source-digest "$(git rev-parse "$tag^{commit}")" >&2
        export MOONFRAME_PLAYER=$PWD/$work/download/$player
    elif [[ $what == package-all ]]; then
        echo "$tag has no $player" >&2
        exit 1
    fi
fi
binary=$PWD/$binary
built=$PWD/$built

if [[ $what == package-all ]]; then
    [[ $(git rev-parse HEAD) == "$(git rev-parse "$tag^{commit}")" ]] || { echo "check out $tag first" >&2; exit 1; }
    "$python" -B scripts/release/stamp-version.py "${tag##*.}"
    [[ v$(scripts/release/version.sh) == "$tag" ]] || { echo "this commit's version is not $tag's" >&2; exit 1; }
    BUILT_APP=$built scripts/release/package-apps.sh "$out" "$binary"
    exit
fi

git worktree add --quiet --detach "$work/tree" "$tag"
while read -r path; do
    rm -rf -- "$work/tree/$path"
    mkdir -p "$(dirname "$work/tree/$path")"
    cp -R "$path" "$work/tree/$path"
done <<<"$parts"$'\nscripts\nassets'
cd "$work/tree"

if [[ $what == check ]]; then
    lsp=$(scripts/setup-luau-lsp.sh)
    "$python" -I scripts/luau-types.py "$lsp" "$folder"
    user=$(mktemp -d)
    "$binary" --user "$user" app link "$folder" --yes
    "$binary" --user "$user" --profile "$app" --check
    # That does not read the plugins it only offers: one that needs a newer
    # Moonframe would be listed, and refuse to install.
    plugins=$(mktemp -d)
    while read -r path; do
        # Nor the shell of the apps Simple makes, which is no plugin.
        [[ $path == "$folder" || $path == apps/simple-player ]] ||
            "$binary" --user "$plugins" mod link "$path" --yes </dev/null
    done <<<"$parts"
    exit
fi

"$python" - "$folder/moonframe.toml" "$version" <<'PYTHON'
import re, sys
path, version = sys.argv[1:]
with open(path, encoding="utf-8", newline="") as file:
    text = file.read()
head, table, rest = ("\n" + text).partition("\n[app]\n")
own, following, others = rest.partition("\n[")
own = re.sub(r"(?m)^version\s*=.*\n?", "", own)
if not table:
    raise SystemExit(f"{path}: no [app] table")
with open(path, "w", encoding="utf-8", newline="") as file:
    file.write((head + table + f'version = "{version}"\n' + own + following + others)[1:])
PYTHON
# Only a provider of its own is ever compiled.
while read -r path; do
    if compgen -G "$path/providers/*/Cargo.toml" >/dev/null; then
        rustup toolchain install --no-self-update
        break
    fi
done <<<"$parts"
APPS=$app BUILT_APP=$built scripts/release/package-apps.sh "$out" "$binary"
