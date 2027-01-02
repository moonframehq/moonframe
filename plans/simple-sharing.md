# Sharing a Simple chat

Status (2027-01-02). Step 1 is mostly built, as is the received-window mode
of step 0. Step 2 has read-only chat links and controls. The shared
window is still planned. Step 3 has native document editing over
Sheprd relays. Shared notes
can check guests with GitHub. The guest views of a chat are still to build. See `design/simple-sharing/mockups.luau` for the
agreed design.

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
| Who an invitation is for | One GitHub account, or anyone with the link. With an account, a forwarded link lets nobody in unless the owner says so. |
| How a guest shows who they are | A welcome window of its own (variant B of `design/simple-sign-in/mockups.luau`, picked 2027-01-02). GitHub first; a company's own sign-in (OpenID Connect) comes when someone needs it. |
| Trusting a name that is not verified | Allowed, after a warning that anyone could have typed it. |
| Map tiles | The owner's Mac fetches them and sends them through the tunnel, so the tile server never sees a guest. |
| Which relay | Sheprd's two public relays by default; you can add your own. |
| What merges | The agent, its turns and the window's tree have one writer, the owner's Mac. Data a mod declares shared, and the people chat, are CRDT documents that every participant edits and that merge. |
| CRDT library | Loro, confirmed by the spike in step 0 (numbers there). yrs is the fallback if guests must edit rich text in the browser with Yjs editors. |
| Reuse | The CRDT layer and the share protocol are crates Sheprd uses too, so neither knows of Simple, chats or Luau. |

## What there is already

- **Sheprd's relay share** (`sheprd-share`) handles invitations, expiry,
  revocation, the encrypted gateway and read-only snapshots. The v0 browser
  viewer can follow the conversation. Guests cannot send messages or edits.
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

## Three things that shape the design

### 1. Guests get the drawn window, not its code

The window's Luau runs only on the owner's Mac. Guests get the element tree it
drew, and send back which control they used, with the revision they saw.

- One tree, drawn by one machine, so the window itself has nothing to merge.
  What it draws from can be shared data that merges (section 3).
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

### 3. Shared data merges; the agent does not

Sections 1 and 2 keep code where it is trusted. They do not need every change
to wait on the owner's Mac. A trip's stops, a checklist, a note or the people
chat are data, and several people can change them at once. Those live in CRDT
documents: each participant keeps a copy, edits it at once, and copies merge
to the same result whatever order the changes arrive in.

| Kind of state | Writer | How it travels |
| --- | --- | --- |
| The agent's turns, tool calls, permissions | Owner's Mac only | Filtered conversation, protocol v1 |
| The window's element tree | Owner's Mac only, from its Luau | Tree differences, protocol v1 |
| A mod's shared data (`app.shared`) | Everyone with a grant to act | CRDT updates |
| The people chat | Everyone with a grant to say | CRDT updates, a list |
| Pan, zoom, scroll, unsent text | Each person | Never sent |
| Who is here, where they point | Each person | Presence, never stored |

What this changes:

- A guest's edit to shared data shows at once on their side and needs no
  round trip. A click still goes through the action catalogue when it runs the
  window's code; editing a shared list from the web page does not.
- Undo is per person: the CRDT's history takes back that person's own changes,
  not someone else's made since.
- The agent reads and writes shared data as the owner does, through the
  owner's copy. It sees a guest's edit the way it sees the owner's.
- Copies keep working while someone is offline, and merge on reconnect. With
  the relay holding encrypted updates (step 5), guests can go on while the
  owner's Mac is off; the agent and the window wait for it.
- A sent copy (step 1) can carry a document's snapshot, so the reader's own
  chat starts from the same data.

The crates, so Sheprd can use them for shared notes, todos or memory:

- **`moonframe-sync`**: documents (map, list, text, tree), saved on disk,
  presence, and encoding of updates and snapshots. No transport, no Luau, no
  chat. Merging and saving run on its own thread; the window is woken only
  when a document a view reads changed.
- **`sheprd-share` protocol v1**: a `sync` message carrying a document's id and
  update bytes, checked against the grant (a view-only guest's updates are
  refused whole, not filtered) and limited in size and rate.
