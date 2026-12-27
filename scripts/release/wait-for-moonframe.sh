#!/usr/bin/env bash
# Waits for the Release workflow's run NUMBER to put Moonframe VERSION in
# production. Prints released=true, or released=false for a run that ended
# without: it failed, or gave way to a newer merge's, whose own apps follow it.
set -euo pipefail
[[ $# == 2 ]] || { echo "usage: wait-for-moonframe.sh NUMBER VERSION" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
repo="repos/$GITHUB_REPOSITORY"

while :; do
    # The run first: one that ends in between has released by the second look.
    status=$("$here/gh-api.sh" "$repo/actions/workflows/release.yml/runs?branch=main&per_page=100" \
        --jq ".workflow_runs[] | select(.run_number == $1) | .status")
    released=$("$here/gh-api.sh" "$repo/releases?per_page=100" \
        --jq ".[] | select(.tag_name == \"v$2\" and ((.draft or .prerelease) | not)) | .tag_name")
    echo "Release $1: ${status:-missing}; in production: ${released:-not yet}" >&2
    if [[ -n $released ]]; then
        echo "released=true"
        exit 0
    elif [[ $status == completed ]]; then
        echo "::notice::Release $1 ended without Moonframe $2 in production" >&2
        echo "released=false"
        exit 0
    fi
    sleep 60
done
