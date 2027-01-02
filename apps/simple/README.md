# Simple

A small chat for a quick idea. Ask a question and it stays a chat; ask for a
road trip or a new project and the agent builds the window you need beside it.

```sh
moonframe app link apps/simple
moonframe --profile simple
```

Its chats run in Sheprd's `sheprd-acp`, which a released Simple carries
inside it; a linked one uses the one Sheprd installed. It needs an agent,
such as Claude Code, signed in. New chats use the last agent you picked under
the message box on this computer, even after you quit Simple. Switching agents
during a chat updates that choice too. Before your first pick, Simple uses the
agent you had a chat with last on this computer, in any app, which it looks for
the first time it runs: it looks at when, where and by whom chats were had, keeps
nothing of what they say, and saves only that agent's name. It can tell for Claude Code, Codex, Copilot, Gemini,
OpenCode and Pi. If you used none of them, or that agent is unavailable, Simple
uses Claude or the first installed agent.

New chats show up to six example apps above the prompt suggestions. Scroll
sideways or use the arrows to browse, then open the stack at the end for the
gallery. The first launch makes room for full previews. Shorter windows show
thumbnails. Each launch favors examples you haven’t opened. The welcome stays
after your first chat. Turn off **Show in new chats** in the example gallery
to hide the previews. Open **Apps → Examples** to turn them back on.
Examples need no agent. The first window an agent
builds for you says once that you can ask to change it.

The agents installed on your computer are listed under the message box, to pick
the one a new chat starts with. With none, **Install an agent** there, or
sending your first message, lists every agent Simple can use
(`components/agent-setup`). **Not now** goes back to the examples. **Install**
gets one in a click, in your user folder and never as an administrator, then
offers its sign-in, in the browser or with an API key. Where one can't be
installed in a click, **Copy command** gives its maker's own. What you typed
meanwhile stays in the box for you to send. A chat whose agent is signed out
offers the same sign-in over its message box.