- **The Luau side** (Moonframe only): the `shared` native provider. A mod
  reads its documents as `app.shared[<mod>][<doc>]` and changes them only by
  sending `provider:shared` `{ doc, set | insert | move | remove = path }`,
  so each change is a CRDT operation, as a mod's `update` sends rather than
  mutates. Every table is published with an `_id` a path can start from, so a
  click names the row the person saw even after someone moved it. A mod
  writes only its own documents; a received window reads no `app` data, so
  none.

Limits:

- A document is capped in size and operation count; a guest can't grow the
  owner's disk without end. History is compacted when no peer needs it.
- An update that does not decode, or names a document the grant does not
  cover, ends that guest's connection.
- Updates are end-to-end encrypted like the rest of the share; the relay
  stores only ciphertext and never merges.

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

- **Sheprd (available):** `sheprd-share` takes the relay connection and a
  feed of transcript snapshots from its host.
- **Moonframe:** the received-window mode of section 2.
- **Simple:** ship `sheprd-acp` in the app (under way in another worktree), at a
  version that has what the steps below add.
- **Spike, `moonframe-sync`:** the crate of section 3 with Loro behind it, and a
  test mod whose `app.shared` list two Moonframe processes edit over a local
  channel. Measure applying 1,000 remote operations and a 10,000-item snapshot
  load against the frame budget, both off the main thread, and the size on
  disk after a day's edits. Compare yrs on the same test before choosing.

Done when Sheprd's share tests pass on the new crate, a test window in that
mode can read no chat, open no page and send nothing out, and the spike's
numbers and library choice are written here.

**Spike results (2026-12-24).** `crates/moonframe-sync`: `Document` (limits
checked before anything merges), `Syncer` (documents on their own thread,
saved after each burst, one wake per burst) and `DocId`. Its test runs two
copies on two sync threads joined by a channel, not yet two processes; `app.shared`
in Luau is not built. `cargo bench -p moonframe-sync`, release, on a Ryzen AI
Max+ 395 under Linux:

| Measure | Loro | yrs |
| --- | --- | --- |
| 1,000 remote edits, applied one by one | 6.7 ms | 0.9 ms |
| the slowest single remote edit | 0.12 ms | 0.01 ms |
| 1,000 remote edits as one batch | 4.5 ms | 3.8 ms |
| 10,000-item snapshot | 431 KiB | 403 KiB |
| that snapshot, loaded | 0.5 ms | 5.3 ms |
| that snapshot, loaded and read whole | 8.4 ms | 6.7 ms |
| a day: 20,000 edits by 3 copies, made and synced | 309 ms | 397 ms |
| a day: updates sent | 2,100 KiB | 573 KiB |
| a day: snapshot with history | 372 KiB | 127 KiB |
| a day: snapshot without history | 43 KiB | none |

What they say:

- Either library merges a person's edit in far less than a frame: 0.12 ms at
  worst for Loro. A whole large document read takes a frame on either, which is
  why merging and reading stay on the sync thread and the window gets only what
  a view shows.
- yrs is faster and smaller per update: about 30 bytes an edit against Loro's
  100. At people's pace that is 2 MiB for a very busy day, so it does not
  decide the choice.
- Loro keeps full history (372 KiB after the day), which Undo per person and
  "who changed this" need, and can drop it to a 43 KiB state for a newcomer or
  a sent copy. Loro loads lazily, so opening a document costs 0.5 ms until
  something reads it.
