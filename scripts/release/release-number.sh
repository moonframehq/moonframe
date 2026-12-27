#!/usr/bin/env bash
# Prints the number of the release of main's commit SHA: the Release
# workflow's (release.yml) run number, the third of every version. What is
# released outside that workflow takes it from there, so that all of them
# count together and a later merge always has the higher number.
set -euo pipefail
[[ $# == 1 && $1 =~ ^[0-9a-f]{40}$ ]] || { echo "usage: release-number.sh SHA" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
# The same push starts both, in no order.
for _ in {1..20}; do
    number=$("$here/gh-api.sh" "repos/$GITHUB_REPOSITORY/actions/workflows/release.yml/runs?head_sha=$1&branch=main" \
        --jq '[.workflow_runs[].run_number] | max // empty')
    if [[ $number =~ ^[1-9][0-9]*$ ]]; then
        echo "$number"
        exit 0
    fi
    sleep "${PAUSE:-15}"
done
echo "::error::the Release workflow has no run for $1" >&2
exit 1
