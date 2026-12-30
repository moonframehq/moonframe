# Worktree Workbench

Changes, files and a terminal beside every worktree chat in
[Simple](../../../apps/simple), so you can review diffs, edit code and run
commands in a worktree without leaving the chat.

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/worktree-workbench
```

## What it does

- Automatically opens in Simple's stage beside any active **worktree chat** — a
  local chat without a numbered window of its own (`chat-<id>`) whose folder
  matches a git worktree in `app.projects`. Numbered window chats (`window-*`)
  and chats outside project worktrees are left untouched.
- Shows a compact header with the repository name, branch, live diff counts
  (`diff-counts`) and a segmented switcher across three tabs:
  - **Changes** — mounts Simple's `git-workspace` for the worktree to review
    diffs, browse history, stage/unstage, commit, pull and push.
  - **Files** — mounts `project-window` for the worktree (or a clear notice if
    the Project Editor plugin is turned off in **Settings → Plugins**).
  - **Terminal** — mounts `terminal-workspace` scoped to the worktree folder,
    preserving shell tabs per worktree.
- Press the **×** button in the workbench header to dismiss it for that chat
  and focus on the conversation alone. Use the workbench icon in the bottom
  status bar to show or hide it again for that chat at any time.

## Access and permissions

- Asks for **no permissions**.
- Reads only `app.projects` and the chat list metadata (`id`, `cwd`, `owner`)
  from `app.chat` — never what is said in any chat.
- File edits and Git write actions stay inside Simple's own guarded
  `project-editor` and `git-workspace` mods.
- Both mods are guarded (`guarded = "package"` / `guarded = true`) so no
  external mod or generated window can switch tabs or toggle the workbench.