- **What decides it:** yrs has no move. A move becomes a delete and an insert,
  so two people moving one stop at once end up with two copies of it. Loro's
  movable list keeps one (the crate's tests check this). Trip stops, checklists
  and Commonplace's outlines are reordered all the time, and Loro also has a
  movable tree for outlines.

Loro stays. Still to measure, as `app.shared` lands: the cost of turning a
changed document into what a view reads, per frame, on the trip map.

**`app.shared` (2026-12-24).** Built: the `shared` provider
(`crates/moonframe-sync/src/provider.rs`, the `shared` feature, on in the
starter and in Simple), its types (`app/providers/shared/types.luau`), and a
test of a Luau mod using it in a window (`e2e::shared_documents`). It
publishes every document whole after each burst, `publish = "latest"`, so a
burst costs the window one update. Not yet:

- Simple's agent is not told of it. A chat's documents already go as Simple's
  shell deletes it (`{ forget = "window-<number>" }`, allowed only to the
  provider's `managers`), and window numbers are never reused. Chats removed
  by the history's retention sweep, in Rust, skip the shell and keep theirs,
  as they keep their accounts and msgvault grants: the sweep should tell the
  shell.
- Publishing only what changed, for documents large enough for it to matter:
  measure first.
- Per-person undo, and presence.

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

**Available in the chat provider.** The native `moonframe-share` crate runs
Sheprd's v0 gateway on a worker thread. It allows one live link at a time
to a connected local chat owned by the shell. Create Link becomes available
once pending, held and queued prompts have been sent or removed; the share
panel says so meanwhile. The chat
program must acknowledge the sharing notice before the host contacts a relay.
If a previously queued prompt arrives during that handshake, setup stops.
Guests see
owner and agent text starting at the click, including replies begun during
setup. The host omits prior entries, Auto and guest prompts, app context,
attachments, tools and reasoning. A scheduled prompt, its turn, and whatever
the agent says afterwards on its own or to Auto stay private until someone
next sends a prompt. A prompt steered into the scheduled turn stays private
too. If history was cut and no turn boundary is left, the guest likewise sees
nothing until a new prompt follows the turn's end. Agent components appear as inert code.
Recognized invitation fragments are masked, but other secrets can still
appear in conversation text. The link lasts up to 12 hours and ends on
stop, chat disconnect, session replacement or app exit.

In Simple, open Share beside a local chat's name and choose **Create Link**.
Once the bar says **Live**, choose **Copy Link**. Anyone with that link can
read new messages. Simple asks macOS and Windows to exclude the invitation
from clipboard history and device sync. On Linux a worker uses Wayland
data control or X11 and marks the link as private for clipboard managers
that honor the hint. A plain copy it cannot
write, as on Wayland with neither data control nor XWayland, falls back to the
window's clipboard without the hint; a link reports the failure. While running, Simple tries to clear
the link after a minute if still present. Clipboard managers may keep it.
**Stop Sharing** disconnects readers. **Cancel** stops a connection in progress.

Only an explicit start contacts the relays. Simple tries Sheprd's San
Francisco and Amsterdam relays concurrently with their built-in QUIC
certificate pins. The first successful connection hosts the link. To use
only a private HTTPS relay, set the following under `[settings]` in
`apps/simple/providers/chat/provider.toml`. The relay must serve the browser
viewer without requiring a listen token. Use its unpadded base64url pin.

```toml
share_relay = { address = "https://relay.example.org", pin = "<QUIC certificate pin>" }
```

The guarded shell's share panel sends `live_link`, `copy_live_link` and
`stop_sharing` to `provider:chat`, each with the chat ID. The panel offers
creation for IDs in `app.chat.live_links`. Copy and stop include the generation
shown when the button was drawn. The native provider keeps the invitation
in memory. Only the active chat ID, generation and link expiry are published
in `app.chat.sharing`. The expiry is absent while connecting.
Run `cargo test --locked -p moonframe-share --lib` for the local relay and
guest test and `cargo test --locked -p moonframe-core --lib simple_copies`
for the panel.

**Still to build**

- Protocol v1 beside v0: the filtered conversation, the window's tree, who is
  here, and `sync` for shared documents, sent to guests and not yet accepted
  from them. Sheprd's own shares stay on v0.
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
- Add private relays in Settings and keep listen tokens in the keychain.
- Show who is connected in the Live panel and ask before quitting while live.

Done when a browser follows a chat and its map, and stopping cuts it off at once.

### 3. Collaborate

**Native editing (2026-12-29).** The owner can use
`moonframe_sync::provider::native_with_editing` to get the provider and a
handle for inviting editors. Each invitation names one existing mod and
document. A guest worker receives a private Loro copy, edits it immediately
with the same four operations as the mod, and receives the other editors'
changes. The owner saves the merged document and publishes it to the window.
Dropping the grant cuts off that editor, including edits still in the queue.
Removing a document ends every grant to it.
One guest edit writes at most 64 KiB, a document past 2 MiB takes no more guest
edits (one that tries is disconnected and told why), and no edit nests it
deeper than 32 tables and lists.

**Relay editing.** Enable the `editing` feature of `moonframe-share` and use
`moonframe_share::editing` on a background Tokio runtime. Live Links remain
read-only. The document transport is separate from the transcript and only
runs when a native owner starts it.

1. Call `Server::listen(Relay::public())` or supply only the configured
   private relay. Each server holds a single pinned QUIC listener. Call
   `server.invite(&invitations, owner, doc, lifetime)` once per guest.
   The owner chooses a specific existing document. Keep the returned
   `Host` to keep the grant alive. Drop it to revoke this guest.
2. Deliver `host.invitation()` privately. Treat the entire link as a
   credential. The first recipient to authenticate can edit until the
   grant ends. It does not verify a person's name. Rejoining needs a
   new invitation. Each guest has a relay dial key and a separate pair
   of temporary identities pinned inside a Sheprd session tunnel.
3. On the guest, call `Client::new(Relay::public()).join(link)`. The
   receiver selects among its own trusted endpoints and pins. Read
   `guest.value()` and `guest.revision()` together. Wait on
   `guest.changed()` for pushes, or send `guest.edit(revision, edit)`.
   A stale action gets a fresh view and must be reconsidered by the user.

Only current JSON values with row ids cross the tunnel. The host keeps
each editor's Loro replica in process. Its snapshot includes deleted
history and never leaves the owner. The wire accepts set, insert, move
and remove, bounded to 64 KiB and 32 requests per second. The owner
acknowledges changes after merging and sends full views up to 2 MiB.
Structured document edits still wait for a round trip and require an
online owner. Their browser and Simple editing controls remain open.

**Shared note in Simple.** Open Shared note in the title bar, check your
display name and choose Start blank note. Copy one-use invite for each
guest. They paste it in the same panel in Simple and press Enter. Anyone
with an unused invitation can read and edit that note. Names are
self-reported. Keep the invitation private. A Live Link stays read-only.

One note holds up to 8 KiB of plain text and eight people including the
host. Each guest uses a separate encrypted tunnel on the same listener.
The note starts blank and shares no chat or agent state. Closing the panel
hides your cursor and keeps you connected. Leave or close the originating
window to disconnect. End for all or closing the host window ends the
session, which also expires after 12 hours. Copy text you want to keep.

Typing updates the local draft immediately. While an edit is in flight,
later keystrokes stay local until its reply. The host merges separate
changes and orders simultaneous insertions. If replacements overlap, the
writer can copy their draft and switch to the live text. This conservative
merge treats distant changes in one batch as a single replacement.
Presence and cursors live only for the connection. Cursor movement sends
byte offsets without note text. The panel shows named previews and GPUI
paints inline carets when its draft matches the confirmed text.

**GitHub accounts (2027-01-02).** When `github_client_id` is set in
`apps/simple/providers/chat/provider.toml`, the host chooses who each
invitation is for.

- **One GitHub account:** the host types a username. Simple looks up its
  numeric id and compares that, so a login that was given up and taken by
  someone else does not pass. The guest goes straight to the GitHub code.
- **Anyone with the link:** the guest picks GitHub or a typed name. The
  first to open it gets in, as before.
- **Another account:** the guest may ask to be let in. The host sees their
  checked account and whose invitation they used, and answers Let In or
  Decline. Nothing of the note, nor who is in it, is sent before that.
- **Remove** takes someone out at once and ends their connection.

The code comes from the host's computer, which asks GitHub whose sign-in it
was and drops the token. The relay sees none of it. The guest's Simple
opens a fixed github.com address, never one the host sends. A mark beside a
name means the host's Simple checked it. Other guests take the host's word,
and the host's own name is not checked.

These invitations speak `simple/note/2` and start with
`simple://note/v2/share/#`. An older Simple refuses them. Without a client
id, invitations stay `v1` and work with older versions. The code is
`crates/moonframe-share/src/editing/note/door.rs` and `github.rs`.

What remains possible:

- Someone holding a stolen invitation can send its code to the person it is
  for and have them enter it. The welcome window warns against that, the
  host sees who came in, and Remove ends it.
- An invitation is still used once. Whoever opens it first uses it up, even
  when they are turned away, and the host makes another.

To get a client id, register a **GitHub App** (Settings, Developer settings,
GitHub Apps) with no permissions, the webhook off, **Enable Device Flow** on
and installable by any account. Use its client id, no secret. Simple refuses
a token that carries any OAuth scope. Never reuse the `github` provider's
app, which reads private repositories.

Run `cargo test -p moonframe-share --features editing --lib` for the loopback
relay. The ignored tests `public_owner_and_guest_round_trip` and
`public_relay_edits_round_trip` use synthetic documents on the public pool.

Run `cargo test -p moonframe-sync --features provider` for concurrent edits,
isolation and revocation. Run `cargo test -p moonframe --features shared,markdown --lib e2e::shared_documents`
for a guest and a real Luau window editing the same checklist.

**Still to build**

- **Protocol v1 takes five requests:** say (to people), ask (the agent), act (on
  the window), sync (shared data), take back. Each is checked against the grant
  when it is received and again when it runs, and limited in size and rate.
- **Shared data:** guests' `sync` updates are accepted for the documents their
  grant covers. The web page edits the ready-made views' shared lists and
  checks without a round trip.
- **`sheprd-chat-protocol`:** a revision that adds the command's id to a guest's
  waiting request, and people's messages to a prompt. An older `sheprd-acp`
  refuses rather than losing the framing; Simple then says it needs an update.
- **People chat:** a shared document, a list of messages, drawn in the
  transcript in order, saved with the chat on the owner's Mac. Its order is the
  CRDT's, so everyone sees the same; a message to the agent is placed in it
  where the owner's Mac received it.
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
  - GitHub: built for shared notes (above). A chat's guests go through the
    same door. Those in a browser need it in Sheprd's viewer too.
  - Remembering people: offer someone checked before with one click, and
    suggest the access they had. Trust still ends with each share.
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
- It keeps its own copy of the shared documents, so edits show at once and
  survive a dropped connection.
- After the share ends the entry says so, and offers only a copy, if the owner
  allows copies.

### 5. While the owner is away

- The relay keeps a share's encrypted updates for a limited time and size, so
  people who join from Simple go on editing shared data and talking while the
  owner's Mac is off, and the owner's copy catches up when it is back.
- The agent and the window's tree still need the owner's Mac; they show as
  paused, with when they were last seen.
- Browser guests need a live peer to fetch from, so they see only a "not
  available now" page.

An always-on host, for the agent while the Mac is off, needs its own plan:
agent sign-ins would live there.

## Speed

- Not sharing costs nothing: no tree taken, no timer, no thread.
- Sharing keeps every frame within 8.33 ms. Benchmark taking and comparing the
  tree for the trip map, a 1,000-row table and a chart, before and after.
- An idle share draws no frames and sends only the connection's keep-alive.
- Remote updates are decoded and merged on `moonframe-sync`'s thread, and a
  burst wakes the window once. A document no visible view reads wakes nothing.
- Saving a document is batched off the main thread, never per operation.

## Other work this touches

| Work | Why it matters here |
| --- | --- |
| Bundling `sheprd-acp` in Simple | Step 0 depends on it. |
| Plugin permissions | Shares the received-window mode. |
| Simple reopening its last state | Steps 1 and 4 add chats it must restore. |
| MCP in Simple | Sharing must never offer guests the owner's MCP tools directly. |
| Sheprd notes, todos, memory | Candidates to sync with `moonframe-sync` over the same protocol. |
| Commonplace, Folio | Collaborative editing would use the same documents (text and tree). |
