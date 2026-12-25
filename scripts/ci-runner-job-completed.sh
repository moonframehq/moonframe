#!/usr/bin/env bash
# The job-completed hook of our self-hosted runners (docs/self-hosted-runners.md):
# a copy of this file lives on each runner, outside its work directory, and
# its .env names it in ACTIONS_RUNNER_HOOK_JOB_COMPLETED. It runs after every
# job, from the runner's own disk, and never runs anything from the checkout.
#
# The VMs are shared with another organization's runner, whose jobs need disk
# too, so once a job ends with the VM short of space this checkout's build
# gives some back: incremental caches first, then the whole `target/` if the
# disk is still under MOONFRAME_CI_AFTER_FREE_GB (default 25) free. The
# job-start cleanup (scripts/ci-clean-self-hosted.sh) prunes it more finely
# before the next build. Dropping target/ is cheap where the runner has a
# warm sccache (RUSTC_WRAPPER): a clean moonframe-app build measured 98 s
# against 378 s without it. Housekeeping never fails the job it follows.
set -uo pipefail

threshold=${MOONFRAME_CI_AFTER_FREE_GB:-25}
[[ $threshold =~ ^[0-9]+$ ]] || { echo "MOONFRAME_CI_AFTER_FREE_GB must be a whole number" >&2; exit 0; }
target=${GITHUB_WORKSPACE:-}/target
[[ -n ${GITHUB_WORKSPACE:-} && -d $target && ! -L $target ]] || exit 0

free_kb() { df -Pk "$GITHUB_WORKSPACE" | awk 'NR == 2 { print $4 }'; }
low() {
  local kb
  kb=$(free_kb) || return 1
  [[ $kb =~ ^[0-9]+$ ]] || return 1
  (( 10#$kb < 10#$threshold * 1048576 ))
}
report() {
  local kb
  kb=$(free_kb) || kb=
  if [[ $kb =~ ^[0-9]+$ ]]; then
    echo "Under ${threshold} GB free after the job: $1 ($(( 10#$kb / 1048576 )) GB free now)"
  else
    echo "Under ${threshold} GB free after the job: $1"
  fi
}

low || exit 0
find "$target" -type d -name incremental -prune -exec rm -rf {} + 2>/dev/null
low || { report "dropped target/'s incremental caches"; exit 0; }
rm -rf "$target"
report "removed target/"
exit 0