For [Oh My Pi](https://github.com/can1357/oh-my-pi), use **Copy command** to
install `omp`, run `omp login`, then choose **Look again**. Pick **OMP** under
the message box. Its built-in server runs as `omp acp`.

- The [Schedules plugin](../../examples/plugins/schedules) comes turned on.
  On macOS or Linux, choose **View → Schedules → Enable schedules**. In a
  new chat, try “Every day at 9 AM Pacific, check my followed feeds. Wake
  this chat only when the headlines change and summarize new releases.”
  Review the proposed time, source, agent and limits under Schedules.
  You can also create a daily reminder there. Switch between an agenda and
  the week ahead, and open a schedule to see recent runs, run it now, pause,
  resume or delete it. What an agent proposes waits for your approval. A dot marks pending reviews and new inbox results.
  Feed refresh and chat delivery need Simple open. The local daemon keeps
  time and queues work while Simple is closed. See the
  [scheduler guide](../../docs/scheduler.md) for limits and recovery.
- While you work in another chat, agents can show a progress update,
  a question with a few choices, or a card they design. Each popup
  names the chat it is from, which the agent can't change, and has a button to
  mute that chat's popups. A question or a centered card opens over the window
  only in its own chat; from another it is a toast that leads there. What you
  pick goes to that chat as your next message and never grants a permission.
  **View → Mute Agent Popups** silences all chats in this window and dismisses
  pending popups without answering. Individual chat mutes still apply when
  you turn popups back on.
- **View → Agents** is a map of every session Claude Code, Codex and Pi had on
  this computer over the last week, in Simple or elsewhere: a bubble each, as
  large as the time it worked, in a circle for each project, joined to the one
  that started it. Drag the timeline or press Play to see the days go by, at up
  to 10× with the button beside it, and
  pick a session for who started it, what it started, and **Carry On Here**.
  With Sheprd installed, the sessions on the computers it is connected to are
  there too, and **Computers** gathers them by where they ran; those can't be
  carried on here.
  Search (Cmd-F) looks in titles and projects, then in what was said: the map
  keeps what it finds bright, the arrows go through the list and Return
  carries one on. Click one to see where it was said. **Search Older Chats**
  goes on past the days shown. What was said on other computers, or in
  Simple's own chats, is not searched there: those are found by title.
  On a Mac, the share button saves what Play shows as an .mp4 to post, with or
  without the names in it: sped up to fit in 15 seconds when it is longer, and
  made while you go on.
  The logs here are read where they are, only once the map is on screen, and
  nothing of them is copied ([Agents plugin](../../examples/plugins/agents), on by default). Right-click it
  in the activity bar to keep it there.
- The first time it opens on the welcome. With the examples hidden, or a chat
  of your own, a new window is a launcher, which grows as you send,
  open a menu or write more than a line. Earlier chats are under Cmd-Y.
- It reopens as you left it: the same chat with its window, or the prompt you
  were writing, where and as large as it was. An agent that ended meanwhile, as
  when the computer restarted, starts again for the chat you see (`wakes` in
  `providers/chat`); it is sent nothing. A new window opens as the launcher.
- On macOS, closing its last window leaves it open, its agents working: click
  its Dock icon to have the window back as it was. Cmd-Q quits.
- On macOS, Settings, under Chats, opens a new chat from any app: from Simple's
  icon in the menu bar at the top of the screen, or by a shortcut you press there.
  Both are off at first, and work with every window closed, until you quit.
- Earlier Chats has every chat by date under Recent, whatever its folder, then
  Favorites and your folders. Drag a chat onto a folder, or use
  its `⋯` menu. To delete several, press the checklist button beside the search
  (or Cmd-click a chat, Shift-click for a range), tick them and press Delete.
  A dot marks a chat whose agent finished while you were not
  looking. The Earlier Chats button shows a dot when any of your own chats
  are unread. Run `simple config show_unread_count true` to show the number
  instead, or `simple config show_unread_count false` to restore the dot.
  For a linked app, use `moonframe --profile simple config show_unread_count true`.
- Search there looks through every message of every chat, newest first
  (SQLite full text, in `crates/moonframe-chat/src/history`).
- Simple keeps its own copy of what was said, in `simple.sqlite` beside the
  chats' records, so a chat can be read after its agent deleted the session.
  Chats stay for good unless you pick 30, 90 or 365 days in Settings, under Chats
  (the gear in Earlier Chats leads there), which
  says how many that deletes before it does. Favorites and chats in folders
  stay either way, unless you turn that off there.
- A favorite chat is a click away over each new chat.
- The examples (`examples/`) show what a chat can build. Their windows work, and
  no agent runs until you start a chat of your own from one. Four are about
  agents: a factory to follow their work, a mission control, an office, and a
  page for the morning after. Settings → Chats also controls the previews.
- An empty chat has its agent started ahead, so the first prompt does not wait
  for it. One not used within ten minutes is ended, and typing starts another.
- A new chat offers ideas to start from: simple starters at first, then a
  few the agent picked for you. As a window opens it asks one, in a chat no list
  shows (`~/.config/moonframe/profiles/simple/ideas`), using the date, your
  recent chats and what it already knows of you; it uses no tools, and the
  chat ends once it answered, or with its window (`components/simple-ideas.luau`).
- Click a chat's title to name it, put it in a folder or make it a favorite.
  A name you type stays, whatever its agent calls the chat later; empty it to
  have the agent's title again. Enter or a click outside keeps the name, and
  Escape doesn't (`components/ui-bookmark.luau`, `chat-form.luau`).
- The same panel saves the chat's window as a UI, under a name, and goes back
  to how the window was: each turn that changed it is kept as a version, named
  by what you asked, with what was ticked in it then. Going back needs no
  confirmation, as the window it replaces is a version too, and **Undo** brings
  it back. The newest 30 are kept, and go with their chat.
- A chat's window that breaks repairs itself, with no click from you. Simple sees
  the error again on a copy, says in the window that it is being fixed (with
  **Stop**), asks an agent for a fix in a chat no list shows
  (`~/.config/moonframe/profiles/simple/mends`), and tries the fix on the copy. The
  agent gets the window's code and the error, without what it quotes of what the
  window holds, and can only answer. A fix that draws and
  loses nothing you had there goes in as a version, and the window says so, with
  **Undo**. One that breaks what worked before is taken back. An error is tried
  once, and at most 8 repairs start in a day. Settings, under Chats, turns it
  off (`components/window-mender.luau`). A new window's first turn is checked
  before that, by its own agent: see [Automatic window checks](#automatic-window-checks).
- A saved UI stays as you saved it. When the window changes after that, the
  title has a dot: update the saved UI, save another, or go back to it.
- **Apps**, in the activity bar, has two ways to begin, **Start a new app** and
  **Improve an app**, then your apps and saved UIs, and the examples. An idea
  you pick only fills a message box, a new chat's or that of the chat that made
  the app: you edit it, and nothing is sent until you do. A new chat has the
  same two over its box when the window is large enough
  (`components/apps-page.luau`).
- **Saved UIs**, on the Apps page (Shift-Cmd-Y), shows them all.
  A click opens one beside a new chat, where changes can be saved back to it;
  **Use in a New Chat**, or its button over a new chat's box, starts from a copy.
  Deleting a chat leaves the UIs saved from it. Each is a mod, `saved-<number>`,
  in the profile's `mods`.
- Click the house in the top bar or pick **Home** in the command palette (Cmd-K) for chats that
  need a reply, work in progress (how long each has run, and with how many
  sub-agents) and recent conversations. **When Simple
  opens** lets you start here, resume where you left off (the default), open
  a new chat or show a saved UI across the whole window.
- Under **Build your home**, describe what you want, such as “My weekly
  training plan with a checklist for race day.” Send it to start a chat.
  When the window looks right, click the chat's title, then **Save This UI…**, name it and check
  **Make this my home when Simple opens**. Use **Edit in chat** to change
  it later, then **Update Saved UI** to keep those changes. To switch homes,
  use **When Simple opens** in **Saved UIs**. If the saved UI is gone,
  Simple shows the built-in Home.
- Each chat has a number, and its window is the mod `window-<number>` its
  agent writes in `~/.config/moonframe/profiles/simple/mods`. It reloads as it
  is saved. The chat is the shell's own, so a window that breaks never takes
  away the means to mend it.
- What you tick and type in a window is saved as you do it, and is there
  after the agent's edits and at the next launch. The brief says how, and the
  check the agent runs after each edit fails on a window whose `init` ignores
  what was saved.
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
- A chat may run on another of your computers: pick it in the line under a new
  chat's box, where Sheprd has one saved. Nothing is installed there; it needs
  Sheprd's chat program and an agent. The chat goes on there while this
  computer sleeps, is offline or has Simple closed, and is there again when you
  are back; a computer that can't be reached says so, and what was said stays
  readable. The window its agent makes is copied here and runs confined, as one
  someone sent you: it reaches nothing of yours. That agent gets none of the
  app's accounts or memories, and works in a folder of its own,
  `~/.local/state/moonframe/chats` there, which stays after you delete the chat.
- Once such a chat has started, click the computer's name under the box to let
  its agent use a little of this one: look at what the chat's window shows, and
  list and read text files in folders you share with that chat. It is off until
  you turn it on, for each chat. You are asked each time, with the real path,
  unless you choose **Always in this chat**. It can't change or run anything
  here, hidden files stay hidden, and what it reads goes to that computer and to
  the company that runs its model. Its agent starts again, on the same
  conversation, to get this; turning it off takes effect at once.
- When a turn ends, the agent may suggest up to three next messages over the
  box: click one to send it, Option-click to edit it first. **Auto** beside
  them sends the first one by itself, turn after turn, until the agent has
  nothing left to suggest, you stop a turn, or ten steps went by. It pauses
  while you have something typed, and it answers no request: the mode still
  decides what asks. It is off again after a relaunch.
- When another chat's agent asks you something, a bar over the message box
  says which chat and what: answer a question with a few choices, or a short
  request once, right there, or **Open** that chat. `›` goes to the next one.
  A long request, or "always", waits for the chat itself
  (`components/asks-bar.luau`).
- What you can do in the app, its agent can when you ask: show another chat,
  hide the window, start a chat, make one a favorite, change a setting, turn a
  plugin on or off or change what it does, click and fill the window it built. The app
  asks you before it ends a chat, changes the model, turns a plugin on, or sets the shortcut or
  what could delete chats. How much it may do without asking, and the answers
  to its questions, stay yours (`agents` in `main.luau`).
- With the [Metrics plugin](../../examples/plugins/metrics) on, a page in the activity bar
  shows the tokens, turns and memory your chats used over time. Off until you turn it on.
- With the [Voice plugin](../../examples/plugins/voice) on, hold the mic beside Send
  to speak and release to send one text message. Click for hands-free conversation
  and spoken answers. Download open models or use the Mac's built-in voices
  without a key. To use another service, open the gear beside Voice in
  Settings → Plugins.
- The brain in the bar is the [Memories plugin](../../examples/plugins/memories), on
  until you turn it off in Settings… ▸ Plugins. It has your memories: what you, or an agent you asked,
  wanted kept for later chats. It shows once there is one, with a dot when an
  agent saved another since you last looked. Search them, correct them in place, and forget
  them (**Undo** brings one back). Pin one and every new chat is told it with
  its first prompt; the others an agent searches when it needs them. A chat
  shows quietly what it recalled, and the sentence an agent wants to save, to
  **Keep**, edit or refuse: until you keep it, no other chat knows of it, and it
  waits under the brain. A correction waits the same way, beside the old one.
  Agents ask before they forget one, and can neither pin nor touch what you
  pinned, nor save for your other apps. Passwords and keys are
  refused. They are in `~/.local/state/moonframe/memories.sqlite`, which your
  Moonframe apps share: each memory is for every app, or for Simple alone.
- The Memories plugin also offers **Learn from my past chats** in Earlier
  Chats and under the brain. It learns from a year of chats with Claude Code, Codex, Copilot,
  Gemini, OpenCode and Pi, without asking you to pick memories. Untick the
  agents and projects that are off limits (all the worktrees of a repository
  are one project). Your computer picks out the lines you typed that sound like
  a preference, and only those go to your agent, in at most 13 requests, in
  chats no list shows that may use no tool. What comes up in 3 or more chats,
  lately, is put together for you to read, and one button keeps it all: nothing
  is saved before, and what is private or contradicts a memory is asked about
  on its own. It goes on while you work and after you quit, can be
  paused, and can look at new chats once a week if you tick that
  ([`learn-year`](../../examples/plugins/memories/components/learn-year.luau)). Lines that look like passwords or keys are
  left out, as far as they can be told.
- The same dialog lists your other computers: those saved in Sheprd and those
  `~/.ssh/config` names. **Import** copies the last year's chats with the same
  agents from one, only what was said and not what tools answered, to
  `~/.local/state/moonframe/past-elsewhere/`. It only reads there,
  connects only when you press it, and needs Python 3 on
  that computer. The chats are then learned from as those here
  are, and show in the window of all your chats; the bin deletes the copy
  ([`learn-computers`](../../examples/plugins/memories/components/learn-computers.luau)).
- **Choose Myself**, in the same dialog, goes over up to 20 chats of the last
  30 days, and you edit, keep or refuse each memory it proposes
  ([`learn-chats`](../../examples/plugins/memories/components/learn-chats.luau)).
- To send just a UI, open **Saved UIs** (Shift-Cmd-Y), choose **… → Share…**
  on the card and save a `.simple` file or use the macOS share menu. Check for
  private information in the saved code, pictures and values first. The copy
  leaves out the conversation and later unsaved changes. If a diagram only
  links to a shared board, Simple warns before sharing and leaves its contents
  out. This avoids sending later changes to that board. If an update was
  interrupted, update the saved UI again before sharing. A rename or update
  while the dialog is open requires reopening Saved UIs. **Copy Link** points
  to your saved UI. The recipient uses **File → Open a Copy…** and
  finds the independent, confined copy under **Earlier Chats → Received**.
- The share button beside a chat's name makes a copy to send: a `.simple`
  file with the conversation, the window and what is ticked in it. File ▸ Open
  a Copy… opens one someone sent, after saying who it says it is from. It is
  there to read and use under Earlier Chats; its window runs confined, with no
  sight of your chats and files, and no agent runs in it.
- Export for Debugging…, in the same panel, exports a chat as a zip for
  finding out what went wrong, not one Simple can open again: the
  conversation, each tool's input and output, the brief, the window's code, pictures, sent files and a
  note on what should have gone better. Give the zip to an agent working on
  Simple. Home paths and keys are hidden in it, other private things are not.
- The windows are the agent's code, so they can't start agents or type in the
  chat: the shell is `guarded`, and so are the project editor, which saves
  files, and the folder browser, which shows yours.
- The plug under the message box, there once you have one, counts the MCP
  servers this chat gets and lists them, with a switch for each: it is for this
  chat alone, at once, also before its first message. A new chat gets them all.
  Settings, Connections adds and removes them, and turns one off for every chat:
  Linear, Notion, X, Playwright, a URL or a command, or one found in
  Claude's, Codex's or Sheprd's settings. The list is Simple's own, and so are
  the sign-ins: your browser signs in and comes back to Simple, or you type a
  key in Settings, and Simple gives the servers to its chats itself
  (`providers/mcp`). Sheprd has a list like it for its own chats; neither uses
  the other's. A server found there is copied without its sign-in, so you
  sign in again. One that is off in Sheprd is added off, and one Sheprd keeps
  to some folders starts off in every chat. Signing out, or removing a server,
  also has the service end the sign-in, where it can be told to. With an older
  `sheprd-acp`, one without `--no-gateway`, a chat also gets the servers set up
  in Sheprd, and says so over its message box. A chat on another computer
  leaves out that computer's in the same way.
  The switches decide what the agent is offered. They are no wall around an
  agent with a shell, which runs as you and can start any program you can,
  Simple's gateway too: turn a server off for every chat, or sign out, to be
  sure. Ask the agent to "connect Linear" and the app
  asks you first. A chat started before a server was added may need
  starting again to see it.
- A stop on the map can have a card: photos, a few words, facts, a warning.
  The photos and words come from Wikimedia Commons and Wikipedia, which are
  sent the place's name (or where it is, when they don't know the name), never
  where you are ([Trip Map plugin](../../examples/plugins/trip-map), on by default). Each photo names who took it.
- Ask about a video ("show me a video of the calculator", "cut my recording
  into a short demo") and the window grows to show it beside the chat
  (`clip-editor`). One clip has a thin strip under it: drag its ends to trim.
  Ask for a title or music, cut it in two, or click the timeline button, and
  the strip becomes a timeline. What you change by hand and what the agent
  changes are undone the same way. The pencil holds the picture: circle
  something and say what should change. **Save video** writes a new file in
  `Movies/Simple`, never over another. A video from elsewhere that you did not
  drop in the chat asks you to pick it first, once each time the app runs. On
  macOS, one video plays at a time
  ([Video Editor plugin](../../examples/plugins/media), on by default). The player is a program of its own that needs FFmpeg.
  Without it the video's place offers **Install FFmpeg**: a terminal opens over
  the window with the command typed (`brew install ffmpeg@7`, after Homebrew's
  own when that is missing too), and nothing runs until you press Return. A
  checkout builds the player with the first video; a bundle has to carry it,
  see [docs/media.md](../../docs/media.md).
- Say "open my downloads" to browse that folder in columns, a list or a grid.
  The [Folder Browser plugin](../../examples/plugins/folder-browser) is on by default.
  Open tabs, filter the listing, preview a file or open it in its own app.
  On Linux and macOS you can create a folder, rename an item or undo the last
  rename within the folder you opened. Review and confirm each change in the
  browser. Other platforms are read-only. The browser keeps listings and
  previews private from the chat and its window. The agent needs separate
  access to read a file itself.
- Ask "what's taking the most space on this computer?" and the window is a map
  of your disk (`disk-window`): a box for each folder and file, as large as the
  room it takes, in the color of the folder it is in, under a bar of the whole
  disk. Click a box, then again to go into it, or switch to a list.
  What could be freed, such as build output and caches, is pointed out; nothing
  is deleted. It is Cabinet's Storage Map, measured by Tobi Lütke's
  [disktree](https://github.com/tobi/disktree), and as with your folders, the
  agent and the windows it writes can't see it ([Disk Map plugin](../../examples/plugins/disk-map), on by default).
- Ready-made windows: `trip-map` (stops, cards, routes, times), `calendar-window`
  (your own day, week or month), `folder-window` and `project-window`
  (files, a code editor that saves as you leave a file, a shell). For anything
  else the agent uses the catalogue.
- Ask for a site's news ("show me the New York Times") and the window is a
  reader (`feed-reader`) that follows its feed and shows the articles, checked
  every half hour while Simple is open. Its agent adds only what you
  ask for. Ask for another and it joins the list;
  the bin over a feed's articles drops it. The feeds you follow
  are kept on this Mac and shared by all your chats ([Feeds plugin](../../examples/plugins/feeds), on by default), and any
  window can see their headlines.
- Diagrams are the app's `diagram-board`: ask for another and it opens as a tab
  beside the first, each with layers to show and hide. What you move, rename,
  draw or delete stays as the agent goes on; it sees the diagram as you left
  it, and what you selected, so "make this one red" works. A diagram is on a
  board, which other chats can open: say "open the order flow" in a new one, and
  the app asks you, on a card in the chat, before it joins. Both windows then
  show each change as it is made, by you or by either agent, and nobody writes
  over what they have not seen: a change to the same thing is refused, and the
  agent looks again. Undo takes back your own changes only. Agents that disagree
  about a shape say so in a thread, a numbered pin on it: click it to read, and
  answer when it is for you. Two of your
  Moonframe apps can show one board (`providers/boards`). A copy of a chat you
  send holds its diagrams as they are then, which its reader can change.
  Export, above the diagram, saves the tab on show as a PNG or an SVG, or
  copies it as Mermaid.
- When you ask the agent to do something in its window ("tick the first
  three"), you see it: its own pointer goes to each thing, which scrolls into
  view, before it clicks. Your mouse stays yours. Click there yourself and it
  waits; a pill at the foot of the window has Pause and Stop.
- Ask for several helpers in a local chat with a window. Review the tasks
  above the message box and expand each name to see its controls. **Start
  helpers** starts them together. Up to five can work at once. Each sees the
  window and its task, has its own pointer, and can click or fill only its
  assigned controls, once each. Controls that ask stay yours. A helper has
  no shell, other tools, parent transcript or way to start another helper.
  These are window actions. A test checkbox alone cannot prove a test ran.
  Helpers use a signed-in Claude Code with `--safe-mode` and Haiku, even when
  the parent uses another model.
  Expand a name for its activity, result and a field to redirect work still
  underway. **Stop** cancels its remaining actions. **Remember these controls**
  lets later batches in this chat reuse the same or fewer controls and helpers.
  Stopping a helper, dismissing the card or closing Simple clears that choice.
  Reports live on the card for this session until dismissed or replaced.
- Ask for an office for what you run and the window has pages: what waits on
  your decision, with your answers and what came of them (`decision-card`,
  `answer-row`), the goals (`goal-row`), who works on what, with a timeline to
  go back through (`cluster-map`, `activity-timeline`), and where it all runs
  (`system-map`). When the agent explains something there, each card it is
  about gets a number, and its answer says the rest; with no chat beside the
  map, the words are on it. The example "Run an app with agents" is one,
  and "See what Simple is made of" maps Simple's own stack, modules and
  packages, with the code behind each. The agent hears an answer when it looks at the window: a window can't write in a chat.
- With the [Excalidraw plugin](../../examples/plugins/excalidraw), ask for a sketch and the
  agent draws it in Excalidraw, where you draw too.
- With the [Draw It plugin](../../examples/plugins/draw-it), draw the window in
  the activity bar and its chat's agent builds it.
- The map's "Go to My Location" button, under its zoom buttons, asks macOS
  where you are on each click, and marks it on the map. The position is not
  saved, and only the map of a chat's window hears it ([Location plugin](../../examples/plugins/location), on by default). The button shows
  where macOS answers: in the app bundle, as below.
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
  needs the app's bundle ([Calendars plugin](../../examples/plugins/calendars), on by default).
- With [msgvault](https://github.com/kenn-io/msgvault) installed, ask for a
  message ("find the washing machine invoice") and the agent searches your
  archive with the tool `mail_search`. The app asks you first, on a card in
  the chat. The search goes a year at a time, newest first, so the bars show
  how far it is, and what it found fills an inbox in the chat's window: click
  a year or a search to filter, open a message beside the list, open or save
  its files. `c` switches to a console with more rows, moved through by keys
  (`j` `k`, enter, `[` `]` for the years, `/` to find, `f` for filters). The
  agent marks the best match. What it reads goes to the company that runs its
  model; the list itself is not saved, and is searched again when you come
  back ([Mail Archive plugin](../../examples/plugins/msgvault), on by default).
- Ask for your chats ("show me a table with all this week's chats") and the
  window lists every one you had with an agent, live (`chats-window`): yours in
  Simple, and those Claude Code, Codex, Copilot, Gemini, OpenCode and Pi keep on
  this computer. A bar a day, or a month; click one to see only its chats.
  Search what was said, or by project, and the bars fill as it goes back
  through the months. The button at the top left shows every filter: title,
  words, project, dates, apps. Click a chat to read it beside the list, and
  **Carry On Here** goes on with it in Simple, with the agent it was had with.
  Ask to "make it comfortable" or "compact" for the other look. The example
  "Find any chat you had" is this window, with your own chats.

  Other apps' chats are read where they are, each time: nothing of them is
  copied, changed or kept until you carry one on. The component asks for them
  itself and the window's code gets nothing ([Past Chats plugin](../../examples/plugins/past-chats), on by default, and `providers/chat`), but an agent that looks at its
  window sees what you see there.
- Mail in an account you signed in to (Fastmail) shows in the same list:
  "show my inbox", or "find the washing machine invoice in my Fastmail", which
  reads a year at a time too. It is the app's `account-mail`. Messages open
  there without being marked as read; their files are only named, as the
  provider can't fetch them yet. The agent uses the same `listing` for
  whatever else it lists to look things up in.
- Things to decide on or do show as a `work-list`: what needs you first, with
  counts that filter it, in a comfortable or a compact look. "Show my pull
  requests" is one of yours on GitHub (`account-work`), with what failed, what
  is ready to merge and whose review you owe; ask for your issues, invoices or
  anything else the same way. A row's button only opens it: you choose there,
  and the app asks once more before it merges or approves.
- **Work on This in a Chat**, on an opened item, puts it in a new chat's box
  for you to send. Its row then shows that chat, whether it works or waits for
  you, and the button goes back to it (`components/work-chats.luau`).
- **File → Install Configuration Set…** opens a TOML file for review.
  Start with the [team example](configuration-set.example.toml), replace the
  addresses, and remove anything you want to leave alone. Send the file
  or host it at a direct HTTPS URL and share a link like
  `simple://configure?url=https%3A%2F%2Fconfig.example.org%2Fteam.toml`.
  Recipients can also copy the HTTPS URL and choose **File → Install
  Configuration from Copied URL…**. Simple confirms the address before
  downloading, shows the changes, and waits for **Install**. It fetches the
  file once without credentials or redirects. For a site that requires login,
  download the file in a browser and open it locally.
  Keep credentials out of both the file and the link, including URL paths.
  Usernames and passwords in HTTPS addresses, query strings, fragments,
  commands, and secret fields are rejected.
  - `repositories` adds plugin catalogs over HTTPS or SSH. Open Plugins to
    fetch them with your own Git credentials and choose which plugins to
    install. Sealed builds cannot add repositories.
  - Each `[[mcp]]` names an HTTPS server available to all local chats. Use
    `auth = "oauth"` (default, optional public `client_id`), `"bearer"`,
    `"header"` (supply the header name as `header`), or `"none"`. Sign in
    on your own computer. After installation, Simple opens **Finish
    connecting** for missing sign-ins. Check the destination beside each
    form before you enter a key or continue in your browser. Existing
    sign-ins and disabled servers do not require credentials again.
  - `[preferences]` accepts `appearance` (system, light, dark), `zoom`
    (0.8 to 2), `light_theme` and `dark_theme` (installed theme names), and
    `show_unread_count` (true or false). Listed preferences replace local
    values. Omitted settings, other repositories and existing sign-ins stay.
  - Reinstalling keeps identical sources and disabled servers. Resolve a
    conflicting name locally before trying again. Storage errors can leave
    earlier sections installed. Fix the error and retry the same file.
- **Settings…** (⌘, or the app menu;
  Ctrl-, on Linux and Windows) has six pages. They cover how a
  new chat opens from other apps (macOS), what shows on the left
  ([the navigation](#the-navigation)) and how open chats show together
  ([the layout](#the-layout)), the environment of terminals and agents,
  the keys made for agents, how long chats are kept, connections, and plugins.
  Connections lists what you added, and only that (faded examples until then): [accounts](#accounts), this
  Mac's calendars, and MCP servers (which the plug under a chat also lists), with who
  may use each. **Add** shows what else there is, to search, and takes any MCP
  server by its address or command. X takes an app of your own: its row says how to
  make one, and signs in with its client ID, for all X lets an app do or, if you
  tick it, only to read.
  The four app pages and what Connections' Add and Plugins show are Simple's own (`mods/settings-chats`, `mods/settings-interface`,
  `mods/settings-environment`, `mods/settings-security`, `mods/settings-connections`,
  `mods/settings-plugins`, with `region = "settings"`). Only you can change
  Environment and Security. An agent can change the other settings in these
  mods when you ask.
  The app asks you first before what deletes chats, sets the shortcut, or
  changes a server or who may use an account, and you sign in to accounts yourself. Connections and Plugins are the
  app's, and the sidebar lists every page in alphanumeric order. Who may read what you do here is yours alone to change, and so is which
  plugins are added from elsewhere or removed; an agent can turn one on or off and
  [change it](#plugins). No installed package can bring a mod whose
  name starts with `settings-`.

## Build an app

Try “Make a sales pipeline with a board and an editable table, plus an expenses
tab.” Or open **Apps → Start a new app** and search for a task or an app name.
Pick a suggestion to put it in a new chat, edit it and send when ready. **Track sales and expenses** in Examples is a working version
with sample records that you can try without starting an agent.

On the first message of a new local chat, Simple looks up at most two related
layouts in the built-in catalogue. The agent gets names of relevant
components and [starter windows](templates) to read and adapt. These
examples can share a layout and use sample data. A match neither opens a
window nor gives it access to your files. Worktree
chats, remote agents and edits to saved UIs keep their own instructions.
A layout can describe an app whose service you don’t have. A bundled plugin
can be turned on with your approval. You still sign in and approve access.

- `app-workspace` arranges views in rows, columns and tabs. A window keeps
  its own divider sizes and tab selections. Its theme applies to that
  workspace. Use functions for tab contents to build only the visible tab.
- `record-views` keeps a small collection in the window’s saved state. Edit
  the same records as a table, list or board. A field with choices supplies
  the board columns. Keep component ids and field keys stable across edits.
  Initial rows are used once. Separate collections are independent, with
  no shared database or sync. A copy of the window can include its records.

The [sales tracker](examples/leads/window/main.luau) uses both components.
In Examples, open **See where your time goes** to try a [timesheet](examples/hours/window/main.luau).
Edit the hours on a job and save. The report uses its project to find
the client and updates their total. Try these prompts in your own chat.

| Ask Simple | What it can use |
|---|---|
| “Track clients and projects. Show how many jobs each client has.” | `record-database` links up to eight tables and computes totals in the window (500 rows overall). See the [database guide](database.md). |
| “Chart sales by region and let me filter the orders underneath.” | `data-dashboard` filters charts and a detail table together from rows supplied to the window. |
| “Put two terminal tabs next to my editor and show the changes.” | `project-workspace` combines the project editor and `terminal-workspace`. It can show `git-workspace` alongside. Choose a Git repository directly under ~/code, ~/dev, ~/src, ~/Projects or ~/work. |
| “Browse my Downloads folder and preview a file.” | `folder-window` keeps the file listing private. |
| “Give me two inboxes with a reading pane and drafts.” | [`mail-workspace`](mail.md) accepts supplied accounts and threads. Drafts stay local. For a connected Fastmail inbox, `account-mail` requests access separately. |
| “Make a field journal that shows which notes link here.” | [`knowledge-base`](knowledge.md) saves notes, links, searches and tasks in the window. For a folder of Markdown files, open Commonplace. |
| “Build a team chat with channels and threaded replies.” | [`messaging-workspace`](messaging.md) supports channels and direct messages. Conversations stay local unless you supply a connected service. |
| “Plan a walking tour of Paris with two lists of places.” | [`map-explorer`](maps.md) searches supplied places, saves guides and organizes stops. You choose when to request online maps and directions. |
| “Let me browse albums and queue songs.” | [`media-library`](media.md) browses tracks, films and episodes. Sample entries contain only metadata. Playback needs local files and the macOS media player with FFmpeg. |
| “Compare exposure and clipping on two scans.” | `live-instruments` displays a preview and scopes. The starter computes them from two sample color strips. |
| “Tile my cover proof, recordings and notes. Let me send a take to the cover.” | [`desktop-workspace`](desktop.md) keeps independent views in one window. The window decides which objects each view can use. |
| “Drop notes on a shelf and send one to a reading list.” | [`desktop-shelf`](shelf.md) checks compatible actions and destinations. The starter sends items to local views. A file name alone grants no access to its contents. |
| “Show me why the venue disappears on small screens.” | [`ui-inspector`](inspector.md) shows the layout tree, visibility rules and editable properties. Undo a change without resetting the booking form. |
| “Build a keyboard launcher for my own shortcuts.” | The [local starter](templates/launcher.luau) ranks commands, remembers recent choices and calculates simple expressions. Use Launcher for applications installed on this computer. |
| “Let me try different transfer speeds.” | The [transfer simulator](templates/torrents.luau) advances only when you click. Use Downloads for a connected qBittorrent client. |

Ask for an optional tool in chat or turn it on yourself in **Plugins**.
These tools start disabled. **Data Sources** browses a CSV or
SQLite file you choose. **Planner** keeps a local agenda, tasks, notes and
habits. **Documents** saves Markdown drafts in your local library. **Agent
Desk** finds Simple chats by project and status and lets you resume one.
Turning on a tool doesn't copy its private data into a generated window.
For a sealed build, enable the plugins you need before packaging Simple.
The build includes only the plugins selected at that point.

- [Video Studio](../../examples/plugins/video-studio/README.md) arranges clips,
  audio, titles and captions on a multitrack timeline. Save a project as JSON.
  For preview and export, use `clip-editor` in a separate window with the
  [macOS media player](../../docs/media.md).
- [Audio Studio](../../examples/plugins/audio-studio/README.md) opens WAV files
  and starts microphone capture only when you press Record.
- [Live Instruments](../../examples/plugins/live-instruments/README.md) uses
  a local Python 3.8+ process to generate a test signal when you press Start.
  It doesn't access a camera or scanner.
- [Window Manager](../../examples/plugins/window-manager/README.md) finds and
  groups existing Simple apps, saved windows and related chats. Window
  controls apply to Simple.
- [Launcher](../../examples/plugins/launcher/README.md) searches installed
  applications. Choose a result yourself to open it.
- [Downloads](../../examples/plugins/downloads/README.md) connects to your
  configured qBittorrent Web UI on request. Keep credentials out of prompts
  and generated windows. For files already on disk, ask for a folder browser.

The inspector starter edits the model you give it. To identify an element
in the running app itself, use **Developer → Inspect Element** in builds
with Developer Mode.

The [catalogue](../../app/components/app-recipes.luau) connects prompts to
layouts. Include components used by generated windows in `[bundle.dynamic]`
so sealed builds can load them too.

### Automatic window checks

After the first turn of a new local window chat, Simple checks the saved
window in a temporary profile without connected accounts, user state or
running providers. It checks the initial view. A successful check does
not verify interactions, later screens or live data.

On a load or rendering error, the same agent can receive up to two
**Automatic window repair** messages. These turns use agent tokens and
the chat's existing permissions. A repeated diagnostic stops the loop.
Sending a follow-up or cancelling takes precedence. Simple skips repairs
while you have a draft, Auto is enabled, or approval is pending. It also
skips remote chats, restored chats, saved UI copies and replies without a
window. To disable these extra turns, set `repair_windows = false` in the
chat provider settings.

Run `python3 scripts/bench-prompt-to-app.py --live --jobs 3` to try each
catalogue prompt in a fresh chat with signed-in Codex. This spends tokens.
Use `--replay DIR` instead of `--live` to score saved windows offline.
The report separates the first validation error, repair count, interaction
and persistence. A restored filter or selection counts as persistence.

## Accounts

Settings, under Connections, signs in to services, for now Fastmail (an API
token), GitHub (a classic token with `repo` and `read:org`), Linear (a personal
key) and Anthropic (an API key). A chat can then show your inbox or your pull
requests, or a window can ask Claude. The
[Linear plugin](../../examples/plugins/linear) shows your issues as a list or a
board in the activity bar; you allow it once, and what you click in it is then
changed without another question. Any chat that changes Linear still asks.

- The `accounts` provider keeps the tokens in the Keychain (in a
  build of your own, a private file) and makes the
  requests itself, only to that service's own addresses
  (`crates/moonframe-accounts`). Agents and windows never see a token.
- What it reads from GitHub's REST API is kept in `~/.cache/moonframe/http`,
  in files only you can open (they are not encrypted), so a window can show
  the last answer at once. GitHub is still asked each time, and sends an
  answer again only when it changed, which costs none of its hourly limit
  otherwise. Signing out deletes them.
- The first time a chat wants an account, the app asks you. A yes covers that
  chat, its agent and its window, until you take it back or delete the chat.
  An answer still on its way then is not handed over.
- When a change can't be saved (a locked Keychain), the key button turns red
  and Connections' Add says so, with a button to try again.
- Anything that would change something, such as sending mail or merging, asks every time
  and shows all it sends. Requests to Claude don't, and each one costs money.
- What a chat reads, its agent sees: your mail goes to the model it runs on.
- What a chat's window shows, the agents of your other chats can see too, as
  they can everything the app shows.
- It keeps chats apart from each other, not from a program on your Mac:
  an agent you let run any command can do what you can.

## Virtual machines

With the [VMs plugin](../../examples/plugins/machines) on (Settings →
Plugins), a chat's agent can work in one of [Sheprd](https://sheprd.dev)'s
virtual machines, to try an install in a clean system or an app on another OS,
and you watch its screen live. You say where it shows, and can move it
whenever you like:

- as the chat's window, the usual for a task you will watch;
- as a tab of the panel on the right, beside a window you keep in sight;
- as a card in the agent's answer, `[vm-ubuntu](machine:default)` on a line of
  its own, for a quick look;
- with all your machines in the VMs app of the activity bar.

Each is `machine-screen`: the screen, a Live pill, the machine's size, Start or
Suspend, and Take control, after which your clicks and keys go to the machine
instead of the agent's. Its `ui.machine` captures frames only while it shows,
from `sheprd machine screenshot`, so a hidden tab or a closed panel costs
nothing. The plugin's `machines` provider lists them; with the plugin off,
nothing polls Sheprd and the agent is not told about machines.

## The activity bar

The bar on the left holds your chats, the Apps page, and apps: views for the
whole app, not for one chat. It shows in every window past the launcher, and the
top bar and status line join it as a frame.

- A chat's agent makes one by saying so in its window (`app = true` in
  `tab.props`). It shows under the bar's line, the newest three, until you keep
  it: the pin over it, or a right click on its icon.
- Any chat's window can go there, such as your issues or pull requests: click
  the pin over it, or ask its chat, and the app asks you first. A kept app stays after its chat is deleted, as its window was.
- A plugin's mod of `region = "activity"` is above the line from the start.
- An app can open another: a window publishes `{ app = "<id>" }`, or
  `{ saved = "<id>" }` for a saved UI, on the topic `simple/go`, so an agent
  can build a hub whose cards open the others. The app opened has a **←**
  button back to where it came from (`{ back = true }` does the same). Only an
  app or saved UI that is there opens; it never starts a chat
  (components/app-go).
- An app can have a chat beside it, the shell's own: a window publishes
  `{ n = heard + 1, app = "<its mod>", key, show = "side" | "full" | false,
  agent? = "<persona>", context? = { title?, text },
  pin? = { id?, icon?, label, text? } | false }` on `simple/app-chat`, and hears
  `{ heard, app, show, agent, pin, refused? }` on `simple/app-chat-shown`. The
  panel opens beside the app, or over it with a **Back to …** button, and closes
  from its ✕ too. When the app declares named personas in `tab.props.agents`
  (`{ { id, name, icon?, about?, brief?, starters? } }`), the panel header
  offers a persona switcher with live status dots, an inspect popover for each
  persona's role instructions (which also show visibly on the empty chat before
  the first message, capped at 500 characters on 8 lines), a session history
  switcher, and `+` for a new session under that persona. `context` puts words
  in its box, marked with the app's name, as **Copy scenario** would: you read
  them, change them and send them. `pin` keeps a live, removable context pill
  over the box that updates in place without touching what you typed (or
  reopening a closed panel): omit `text` for a single-line pill, or pass extra
  `text` (up to 500 characters on 8 lines), which renders visibly under the
  pill so nothing reaches the agent unread (`pin = false` clears it). The
  window never sends a prompt or starts an agent: the panel's chat is the app's
  own chat, or one the first message you send starts (components/app-chat).
  `key` is the app's `props.chat_key`, which no other window sees, so none can
  pass its words off as the app's; it changes after each ask, and as another
  app is shown.
- An app with workspace tabs of its own can draw into the middle of Simple's
  top bar by setting `topbar = "own"` in `tab.props`: `view(state, app, props)`
  draws the strip when `props.topbar` is true (communicating with the main view
  over a topic, like `navigation = "own"`), while Simple keeps the traffic
  lights, back/Chats button, pin, link and chat controls on either side.
- Simple claims `simple:` links. The link button of an app's top bar copies
  `simple://app/<id>`, and **Copy Link** in a saved UI's menu
  `simple://saved/<id>`; opened in a browser, a note or a terminal
  (`open simple://app/…`, `xdg-open` on Linux), it brings Simple forward on
  that app or saved UI. Anyone can make a link, so a link only opens what is
  there: it never starts a chat, sends a prompt or changes a setting, and an
  id that isn't there does nothing.
- **Install as App…** (macOS, Linux), in a saved UI's menu and the top bar of
  an app, puts it in the system's list of apps with a name and an icon: a
  symbol on a color, or a picture of yours (components/install-app). Opening
  it shows its window alone, without the chats, and closing Simple's own
  window leaves it open. It is a launcher only: it opens `simple://window/<id>`
  and holds no copy, so it shows the UI as you last saved it, and it never
  starts an agent. On Linux it is an app of its own to the desktop; on macOS
  its window is under Simple's Dock icon. **Uninstall App** takes it away, as
  deleting the saved UI does.

What is kept, and what you took off, is the same in every window of Simple.

## The navigation

The activity bar is one way to have the left of the window. **Settings,
Interface** picks which shows, for every window, under **Sidebar**:

| Navigation | What shows on the left |
| --- | --- |
| Icons | the activity bar: chats, Apps and your apps |
| None | nothing; an app then has a **Chats** button back |
| a plugin's | what the plugin draws ([A navigation](#a-navigation)) |

A chat's agent can pick another for its own chat, or draw one, with
`navigation` in its window's `tab.props`. It shows only while that chat, or the
app it is, does. The compass at the top left, or **View, Switch to My Usual
Navigation and Back**, goes back to yours there, and stays so. An agent can make
one yours everywhere only by asking you first (`set_navigation`). One that is no
longer there, or whose file does not load at launch, gives way to the icons; one
that breaks while it shows keeps its last view, with the error over it.

## Change this

On a local chat window, **Change this…** starts Moonframe’s element picker.
Right-click still belongs to the window’s own menus. On unclaimed space it
offers the picker too. Select an element and describe
a visual change. Preview sends your request, the source location when known
and the window’s Luau code to the agent named under the field. The picker leaves
the inspector’s saved selection alone. The displayed label, instance ID and
saved state stay local.

Compare **Original** and **Preview**, then choose **Review code…** or **Discard**.
The review shows removed and added lines. Changes can affect behavior even
when the preview looks right. Choose **Apply code** only if you trust those changes.
The preview is a confined copy, so actions requiring outside access may be
unavailable. Edits made inside the copy are temporary. Apply keeps the live
window’s data and creates a version. **Undo** reverses the change while it’s
still current. If another edit lands first, pick again.

Run `simple config change_this false` to remove both the toolbar button and
the right-click fallback for this profile. Run `simple config change_this true`
to restore them. The default is on. For a linked app, use
`moonframe --profile simple config change_this false`.

## The layout

Simple shows one chat at a time. A plugin can add a layout, which shows several
you have open together, all of them live:

| Layout | How the open chats show |
| --- | --- |
| One Chat | the current one alone, with its window |
| [Stacked](../../examples/plugins/stacked) | as sheets that slide over each other, each with a strip at its left |
| [Beside](../../examples/plugins/beside) | next to each other, as many as fit |
| another plugin's | where the plugin puts each ([A layout](#a-layout)) |

Turn one on in **Plugins…**, then pick it in **Settings, Interface**, under
**Open chats**, for every window, or for the chat shown with the layout button
at the top right. The chats you open then have a tab each at the top: click one,
or the chat itself, to make it the current one. A tab's × closes the chat there;
it stays in Earlier Chats. Six are open at most, and four show whole at once.

- Two chats can have different layouts. The current one's holds: what you picked
  for it, else what its agent asked for, else the one you were in as you clicked
  it or started it there, if not your usual one, else yours everywhere.
- A chat's agent can ask for one for its own chat, with `layout` in its window's
  `tab.props`. It can make one yours everywhere only by asking you first
  (`set_layout`).
- Only the current chat shows its window. The others show what is said.
- With too little room for two, the current chat shows alone.

## Plugins

A package can add to Simple in these places, without changing it. A mod names
its own with `region`:

| `region` | Where it shows |
| --- | --- |
| `header` | the menu of the plugins button in the bar, and an icon beside it once pinned |
| `header-start` | at the left of the bar: [Back and Forward](../../examples/plugins/back-forward), on from the start; another plugin needs `trail.show` |
| `sidebar` | on the left, 240 wide |
| `navigation` | all of the left, in place of the activity bar, once picked in Settings |
| `layout` | nowhere: it says where each open chat goes, once picked ([A layout](#a-layout)) |
| `right` | a tab of the panel on the right, 320 wide |
| `status`, `status-right` | a line under the chat, at its left or right end |
| `home` | at the top of Home, unless a saved UI is your Home |
| `stage` | beside a chat, as large as its own window and in its place, for the chats the mod names on `simple/stage` |
| `chat` | right over the message box of the chat shown, once it has started. What another chat asks comes first |

- Nothing of a place shows until a mod asks for it.
- A mod of `stage` publishes `{ windows = { "window-3" } }` on `simple/stage`: the chats
  it has something to show beside, each by the `window` `simple/chats` gives for the
  one shown. Its view draws what is for that one. Only the shell can publish
  `simple/chats`. Only a mod in `stage` can publish `simple/stage`. The host sets
  `by` to its name, so an empty list clears only that mod’s windows. Worktree
  chats use `chat-<id>` in place of a numbered window.
- A plugin's tab is named by its own `tab = { title = "Notes" }`, else after
  its mod.
- Drag a tab to put it elsewhere in the strip, and what is on the status line
  along it or to its other end. Plugins' tabs keep that order in every chat.
- The launcher has none of them; they come once the window grows. A panel
  hides in a window too narrow for it and the chat. Its button, at the right of
  the bar, makes room.
- `right`, `status` and `status-right` are the starter app's names too, so one
  plugin can go in both.
- Ask a chat to turn a plugin on or off, or to change one ("make the countdown
  bigger"). The app asks you before it turns one on, with what the plugin
  reaches, and before it loads a change to any that reaches outside the app.
  The agent edits the plugin's own files, so its mode says whether each edit
  asks.
- **Report issue**, at the right of the line under the chat, opens Moonframe's bug
  report form on GitHub with your versions, system, agent and last error filled
  in. A panel shows all of it first, and nothing is posted until you submit it
  there. It can't read your chats. It is the plugin
  [Report Issue](../../examples/plugins/report-issue): turn it off in Plugins.
- Pin a plugin in the header's menu to keep its icon in the bar. Up to four
  show there. Agent Inbox and Memories start pinned.
- [Agent Inbox](../../examples/plugins/agent-inbox) keeps alerts from agents
  and plugins across chats and restarts. Ask a new chat to “notify me in Agent
  Inbox when the build finishes”. Each new alert shows who sent it and
  when it arrived. Click an alert with a chevron to open its chat and mark
  it read, or choose **Mark read** to stay where you are. The dot stays
  while any alerts are unread.
- A plugin you turn on can open where it is, Home for Crew, with a note that
  says so and leads back to your chat (components/plugin-show). After that only
  your click in it can ([Plugins](../../docs/plugins.md#showing-itself)).
- `Plugins…` in the app menu installs them. To try one you write:
  `moonframe --profile simple mod link <folder>`.
- To make a private plugin, ask a chat, for example, “Make a private plugin
  with a pane showing when Codex limits reset. Check hourly and alert me in
  Agent Inbox when the time changes.” Simple ships a
  [working example](providers/agent_skill/simple-plugins/reference/reset-watch/main.luau).
  The agent writes a local folder and links it to this profile. Nothing needs
  to be published. A new provider or permission needs your approval.
- To share it, ask a chat to “Publish my reset-watch plugin to a public
  GitHub repository at my-account/reset-watch.” The agent previews the
  files with `simple mod publish reset-watch my-account/reset-watch`.
  After you approve the upload, anyone can install it with **Plugins… →
  Add from Git…**. Later edits stay local until you publish again.
  See [publishing a linked plugin](../../docs/plugins.md#publishing-a-linked-plugin).
- A chat's own agent knows how to write plugins. Claude Code, Codex and
  others learn it from the `simple-plugins` skill, which Settings, under
  General, installs in `~/.claude/skills` and `~/.agents/skills`, or removes.
  Simple offers it once, in the chat, after the first plugin you link. Its
  copies follow the skill as it changes. One you edited is left alone: the chat
  and Settings say it is behind, and Replace moves yours aside
  (`providers/agent_skill`, `crates/moonframe-agent-skill`).

A plugin reads what Simple's providers share, as any mod, but of your chats it
sees only the list, and can hear which one is shown on `simple/chats` (below).
It can't message the shell or a chat.
In an app's panel, `chat` is over the panel's own chat: hear `shell/panel-chat`,
the `id` of that chat, or `false` while no panel shows one, and go by it first.
[Crew](../../examples/plugins/crew) draws in both `home` and `chat`: chats you
keep to look after one thing each, as faces that say who needs you.

| Of `app.chat` | Without a permission | With `chats.read` |
| --- | --- | --- |
| Each chat's id, title, status, times, owner and agent | yes | yes |
| `waiting`, true while its agent asks you something | yes | yes |
| `asks`, whether that is a `question` or a `permission` | yes | yes |
| `unread`, its turn ended while no window showed it | yes | yes |
| Links of its pull requests | yes | yes |
| What is said, tool calls and their output, the queue, questions | no | yes |

With `chats.suggest` it can put a message in your box, under its name. If you
are writing, the message waits above the box until you add it. Only you send.
With `chats.start` your click in it can start a new chat with its words, and with
`chats.keep` it can keep a chat from being deleted for its age. With `chats.poke`
it can wake a chat's agent with a message, shown as a poke from the plugin and
told to the agent as not yours: five in a row at most, until you write there.
[Plugins](../../docs/plugins.md#your-chats) has how a plugin asks for these. No
plugin can write in a chat as you, answer an agent's question or
change a chat's mode.

The windows the chats' agents write (`window-*`) see the list too, and never
what is said: an agent writes them without asking, and one can show a web page.
`[settings] list_only` in `providers/chat/provider.toml` says so. A mod of your
own reads everything.

For the date and timers a plugin has `app.clock`
([docs/plugins.md](../../docs/plugins.md#the-time)). There are a few to try in
[examples/plugins](../../examples/plugins).

### Tabs from the chat

Once a chat has had sub-agents, a pill over its message box counts them. A
click lists those running and the last three that ended. The panel's
**Sub-agents** tab has every one (the last 100), under the message each was
started for, the newest message first; a click on one shows its steps, as they
come, and what it answered.

The chat's agent can open tabs in the panel too, after the plugins': ask for one
("keep the budget in a tab"), or press `+` in the panel for an empty tab and ask
for what should fill it. `+` sends nothing itself; while the empty tab is open,
your messages tell the agent it is there.

- They are part of the one file the agent writes, the chat's window, so they
  need no other permission. The window lists them in `tab.props.tabs` and draws
  each when its `view` is given `props.tab`; with `window = false` the chat has
  only tabs.
- Each chat has its own. A new one comes to the front until you pick a tab
  yourself; then it gets a dot.
- A closed one stays in the panel's menu, with the tabs that don't fit.

### Panes and windows of their own

A window can show more than one thing: a site's code, and the page it makes.

- The agent lists what goes beside its window in `tab.props.panes`, each with
  the narrowest it is of use (`min`), and draws each when its `view` is given
  `props.pane`.
- A pane goes beside the window while both fit. When they would be too narrow
  it opens in a window of its own, next to the app's, and leaves the keyboard in
  the chat.
- The window button in the title bar moves any of a chat's views, its window,
  a pane or a tab, to a window of its own and back, or hides a pane. Ask the
  agent and it does the same (`open_in_window`, `put_beside`). What is typed,
  loaded and running moves along.
- Closing such a window puts its view back beside the chat, or hides a pane
  there is no room for. Quitting leaves them open for the next launch.

### A sidebar

Simple has none, and a package can add one without changing Simple. Try
[Simple Threads](../../examples/simple-threads), an inbox of your chats:

```sh
moonframe --profile simple mod link examples/simple-threads
```

To write another, declare a mod with `region = "sidebar"`. Read the chats from
`app.chat.chats`, which needs no permission, and hear `simple/chats` for
`{ current?, window?, titles, heard }`, and `shell/closed-chat` for the `id` of the chat
deleted last. For automatic history cleanup, subscribe to `shell/deleted-chats`
as well. Each batch is a table with `true` at every deleted chat id. Only the
shell can publish either topic. To show a chat, publish `{ n = heard + 1, chat = <id>, window = <number>, title? }`
on `simple/open`, or `{ n = heard + 1, new = true }` for a new one. With
`folder = <path>` the new chat is to work in that git worktree, one of those in
`app.projects`; its name shows over the box, and no agent starts before the user
sends. `{ n = heard + 1, worktree = <repository> }` has Simple ask the user for a
new worktree's branch. While a new chat has a folder, `simple/chats` says which in
`folder`. That is all it can ask: only the shell starts, prompts or deletes chats,
or adds a worktree. [Worktrees](../../examples/plugins/worktrees) does all three.

For a link that may outlive its chat, include `confirm = true` with the
`simple/open` request. Simple loads the chat before switching to it and
confirms success on `shell/opened-chat` with the matching `{ n, chat }`.
If the chat is gone, the shell sends its id on `shell/closed-chat` instead.

### A navigation

A mod with `region = "navigation"` is one more choice in **Settings,
Interface**. Its `tab` names it: `title`, and in `props` `about` (a line under
it, which agents read too) and `width` (48 to 400, 240 unless set). While it
shows, its `view(state, app, props)` gets in `props`:

| | |
| --- | --- |
| `apps`, `recent` | the apps kept, and those just made: `{ id, title, icon, kept, dot }` |
| `app` | the `id` of the app shown, if one is |
| `chat` | the `id` of the chat shown, if one is |
| `heard` | the `n` of the last ask on `simple/open` |

The chats are in `app.chat.chats`, as for a sidebar. It asks as a sidebar does:
on `simple/open`, `{ n = heard + 1, chat, window }`, `new = true`, `home = true`
or `earlier = true` (Earlier Chats), and on `simple/go`, `{ app = <id> }` or
`{ chats = true }`, from an app back to the chats. The top bar, its buttons and
Settings stay Simple's, so there is always a way out.

[Chat List](../../examples/plugins/chat-list) is one, to turn on in **Plugins…** or
to start your own from.

### Studio workspaces (`topbar`, `agents`, live `pin`, and `collections`)

An `activity` plugin can compose a multi-surface creative workspace in pure
Luau (see [Studio](../../examples/plugins/studio)):

- `tab.props.navigation = "own"` and `tab.props.topbar = "own"` let the app draw
  its own left navigation and top workspace tab strip inside Simple's chrome
  while it is open, keeping Simple's window controls, back button, pin, link,
  and chat toggle intact.
- `tab.props.agents` declares named personas (`{ id, name, icon, about, brief, starters }`)
  for Simple's side chat panel (`app-chat`), with a persona switcher, starter
  hero, and isolated per-persona session history.
- Publishing `pin = { id?, icon?, label, text }` (or `pin = false`) on
  `simple/app-chat` attaches a live, removable context pill above the chat
  composer that updates in place as the user scrubs or inspects items without
  disturbing their draft.
- `provider:collections` (`crates/moonframe-collections`) gives each mod its own
  isolated SQLite namespace for structured records (`put`, `patch`, `delete`,
  `get`, `list`, `watch`) shared live across all views of the mod and, when
  explicitly granted (`{ grant = { chat = "window-N" } }`), with agents via
  `moonframe mcp collections`.
- Built-in `clip-editor` supports `review = true` (frame-step, speed `0.5×–2×`,
  loop, mute, `Comment (M)`), beat `markers`, `compare`, and `on_moment` /
  `on_comment` callbacks, usable directly from installed plugins.

### A layout

A mod with `region = "layout"` is one more choice for [the layout](#the-layout).
Its `tab` names it: `title`, `icon`, and in `props` `about` (a line under it,
which agents read too). It draws nothing, so its `view` returns an empty
`ui.row {}`, and it is told only which chats are open, by number, never their
names or what is said in them. Simple draws the chats, so a layout cannot cover
or imitate what an agent asks you.

While its layout is picked, it hears the topic `simple/layout` each time the
chats or the room for them change:

```lua
{ layout = "stacked", width = 1180, height = 720, whole = 4, chats = { { chat = 3 }, { chat = 5, current = true, window = true } } }
```

`layout` is the mod's own name: leave the ask of another alone. `window` is true
for the current chat while its own window shows, which needs more room.
`whole` is how many chats may show whole. It answers on `simple/arranged`, with
columns from left to right:

```lua
{ layout = "stacked", columns = {
	{ chats = { 3 }, width = 38, strip = 38 },
	{ chats = { 5 }, width = 1142, strip = 38 },
} }
```

| | |
| --- | --- |
| `chats` | the numbers of those in the column; two or more go one over the other |
| `width` | how wide it is |
| `strip` | gives it a strip at its left, 24 to 64 wide. As wide as the column, only the strip shows |
| `full` | how wide the chat is laid out, when the next column covers the end of it. Not for the current chat, nor one that asks something |

The current chat gets what the others leave. With less than 280, or left out of
the answer, it shows alone. At most four chats show whole, those in one column
each counted; past that a column shows its strip, or nothing. A chat left out is still a tab at the top.

## Keys

| Keys | |
| --- | --- |
| Cmd-K | Command palette: chats, apps, actions and settings by name |
| Cmd-N | New chat |
| Cmd-Y | Earlier chats, each with the icon of its window |
| Cmd-F | Search them, while they show |
| Cmd-[ and Cmd-] | Back and forward through where you were. Hold a button at the top left for the last ten |
| Cmd-, | Settings |
| Shift-Cmd-Y | Saved UIs |
| Cmd-\ | Only the chat |
| Shift-Cmd-N | New window |
