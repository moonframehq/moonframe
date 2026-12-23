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
  files in that window's folder, and the command that checks them. The
  components that came with the app it reads without asking too. A window
  can show a web page, so this also lets it reach the web.
- What you can do in the app, its agent can when you ask: show another chat,
  hide the window, start a chat, click and fill the window it built. The app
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
- Ready-made windows: `trip-map` (stops, cards, routes, times), `calendar-window`
  (your own day, week or month) and `project-window`
  (files, a code editor that saves as you leave a file, a shell). For anything
  else the agent uses the catalogue.
- When where you are matters, the agent calls `user_location` and macOS asks
  you the first time. macOS answers only an app bundle: `just bundle-app
  simple`, then open `target/bundle/Simple.app`. From a terminal the agent
  guesses from the time zone, and says so.
- It can show your own calendars, the ones the Mac's Calendar app has
  (iCloud, Google, Exchange), and the agent can look at your schedule with
  the tool `calendar_events`. The app asks you for each window that wants to
  read them, in a dialog, and once for the agents, on a card in the chat;
  macOS asks once for the app. What the agent reads goes to the company that
  runs its model. Nobody can add or change an event. Like where you are, it
  needs the app's bundle (`providers/calendars`).
- **Settings…** (⌘,) lists what Simple is connected to and who may read it,
  with a switch for the agents and for each window, and Disconnect. Its other
  page is the plugins. The app draws it, so no agent can change it.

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
