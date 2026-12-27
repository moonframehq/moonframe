#!/usr/bin/env bash
# Commits each RENDERED_CASK (render-cask.sh, render-app-casks.py), named
# TOKEN.rb, as Casks/TOKEN.rb in moonframehq/homebrew-tap, in one commit,
# through that repository's Moonframe deploy key in HOMEBREW_TAP_SSH_KEY.
# Refuses to go back to an older version, and to change a version already in
# the tap. With --newest it leaves such a cask as it is instead: an app also
# goes out alone, so its release may have overtaken the one of them all.
set +x
set -euo pipefail
fail() { echo "update-homebrew.sh: $*" >&2; exit 1; }
newest_wins=false
if [[ ${1:-} == --newest ]]; then
    newest_wins=true
    shift
fi
[[ $# -ge 2 ]] || { echo "usage: update-homebrew.sh [--newest] VERSION RENDERED_CASK..." >&2; exit 2; }
version=$1
shift
[[ $version =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)$ ]] || fail "not a release version: '$version'"
for cask in "$@"; do
    [[ -f $cask && ! -L $cask && -s $cask ]] || fail "$cask must be a non-empty regular file"
    [[ $(basename -- "$cask") =~ ^[a-z0-9-]+\.rb$ ]] || fail "$cask is not named TOKEN.rb"
    grep -Fxq "  version \"$version\"" "$cask" || fail "$cask is not version $version"
done
[[ -n ${HOMEBREW_TAP_SSH_KEY:-} ]] || fail "HOMEBREW_TAP_SSH_KEY is required"

umask 077
tmp=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/moonframe-tap.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
printf '%s\n' "$HOMEBREW_TAP_SSH_KEY" > "$tmp/key"
unset HOMEBREW_TAP_SSH_KEY
# With GH_TOKEN, ask as this workflow: GitHub refuses unauthenticated calls
# from a runner's shared address once others have spent its hourly share.
# The header goes through a file so the token stays out of curl's arguments.
: > "$tmp/headers"
if [[ -n ${GH_TOKEN:-} ]]; then
    printf 'Authorization: Bearer %s\n' "$GH_TOKEN" > "$tmp/headers"
fi
unset GH_TOKEN
# Trust GitHub's SSH host keys as published over HTTPS, never ssh-keyscan.
curl --fail --silent --show-error --proto '=https' --tlsv1.2 \
    --retry 3 --retry-all-errors --header "@$tmp/headers" \
    --connect-timeout 15 --max-time 60 https://api.github.com/meta |
    jq -er '.ssh_keys | select(type == "array" and length > 0) | .[] | "github.com " + .' \
        > "$tmp/known_hosts"
export GIT_SSH_COMMAND="ssh -F /dev/null -i '$tmp/key' -o IdentitiesOnly=yes -o IdentityAgent=none -o BatchMode=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile='$tmp/known_hosts' -o GlobalKnownHostsFile=/dev/null"
export GIT_TERMINAL_PROMPT=0
# Several releases may end at once: the one whose push the tap refuses, as
# another's came first, starts over from what that one left.
for attempt in 1 2 3 4 5; do
    rm -rf -- "$tmp/tap"
    git -c core.hooksPath=/dev/null clone --quiet --depth=1 --single-branch \
        git@github.com:moonframehq/homebrew-tap.git "$tmp/tap"
    branch=$(git -C "$tmp/tap" symbolic-ref --short HEAD)
    git check-ref-format "refs/heads/$branch"
    [[ ! -L $tmp/tap/Casks ]] || fail "refusing a symlinked cask path"
    mkdir -p "$tmp/tap/Casks"
    changed=()
    for cask in "$@"; do
        name=$(basename -- "$cask")
        target=$tmp/tap/Casks/$name
        [[ ! -L $target ]] || fail "refusing a symlinked cask path"
        if [[ -e $target ]]; then
            [[ -f $target ]] || fail "Casks/$name is not a regular file"
            # Read only a literal version line; never evaluate the tap's Ruby.
            line=$(grep -E '^[[:blank:]]*version[[:blank:]]' "$target") || fail "Casks/$name has no version"
            [[ $line =~ ^[[:blank:]]*version[[:blank:]]+\"([0-9]+)\.([0-9]+)\.([0-9]+)\"[[:blank:]]*$ ]] \
                || fail "Casks/$name has a malformed version: $line"
            current="${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.${BASH_REMATCH[3]}"
            newest=$(printf '%s\n%s\n' "$current" "$version" | sort -t. -k1,1n -k2,2n -k3,3n | tail -1)
            if [[ $newest_wins == true && $newest == "$current" ]]; then
                echo "Casks/$name is already at $current"
                continue
            fi
            if [[ $current == "$version" ]]; then
                cmp -s -- "$cask" "$target" || fail "the tap already has $name $version with other content; release a new version"
                echo "Casks/$name is already at $version"
                continue
            fi
            [[ $newest == "$version" ]] || fail "refusing to take $name back from $current to $version"
        fi
        cp -- "$cask" "$target"
        git -C "$tmp/tap" add -- "Casks/$name"
        changed+=("${name%.rb}")
    done
    [[ ${#changed[@]} -gt 0 ]] || exit 0
    export GIT_AUTHOR_NAME='Moonframe release'
    export GIT_AUTHOR_EMAIL='41898282+github-actions[bot]@users.noreply.github.com'
    export GIT_COMMITTER_NAME=$GIT_AUTHOR_NAME GIT_COMMITTER_EMAIL=$GIT_AUTHOR_EMAIL
    git -C "$tmp/tap" -c core.hooksPath=/dev/null -c commit.gpgSign=false \
        commit --quiet -m "${changed[*]} $version"
    if git -C "$tmp/tap" -c core.hooksPath=/dev/null push --quiet origin "HEAD:refs/heads/$branch"; then
        echo "Casks now at $version: ${changed[*]}"
        exit 0
    fi
    echo "the push failed (attempt $attempt of 5)" >&2
    sleep $((attempt * 3))
done
fail "could not push to the tap"
