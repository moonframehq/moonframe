#!/usr/bin/env bash
# Waits for CI on main's commit SHA to pass, or for its job JOB, one that says
# whether some of the others did. Prints passed=true, or for a push whose CI
# failed or gave way to a newer merge's, passed=false: that merge's release
# ships both. For a release by hand, a cancelled CI run is re-run once, and one
# that failed is an error.
set -euo pipefail
[[ $# == 1 || $# == 2 ]] || { echo "usage: wait-for-ci.sh SHA [JOB]" >&2; exit 2; }
sha=$1
job=${2:-}
here=$(cd "$(dirname "$0")" && pwd)
runs="repos/$GITHUB_REPOSITORY/actions"

rerun=false
while :; do
    read -r id status conclusion < <("$here/gh-api.sh" "$runs/workflows/ci.yml/runs?head_sha=$sha&branch=main&event=push" \
        --jq '.workflow_runs | sort_by(.run_number) | last | if . == null then "- missing -" else "\(.id) \(.status) \(.conclusion // "-")" end')
    if [[ -n $job && $id != - && "$status $conclusion" != "completed success" ]]; then
        # Of the run's latest attempt. Missing until the jobs it needs are done.
        answer=$("$here/gh-api.sh" --paginate "$runs/runs/$id/jobs?per_page=100" \
            --jq ".jobs[] | select(.name == \"$job\" and .status == \"completed\") | .conclusion")
        # Skipped or cancelled, it says nothing the run does not: a run that was
        # cancelled can be re-run.
        case "$answer" in
            success) status=completed; conclusion=success ;;
            failure) [[ $status == completed ]] || { status=completed; conclusion=failure; } ;;
        esac
    fi
    echo "CI${job:+, $job}: $status $conclusion" >&2
    case "$status $conclusion" in
        "completed success") echo "passed=true"; exit 0 ;;
        completed*)
            if [[ $GITHUB_EVENT_NAME == push ]]; then
                echo "::notice::Not released: CI on $sha ended $conclusion" >&2
                echo "passed=false"
                exit 0
            elif [[ $conclusion == cancelled && $rerun == false ]]; then
                echo "Re-running cancelled CI run $id" >&2
                # The release's other wait may have just done so, and GitHub
                # refuses the second. If CI did not start, the next look says so.
                gh api -X POST "$runs/runs/$id/rerun" --silent || true
                rerun=true
            else
                echo "::error::CI on $sha ended $conclusion" >&2
                exit 1
            fi ;;
    esac
    sleep 30
done
