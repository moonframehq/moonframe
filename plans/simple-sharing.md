# Sharing a Simple chat

Status (2026-12-22): planned, nothing built. The look and the decisions below
were agreed on mockups: `design/simple-sharing/mockups.luau`.

You share a Simple chat with people, live: they read the conversation, use the
window its agent built, talk with each other, and ask the agent. Or you send a
copy, which opens as their own chat.

## Decisions

| Question | Decision |
| --- | --- |
| What is shared | The live chat and its window, not a synced copy. A copy is a separate choice, "Send a copy". |
| Where it lives | On the owner's Mac, which must be on. Sheprd's relay carries it, end-to-end encrypted. iCloud, Dropbox and the like only hold sent copies. |
| Where people talk | One conversation: people and the agent in the same transcript. |
| Whom a message goes to | A switch inside the box, Claude or Everyone, that stays where it is left. `@claude` or `@everyone` first sends one message the other way. Shown only while sharing. |
| Who may ask the agent | Per person: Can view, Needs your OK (the default), Asks Claude freely. "Always Allow NAME" on a request sets the last one. |
| Does the agent read what people say | Yes, with the next message that goes to it. People's messages never start a turn. |
| Tool permissions | Only the owner answers them, whatever a guest may ask. |
| Clicks in the window | Apply at once and show who did it, with Undo. |
| Names | GitHub (verified), the Mac's account name and picture (in Simple only), or typed. The last two are marked as not verified. |
| Trusting a name that is not verified | Allowed, after a warning that anyone could have typed it. |
| Map tiles | The owner's Mac fetches them and sends them through the tunnel, so the tile server never sees a guest. |
| Which relay | Sheprd's two public relays by default; you can add your own. |

## What there is already

- **Sheprd's relay share** (`sheprd-remote-control/src/sharing`): invitations,
  expiry, revocation, encrypted gateway, snapshots and a browser viewer. Read
  only: its protocol (v0) has no way to send anything. About 5,000 lines before
  tests, and tied to the daemon in few places: two hash helpers, the relay
  registry, the listen token and the card type.
- **Guest prompts** (`sheprd-chat-protocol` revision 6, `docs/chat-guests.md`):
  a guest's words wait for the owner, and the agent is told they are a guest's.
  `chat-waiting` and `chat-prompt` already draw both.
- **Actions on a view** (`moonframe-core/src/view_access`): a mod's controls as
  a catalogue with a revision, and stale clicks refused. Made for agents; a
  guest's click needs the same.
