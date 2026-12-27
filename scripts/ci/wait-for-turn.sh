#!/usr/bin/env bash
# Waits until each earlier run of CI on main has what Moonframe is released on:
# its `Moonframe passed` job has ended, whatever it said, or the run has. What
# is left of that run then, its slow tests and the products', goes on beside
# this one. Run by the `Changes` job, which only one push's run has at a time,
# so a run that has not had it yet is behind this one, and not waited for.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
runs="repos/$GITHUB_REPOSITORY/actions"

while :; do
    earlier=$("$here/release/gh-api.sh" "$runs/workflows/ci.yml/runs?branch=main&event=push&per_page=50" \
        --jq ".workflow_runs[] | select(.run_number < $GITHUB_RUN_NUMBER and .status != \"completed\") | .id")
    ahead=
    for id in $earlier; do
        ended=$("$here/release/gh-api.sh" --paginate "$runs/runs/$id/jobs?per_page=100" \
            --jq '.jobs[] | select(.status == "completed") | .name')
        if grep -qx "Changes" <<<"$ended" && ! grep -qx "Moonframe passed" <<<"$ended"; then
            ahead=$id
        fi
    done
    [[ -n $ahead ]] || exit 0
    echo "Waiting for run $ahead"
    sleep 30
done
