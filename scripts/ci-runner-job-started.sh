#!/usr/bin/env bash
# The job-start hook of our self-hosted runners (docs/self-hosted-runners.md):
# a copy of this file lives on each runner, outside its work directory, and
# its .env names it in ACTIONS_RUNNER_HOOK_JOB_STARTED. It runs before every
# job, before any step, from the runner's own disk.
#
# 1. Only members' code runs here. ci.yml sends only members' code to these
#    runners, but a fork's pull request runs the fork's own copy of ci.yml,
#    which can name these runners' labels. So the rule is applied again here,
#    from the event itself: a push or a manual run (both need write access),
#    or a pull request from a branch of this repository that the owner, a
#    member, or a collaborator opened. Anything else fails the job.
# 2. Nothing an earlier job left in the checkout's .git runs. Jobs keep the
#    checkout (for target/), and actions/checkout runs Git in it before any
#    step could clean it, so hooks and settings such as core.fsmonitor or
#    core.sshCommand planted there would run in this job. Hooks are removed
#    and the settings rewritten to the origin's URL alone.
set -euo pipefail

reject() {
  echo "::error::This runner takes members' code only, not $1 (docs/self-hosted-runners.md)." >&2
  exit 1
}

case ${GITHUB_EVENT_NAME:?} in
  push | workflow_dispatch) ;;
  pull_request)
    jq -e --arg repo "${GITHUB_REPOSITORY:?}" '.pull_request
      | .head.repo.full_name == $repo and .user.type != "Bot"
        and (.author_association | IN("OWNER", "MEMBER", "COLLABORATOR"))' \
      "${GITHUB_EVENT_PATH:?}" >/dev/null || reject "this pull request"
    ;;
  *) reject "a $GITHUB_EVENT_NAME event" ;;
esac

git_dir=${GITHUB_WORKSPACE:?}/.git
if [[ -L $git_dir || -e $git_dir && ! -d $git_dir ]]; then
  # A link or a gitdir file points elsewhere: checkout starts afresh.
  rm -rf "$git_dir"
elif [[ -d $git_dir ]]; then
  # Read and written as plain files (`-C /`), never as a repository.
  url=$(git -C / config --file "$git_dir/config" remote.origin.url || true)
  rm -rf "$git_dir/hooks" "$git_dir/config.worktree"
  printf '[core]\n\trepositoryformatversion = 0\n\tbare = false\n' > "$git_dir/config"
  [[ -z $url ]] || git -C / config --file "$git_dir/config" remote.origin.url "$url"
fi
