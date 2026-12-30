# GitHub PR

Pull request status, CI checks, review state, merge flow, and open PR overview for the active worktree in Simple's right panel.

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/github-pr
```

## What it shows

- **Current branch PR**: PR number, title, state badge (`Draft`, `Open`, `Merged`, `Closed`), `head -> base` branches, diff counts, mergeability / conflict status, and review decision (`Approved`, `Changes requested`, `Review required`).
- **CI checks**: Each check or commit status row (failed first, then running, then passed) with links that open in your browser.
- **Quick actions**:
  - **Refresh**: Explicit manual refresh (the provider never polls in the background while idle).
  - **Fix CI**: Shown when checks fail; drops a prompt naming the failing checks into the chat box via `chats.suggest` (never auto-sends).
  - **Merge `<base>`**: Shown when the PR is behind or has merge conflicts; drops a merge-and-resolve prompt into the chat box via `chats.suggest`.
  - **Open on GitHub**: Opens the PR in your browser.
  - **Merge PR**: Two-step inline confirmation (with Squash, Merge, or Rebase), enabled only when checks pass and the PR is mergeable, with an **Open on GitHub** fallback if `gh` merge cannot complete.
- **No PR yet**: When the active worktree branch has no PR, offers a button that suggests committing, pushing, and opening a PR in the chat box.
- **Your other open PRs**: Collapsible list of your other open PRs in the same repository so you can spot parallel PRs at a glance.

## Requirements

- [GitHub CLI (`gh`)](https://cli.github.com) installed and signed in (`gh auth login`).
- `python3` available on `PATH`.

## Permissions and access

- **`chats.suggest`**: Puts suggested prompts (open PR, fix CI, merge base branch) into the active chat's message box for you to review and send. It never sends messages automatically.
- **Process provider (`github-pr`)**: Starts on demand only when a worktree chat is active, stays idle between explicit refreshes and worktree switches, and runs `gh` with argument arrays (never a shell) inside validated git worktree directories.

## Testing

```sh
just test-plugins github-pr
python3 -B -m unittest discover -s examples/plugins/github-pr/tests
```
