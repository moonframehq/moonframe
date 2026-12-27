#!/usr/bin/env bash
# Waits until each earlier run of CI on main has what Moonframe is released on:
# its `Moonframe passed` job has ended, whatever it said, or the run has. What
# is left of that run then, its slow tests and the products', goes on beside
# this one. Run by the `Changes` job, which only one push's run has at a time
# and a newer push's takes over, so a run that has not finished it is not ahead
# of this one, and not waited for.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
runs="repos/$GITHUB_REPOSITORY/actions"

while :; do
    # By their status, not their age: a run started again keeps its first date.
    # GitHub calls one queued while any of its jobs waits for a runner, and it
    # may go from either to the other between two questions: hence the third.
    earlier=
    for status in in_progress queued in_progress; do
        found=$("$here/release/gh-api.sh" "$runs/workflows/ci.yml/runs?branch=main&event=push&per_page=100&status=$status" \
            --jq ".workflow_runs[] | select(.run_number < $GITHUB_RUN_NUMBER) | .id")
        earlier+=" $found"
    done
    ahead=
    for id in $(tr ' ' '\n' <<<"$earlier" | sort -u); do
        ended=$("$here/release/gh-api.sh" --paginate "$runs/runs/$id/jobs?per_page=100" \
            --jq '.jobs[] | select(.status == "completed") | .name')
        if grep -qx "Changes" <<<"$ended" && ! grep -qx "Moonframe passed" <<<"$ended"; then
            ahead=$id
        fi
    done
    [[ -n $ahead ]] || exit 0
    echo "Waiting for run $ahead"
    sleep 60
done
