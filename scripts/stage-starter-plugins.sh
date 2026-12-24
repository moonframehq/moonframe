#!/usr/bin/env bash
# Stages the starter app's optional plugins listed in app/plugins.toml into
# OUT (e.g. Moonframe.app/Contents/Resources/plugins or <archive>/plugins),
# prebuilding any Wasm providers via scripts/stage-app.sh.
set -euo pipefail

out=${1:?usage: stage-starter-plugins.sh OUT}
[ -f app/plugins.toml ] || exit 0

while IFS= read -r rel; do
    [ -n "$rel" ] || continue
    plugin="app/$rel"
    [ -d "$plugin" ] || { echo "starter plugin not found: $plugin" >&2; exit 1; }
    staged="$out/$(basename "$plugin")"
    if [ -e "$staged" ]; then
        echo "two starter plugins are named \`$(basename "$plugin")\`; a bundle needs distinct names" >&2
        exit 1
    fi
    scripts/stage-app.sh "$staged" "$plugin" >/dev/null
done < <(sed -n 's/^[[:space:]]*"\([^"]*\)"[[:space:]]*,\{0,1\}[[:space:]]*$/\1/p' app/plugins.toml)

[ ! -d "$out" ] || find "$out" -name .git -prune -exec rm -rf {} +
