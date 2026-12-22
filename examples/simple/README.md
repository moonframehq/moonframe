# Simple

A small chat for a quick idea. Ask a question and it stays a chat; ask for a
road trip or a new project and the agent builds the window you need beside it.

```sh
moonframe app link examples/simple
moonframe --profile simple
```

It needs Sheprd (its `sheprd-acp` runs the chats) and an agent, such as
Claude Code, signed in.

- It opens as a launcher, on a new chat, and grows as you send, open a menu
  or write more than a line. Earlier chats are under Cmd-Y.
- Each chat has a number, and its window is the mod `window-<number>` its
  agent writes in `~/.config/moonframe/profiles/simple/mods`. It reloads as it
  is saved. The chat is the shell's own, so a window that breaks never takes
  away the means to mend it.
- The brief the agent gets with the first prompt is in
  `components/simple-chat.luau`.
- A new chat starts in the agent's mode that asks before it acts; Claude's
  do whatever its own settings say (`asks` in `providers/chat`). Pick
  another in the line under the box; the shield beside it says whether
  requests are asked or allowed without asking.
  Its own window an agent changes without asking (`builds` there): Luau
  files in that window's folder, and the command that checks them.
- The windows are the agent's code, so they can't start agents or type in the
  chat: the shell is `guarded`, and so is the project editor, which saves
  files.
- Ready-made windows: `trip-map` (stops, routes, times) and `project-window`
  (files, a code editor that saves as you leave a file, a shell). For anything
  else the agent uses the catalogue.
- When where you are matters, the agent calls `user_location` and macOS asks
  you the first time. macOS answers only an app bundle: `just bundle-app
  simple`, then open `target/bundle/Simple.app`. From a terminal the agent
  guesses from the time zone, and says so.

| Keys | |
| --- | --- |
| Cmd-N | New chat |
| Cmd-Y | Earlier chats, each with the icon of its window |
| Cmd-\ | Only the chat |
| Shift-Cmd-N | New window |