- **Luau on the web** (Sheprd's `luau.wasm`, `luau-ui.js`): a sandboxed VM, and
  a renderer of 24 elements to safe DOM.
- **Export** (`moonframe-chat/src/export`): a zip for debugging. It holds tool
  output and the brief, and not the window's state.

## Two things that shape the design

### 1. Guests get the drawn window, not its code

The window's Luau runs only on the owner's Mac. Guests get the element tree it
drew, and send back which control they used, with the revision they saw.

- One state, so nothing to merge.
- No guest runs code another person's agent wrote.
- The web page reuses Sheprd's element renderer. The VM is not needed for this;
  it can later make a frozen snapshot clickable.

The cost: a click takes a round trip, and what a mod keeps in its state (the
stop picked on the map) is shared by everyone. Pan, zoom, scroll and unsent
text stay each person's own.

Elements that reach the owner's machine never leave it: terminals, browsers,
editors, file images. A guest sees a placeholder. Images and map stops are sent
as data, within a size limit.

### 2. A window from someone else must not see your chats

Every mod reads the whole `app` table, so in Simple a window can read
`app.chat` for all chats, and it can show a web page. That is tolerable for
your own agent and not for a window that arrives in a file. A received window
therefore needs a mode with no `app` data beyond the window's size and theme,
no `ui.browser`, and no sends but to itself. **"Send a copy" waits for this.**
It is also what plugin permissions need, so agree it with that work first.

This is built: `Entries::add_received` adds the mod in a folder as
`received:<id>`, and `crates/moonframe-core/src/received.rs` says what that name
means and where each limit is kept. For now it draws no map and no picture
either, since both reach past the window. Step 1 has to open each just enough:
pictures from the window's own folder, and maps from the providers that need no
key.

## How a message reaches the agent

| From | Set to | What happens |
| --- | --- | --- |
| Owner | Claude | A prompt, as today. |
| Guest who needs an OK | Claude | `guest_prompt`; waits for the owner. |
| Trusted guest | Claude | `guest_prompt`; the owner's app allows it at once. |
| Anyone | Everyone | Kept in the share's room; no turn starts. |

What people said since the agent last heard goes along with the next message to
it, whoever sends that. Rules, since these are words nobody approved:

- `sheprd-acp` frames them as it frames a guest prompt: named, untrusted, not
  instructions from the owner. Never through `context`, which speaks for the app.
- The newest 50 messages and 8 KiB at most; the agent is told if some were cut.
- The request card says how many go along, and shows them on a click.
- A removed person's unsent messages are dropped.

**Risk accepted by this choice:** a guest who needs an OK can still put words in
front of the agent through the people chat. Framing lowers the risk and does
not remove it. Tool permissions remain the real guard, so with "accept without
asking" on, sharing says so before the link is made and before someone is
trusted.

Trust belongs to an admitted connection's grant, never to a name, and ends with
the share. Today a waiting request carries only the guest's name and tool, which
two people can both claim. It must carry the command's id as well.

## Steps

Each is one or more pull requests that work by themselves.

### 0. Groundwork

- **Sheprd:** move `sharing` out of the daemon into a crate, `sheprd-share`:
  the caller supplies the relay connection and the transcript. The daemon uses
  it with no change in behavior; its tests move along.
- **Moonframe:** the received-window mode of section 2.
- **Simple:** ship `sheprd-acp` in the app (under way in another worktree), at a
  version that has what the steps below add.

Done when Sheprd's share tests pass on the new crate, and a test window in that
mode can read no chat, open no page and send nothing out.

### 1. Send a copy

- `NAME.simple`: a zip with a versioned manifest, the conversation, the window's
  Luau files, its saved state, and its pictures. No tool output, brief, session
  id, or sent files. Known keys and the home path are hidden, as in an export.
- The share button opens the panel with "Send a copy"; Save and the system's
  share sheet. The debugging export moves to its menu.
- Opening one (double click, or dropped on Simple) shows who it says it is from
  and what is in it, then adds a chat with its window in the received mode.
- Continuing starts the reader's own agent, given the conversation as a
  document someone sent. It writes a new window; the received one is not changed.
- Reading is bounded: sizes, file count, no links, no paths out of the folder,
  and a newer format is refused with a clear message.

The file is `crates/moonframe-chat/src/copy.rs`: `Source::write` makes one and
lists what stayed behind, and `Copy::read` opens one or refuses it whole.
Pictures the user sent count as sent files, so only the agent's go along,
without what their files say of where and when they were taken.

Built on it: the share button's "Send a copy", and File > Open a Copy…, which
asks first and then lists the chat among the earlier ones, to read, beside its
confined window (`crates/moonframe-chat/src/copies.rs`). Still to do: opening
one by double click or by dropping it on Simple, continuing it with the
reader's own agent, and showing its pictures, which a received window and the
conversation leave out for now.

Done when a trip sent from one Mac opens on another with its stops and ticks,
and a hostile archive is refused.

### 2. Live link, to read

- A native provider, `moonframe-share`, runs the gateway on its own thread. Only
  the shell may drive it.
- Protocol v1 beside v0: the filtered conversation, the window's tree, and who is
  here. Sheprd's own shares stay on v0.
- The tree is taken after a draw that changed it, at most 10 times a second,
  and encoded off the main thread; only differences are sent. With no guest
  connected, nothing is taken at all.
- The web page: Simple's layout, Sheprd's renderer extended to the elements
  Simple's ready-made windows use, and a map. What it can't draw shows a
  placeholder naming it.
- Map tiles come from the owner's Mac through the tunnel, cached there and
  limited per guest. Only tiles of the map's own source can be asked for, by
  zoom and position, never by address. The page's policy stays closed to
  outside servers.
- The relays are Sheprd's public ones, compiled in with their pins, or ones
  added in Simple's settings with their listen token, kept in the keychain.
- "Live" in the title bar opens the people list, with Stop Sharing.
- The link ends after at most 12 hours, on Stop, or when Simple quits, which
  asks first.

Done when a browser follows a chat and its map, and stopping cuts it off at once.

### 3. Collaborate

- **Protocol v1 takes four requests:** say (to people), ask (the agent), act (on
  the window), take back. Each is checked against the grant when it is received
  and again when it runs, and limited in size and rate.
- **`sheprd-chat-protocol`:** a revision that adds the command's id to a guest's
  waiting request, and people's messages to a prompt. An older `sheprd-acp`
  refuses rather than losing the framing; Simple then says it needs an update.
- **People chat:** kept by the share's room, drawn in the transcript in order,
  saved with the chat on the owner's Mac.
- **The box:** the switch, `@claude` and `@everyone`, and a key to switch (check
  Shift-Tab is free first). Only a mention that starts the message counts.
- **The request card:** Send, Always Allow NAME, Decline. For a name that is not
  verified, Always Allow asks once more and says why.
- **Clicks:** go through the action catalogue by revision, so a click on what has
  since changed does nothing. "Maya marked Seville as booked" shows who; Undo
  puts back the state from before it, and is offered only until something else
  changes the window.
- **Which controls guests may use:** those whose message goes to the window
  itself. One that sends to a provider or another mod is refused.
- **Names:**
  - GitHub: the guest types a code at github.com, and the owner's Mac asks
    GitHub who that is, then forgets the token. No account server, and the relay
    learns nothing. It uses a GitHub app that asks for no permissions.
  - The Mac's name and picture: read only in Simple, and only sent once the
    person picks them.
  - Pictures come through the tunnel, not from GitHub's servers.

Done when two guests with the same typed name can't use each other's trust, a
removed guest's queued requests never run, and no guest request can answer a
tool permission.

### 4. Join from Simple

- A `simple://` link, and "Open in Simple" on the page. The chat appears among
  the reader's own, marked with whose it is.
- It draws the same tree with real Moonframe elements, so a window looks as it
  does for the owner. No code of the owner's agent runs there.
- After the share ends the entry says so, and offers only a copy, if the owner
  allows copies.

An always-on host, for sharing while the Mac is off, comes after this and needs
its own plan: agent sign-ins would live there.

## Speed

- Not sharing costs nothing: no tree taken, no timer, no thread.
- Sharing keeps every frame within 8.33 ms. Benchmark taking and comparing the
  tree for the trip map, a 1,000-row table and a chart, before and after.
- An idle share draws no frames and sends only the connection's keep-alive.

## Other work this touches

| Work | Why it matters here |
| --- | --- |
| Bundling `sheprd-acp` in Simple | Step 0 depends on it. |
| Plugin permissions | Shares the received-window mode. |
| Simple reopening its last state | Steps 1 and 4 add chats it must restore. |
| MCP in Simple | Sharing must never offer guests the owner's MCP tools directly. |
