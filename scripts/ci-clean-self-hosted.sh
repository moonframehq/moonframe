#!/usr/bin/env bash
# A self-hosted runner's checkout, cleaned like a fresh one but for `target/`,
# so the next build reuses what the last one compiled
# (docs/self-hosted-runners.md). Its .git was reset before checkout by the
# runner's job-start hook, scripts/ci-runner-job-started.sh, which also turns
# away everyone else's code. A runner whose hook is missing, or is not this
# checkout's copy, fails here, so the first members' job it takes shows it
# rather than it quietly taking a fork's work.
#
# Feature sets, profiles, targets, and every dependency version a branch ever
# built pile up in `target/`, so it is pruned before it fills the disk: once
# it passes three quarters of MOONFRAME_CI_TARGET_LIMIT_GB (default 60), or
# the disk has less than MOONFRAME_CI_MIN_FREE_GB (default 25) free for the
# build about to run, incremental caches go first, then what no build has
# read in MOONFRAME_CI_STALE_DAYS (default 3). Cargo rebuilds whatever it
# finds missing. Only when that is not enough is the whole directory dropped.
set -euo pipefail

# On a Mac shared with Sheprd's runner, herdr-gpui's install-job-slot.sh ends
# the hook with a wait for the Mac's one build slot. Those exact lines, and
# nothing else, may follow this checkout's copy.
shared_mac_hook() {
  cat scripts/ci-runner-job-started.sh
  printf '\n# Serialize jobs only after the repository checks above pass.\n/usr/bin/python3 -IS %q\n' \
    "$HOME/.local/bin/mf-job-slot.py"
}
hook=${ACTIONS_RUNNER_HOOK_JOB_STARTED:-}
if ! [[ -n $hook && -x $hook ]] ||
  ! { cmp -s "$hook" scripts/ci-runner-job-started.sh || cmp -s "$hook" <(shared_mac_hook); }; then
  echo "::error::This runner's job-start hook is missing or out of date: copy scripts/ci-runner-job-started.sh onto it and name the copy in ACTIONS_RUNNER_HOOK_JOB_STARTED (docs/self-hosted-runners.md)." >&2
  exit 1
fi

# Runner service updates can replace .path, hiding the toolchain the VM's
# setup installed. GITHUB_PATH applies to all later steps in this job.
cargo_bin="${CARGO_HOME:-$HOME/.cargo}/bin"
if [[ -n "${GITHUB_PATH:-}" && -x "$cargo_bin/rustup" ]] && ! command -v rustup >/dev/null; then
  printf '%s\n' "$cargo_bin" >> "$GITHUB_PATH"
fi
# The same loss hides Homebrew's Python; scripts/ci needs 3.11 or later, and
# the one macOS brings is 3.9.
brew_bin=/opt/homebrew/bin
if [[ -n "${GITHUB_PATH:-}" && -x "$brew_bin/python3" ]] &&
  ! python3 -c 'import sys; sys.exit(sys.version_info < (3, 11))' 2>/dev/null; then
  printf '%s\n' "$brew_bin" >> "$GITHUB_PATH"
fi

git clean -ffdx -e /target/
git reset --hard --quiet HEAD

# RUSTC_WRAPPER sends compilers through sccache, whose server does not start
# while the shared cache is unreachable: then every build fails before its
# first crate. Compile an empty crate, and when only the wrapper is in the way,
# build this job without it: slower, but it says something about the code. An
# empty value also overrides a wrapper named in Cargo's own configuration.
if [[ -n "${GITHUB_ENV:-}" ]]; then
  probe=$(mktemp -d)
  trap 'rm -rf "$probe"' EXIT
  mkdir "$probe/src"
  : > "$probe/src/lib.rs"
  printf '[package]\nname = "probe"\nversion = "0.0.0"\nedition = "2024"\n[workspace]\n' > "$probe/Cargo.toml"
  compiles() {
    PATH="$cargo_bin:$PATH" CARGO_TARGET_DIR="$probe/target" \
      cargo check --quiet --offline --manifest-path "$probe/Cargo.toml"
  }
  # ci-sccache-wrap.sh compiles without a cache that does not answer, so the
  # crate builds and only the file it leaves tells. Drop an earlier job's.
  unanswered="${TMPDIR:-/tmp}/sccache-wrap-down-$(id -u)"
  rm -f "$unanswered"
  if ! refusal=$(compiles 2>&1) && RUSTC_WRAPPER='' compiles >/dev/null 2>&1; then
    printf 'RUSTC_WRAPPER=\n' >> "$GITHUB_ENV"
    printf '%s\n' "$refusal"
    echo "::warning::The compiler cache on ${RUNNER_NAME:-this runner} is down, so this job builds without it (docs/self-hosted-runners.md)."
  elif [[ -e "$unanswered" ]]; then
    echo "::warning::${RUNNER_NAME:-This runner} cannot reach the compiler cache, so this job builds without it until it answers (docs/self-hosted-runners.md)."
  fi
fi

number() {
  [[ "$2" =~ ^[0-9]+$ ]] || { echo "$1 must be a whole number" >&2; exit 1; }
  echo "$2"
}
limit_gb=$(number MOONFRAME_CI_TARGET_LIMIT_GB "${MOONFRAME_CI_TARGET_LIMIT_GB:-60}")
min_free_gb=$(number MOONFRAME_CI_MIN_FREE_GB "${MOONFRAME_CI_MIN_FREE_GB:-25}")
stale_days=$(number MOONFRAME_CI_STALE_DAYS "${MOONFRAME_CI_STALE_DAYS:-3}")

[[ -d target ]] || exit 0
gb() { echo "$(($1 / 1048576))"; }
used_kb() { du -sk target | cut -f1; }
free_kb() { df -Pk . | awk 'NR == 2 { print $4 }'; }
over() {
  local used free
  used=$(used_kb)
  free=$(free_kb)
  (( used > $1 * 1048576 || free < min_free_gb * 1048576 ))
}
report() { echo "target/ $(gb "$(used_kb)") GB, $(gb "$(free_kb)") GB free: $1"; }

over $((limit_gb * 3 / 4)) || exit 0
report "pruning"
# Incremental caches only speed up rebuilding the workspace's own crates.
find target -type d -name incremental -prune -exec rm -rf {} +
over $((limit_gb * 3 / 4)) || { report "dropped incremental caches"; exit 0; }
# Reading a file updates its access time (at most daily on Linux's relatime),
# so these are artifacts of dependency versions, features, and branches no
# build has used for days. Never delete single files inside build/ or
# .fingerprint/ (build scripts copy crate files with old timestamps into
# out/): remove a stale build/<unit> directory with its .fingerprint/<unit>.
while IFS= read -r -d '' stamp; do
  unit_dir=$(dirname "$stamp")
  profile_dir=$(dirname "$(dirname "$unit_dir")")
  rm -rf "$unit_dir" "$profile_dir/.fingerprint/$(basename "$unit_dir")"
done < <(find target \( -path '*/build/*/invoked.timestamp' -o -path '*/build/*/build-script-*' \) -not -path '*/build/*/out/*' -type f -atime "+$stale_days" -print0)
find target \( -path '*/build' -o -path '*/.fingerprint' \) -prune -o -type f -atime "+$stale_days" -exec rm -f {} +
find target -mindepth 1 -not -path '*/build/*' -not -path '*/.fingerprint/*' -type d -empty -delete
over "$limit_gb" || { report "dropped what no build read in $stale_days days"; exit 0; }
rm -rf target
echo "target/ removed: still over ${limit_gb} GB, or under ${min_free_gb} GB free"
