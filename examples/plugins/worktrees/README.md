# Worktrees

Your repositories' worktrees in a sidebar in [Simple](../../../apps/simple), each
with the chat at work in it.

It ships with Simple, off. Turn it on in **Settings… → Plugins**, or, from a
checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/worktrees
```

- **Repository** keeps every row in place, under its repository. **Status** puts
  what needs you first, whatever the repository; the number on it counts those,
  from either side.
- Click a worktree to open its chat, or to start one there if it has none. The
  pencil under the pointer starts another, and a right click lists them all.
- A chat in a worktree works on its files and has no window of its own. Until you
  send, its name shows over the box and nothing runs; press its × to chat without it.
- **+** beside a repository asks for a branch and adds a worktree in
  `~/.moonframe/worktrees`, from what the main checkout has out.
- The gear in **Plugins…** picks how a state is drawn (dots, solid, outline or
  tiles), holds the marks still, and adds a bar at the edge of rows.

It shows the repositories in `~/code`, `~/dev`, `~/src`, `~/Projects` and
`~/work`, and Sheprd's worktrees. Only Simple's own chats show in them, not
agents running elsewhere. The lines are those not committed yet.

It asks for no permission: it sees the list of chats, not what is said in them.
Simple starts the chats and adds the worktrees, as you press the button.

It is Luau only: `mods/worktrees` is the sidebar, `mods/worktrees-settings` its
page, `components/worktree-list` finds which chat is in which worktree, and
`components/worktree-mark` draws a state.
