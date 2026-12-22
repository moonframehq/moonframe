# Simple

A small chat for a quick idea. Ask a question and it stays a chat; ask for a
road trip or a new project and the agent builds the window you need beside it.

```sh
moonframe app link examples/simple
moonframe --profile simple
```

It needs Sheprd (its `sheprd-acp` runs the chats) and an agent, such as
Claude Code, signed in.

- Each chat has a number, and its window is the mod `window-<number>` its
  agent writes in `~/.config/moonframe/profiles/simple/mods`. It reloads as it
  is saved. The chat is the shell's own, so a window that breaks never takes
  away the means to mend it.
- The brief the agent gets with the first prompt is in
  `components/simple-chat.luau`.
- Ready-made windows: `trip-map` (stops, routes, times) and `project-window`
  (files, code, a shell). For anything else the agent uses the catalogue.
- The agent guesses where you are from the time zone, and says so.

| Keys | |
| --- | --- |
| Cmd-N | New chat |
| Cmd-Y | Earlier chats, each with the icon of its window |
| Cmd-\ | Only the chat |
| Shift-Cmd-N | New window |
