# Simple

A small chat for a quick idea. Ask a question and it stays a chat; ask for a
road trip or a new project and the agent builds the window you need beside it.

```sh
moonframe app link examples/simple
moonframe --profile simple
```

Its chats run in Sheprd's `sheprd-acp`, which a released Simple carries
inside it; a linked one uses the one Sheprd installed. It needs an agent,
such as Claude Code, signed in.

- The first time it opens as a launcher, on a new chat, and grows as you send,
  open a menu or write more than a line. Earlier chats are under Cmd-Y.
- It reopens as you left it: the same chat with its window, or the prompt you
  were writing, where and as large as it was. An agent that ended meanwhile, as
  when the computer restarted, starts again for the chat you see (`wakes` in
  `providers/chat`); it is sent nothing. A new window opens as the launcher.
- The star over a chat makes it a favorite: a click away over each new chat,
  first in Earlier Chats, and never dropped for being old.
- An empty chat has its agent started ahead, so the first prompt does not wait
  for it. One not used within ten minutes is ended, and typing starts another.
- Each chat has a number, and its window is the mod `window-<number>` its
  agent writes in `~/.config/moonframe/profiles/simple/mods`. It reloads as it
  is saved. The chat is the shell's own, so a window that breaks never takes
  away the means to mend it.
- The brief the agent gets with the first prompt is in
  `components/simple-chat.luau`.
- A new chat starts in the agent's mode that asks before it acts; Claude's
  do whatever its own settings say (`asks` in `providers/chat`). Pick
  another in the line under the box; the shield beside it says whether
  requests are asked or allowed without asking. In a mode that never asks,
  such as Bypass Permissions, what was already waiting goes ahead too.
  Its own window an agent changes without asking (`builds` there): Luau
  files in that window's folder, and the command that checks them. The
  components that came with the app it reads without asking too. A window
  can show a web page, so this also lets it reach the web.
- What you can do in the app, its agent can when you ask: show another chat,
  hide the window, start a chat, make one a favorite, click and fill the window it built. The app
  asks you before it ends a chat or changes the model. How much it may do without asking,
  and the answers to its questions, stay yours (`agents` in `main.luau`).
- The share button beside a chat's name zips it: the conversation, each tool's
  input and output, the brief, the window's code, pictures, sent files and a
  note on what should have gone better. Give the zip to an agent working on
  Simple. Home paths and keys are hidden in it, other private things are not.
- The windows are the agent's code, so they can't start agents or type in the
  chat: the shell is `guarded`, and so is the project editor, which saves
  files.
- A stop on the map can have a card: photos, a few words, facts, a warning.
  The photos and words come from Wikimedia Commons and Wikipedia, which are
  sent the place's name (or where it is, when they don't know the name), never
  where you are (`providers/places`). Each photo names who took it.
- Ready-made windows: `trip-map` (stops, cards, routes, times) and `project-window`
  (files, a code editor that saves as you leave a file, a shell). For anything
  else the agent uses the catalogue.
- When where you are matters, the agent calls `user_location` and macOS asks
  you the first time. macOS answers only an app bundle: `just bundle-app
  simple`, then open `target/bundle/Simple.app`. From a terminal the agent
  guesses from the time zone, and says so.

## A sidebar

Simple has none, and a package can add one without changing Simple. Try
[Simple Threads](../simple-threads), an inbox of your chats:

```sh
moonframe --profile simple mod link examples/simple-threads
```

To write another, declare a mod with `region = "sidebar"`. Read the chats from
`app.chat.chats`, and hear `simple/chats` for `{ current?, titles, heard }`. To
show a chat, publish `{ n = heard + 1, chat = <id>, window = <number> }` on
`simple/open`, or `{ n = heard + 1, new = true }` for a new one. That is all it
can ask: only the shell starts, prompts or deletes chats.

| Keys | |
| --- | --- |
| Cmd-N | New chat |
| Cmd-Y | Earlier chats, each with the icon of its window |
| Cmd-\ | Only the chat |
| Shift-Cmd-N | New window |
