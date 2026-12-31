# Agents at work on one UI

Status (2026-12-24): steps 1 and 3 are built, the agents' pointers and shared
boards; the other steps are not. "Built in step 1" and "Built in step 3" below
say where they differ from this plan. The looks were
drawn first:
`design/simple-agent-clicks/` (`mockups.luau`, `together.luau`, `notes.luau`, `pins.luau`).

You see an agent use a window: its own pointer goes to what it clicks. It can
show you how something is done, or present what it made. Several agents, from one
chat or many, work on the same UI at once, and talk about it in threads pinned
to what they are about. Later the agents can be on different computers.

## Decisions

Agreed with the person:

| Question | Decision |
| --- | --- |
| How an agent shows itself | Three ways, and the agent picks: a pointer when it does something, a spotlight when it shows how, a presentation when it goes through the result. |
| Its looks | It picks a name, a color and a cursor. |
| The mouse | Never the system's. All of it happens inside the app. |
| Several agents | Both: one chat that starts helpers, and separate chats that open the same board. |
| Reads and writes | Many read, one writes, per part of a board and not per board. |
| Agents that disagree | Numbered pins on the UI, the talk in the chat (mockup C of `notes.luau`). The thread floats over the UI when the chat is hidden, or when the choice is yours. Nothing in the UI moves for it. |
| Two computers | One host for each board. While it is off, the others only read. |

Proposed here, to correct if wrong: the limits and times below, that helpers are
real chats, and what an agent does when a part is held (other work first, then a
short wait, then it asks you).

## What there is already

- **Acting on a view.** `look`, `act` and `run` (`moonframe/src/agent_access.rs`)
  click, fill, press and select in a mod with `agents = true`, through the
  element's own messages. Nothing shows it, and a click is as fast as the call.
- **Where elements are.** Inspect wraps every drawn node in `Tracked` and records
  its bounds, clip and corners (`moonframe/src/inspect.rs`), only while inspecting.
- **An outline that glides**, and stands still with reduced motion
  (`moonframe/src/overlay/highlight.rs`).
- **Clicks checked by revision**, refused as stale (`view_access/actions.rs`).
- **Diagrams with a lock and a revision** for each (`moonframe-diagrams/src/store.rs`),
  for diagrams sent through the diagrams server.
- **Operations and undo on a document** (`moonframe-edit`), for video edits.
- **Who asks**: a server offered to a chat can be given `{agent}` and `{window}`
  (`moonframe-providers/src/mcp.rs`). The app's own server is given neither.

What stands in the way:

1. `look` names an element by its place in the tree (`e0.3`) or its public
   action; Inspect by its drawn path. Nothing links the two.
2. A view that draws itself (`ui.diagram`, maps, charts) is one element. An agent
   reads a diagram's shapes as text and can't tell where they are.
3. A window belongs to one chat, and a diagram in it is written in its
   `main.luau`. Several agents would rewrite one file.
4. Every mod reads the whole `app` table, so a board's contents must never be
   shared there.

## 1. Where is this item?

The one thing that the pointer, spotlight, presentation and pins all need.

A **spot** is `{ mod, element, item? }`: an element, and the part of it when it
draws itself (a shape of a diagram, a row of a table, a stop on a map).

- **Elements.** The spots wanted are resolved to nodes once a frame, with the
  walk `look` uses, and only those nodes are wrapped in `Tracked`. With none
  wanted, drawing does no extra work. Check that nodes drawn from a cache
  (`render/cached.rs`) are still found.
- **Items.** A hosted view may answer `locate(item) -> bounds`, and `reveal(item)`
  to bring it into view. Diagrams first: the view has this geometry for drawing.
  A view that answers neither gets its pins on the whole of it.
- **Out of sight.** A spot answers `shown`, `scrolled away` with a direction, or
  `gone`. Scrolled away: the agent's pointer has it revealed, a pin becomes a
  count at that edge. Gone: the thread stays in the chat, marked as removed.
- **Lasting names.** A pin needs one: a list row's `key`, a shape's `id`, a
  public action's `id`. A place in the tree is good for one click and never for a
  pin. `--check` warns when a window's list has rows with no key.

Web pages and terminals are one spot each.

## 2. How an agent shows itself

Drawn by the app over the window, so a window's code can neither hide nor fake it.

| Way | For | What shows |
| --- | --- | --- |
| `do` | Working | The pointer glides, the target is outlined, then the click. Typed text appears as it is filled in. |
| `show` | "How do I…?" | The rest dims, a caption says the step. You click, or press Do it for me, Back or Next. |
| `present` | Going through the result | The view goes from part to part with a line about each. Play, pause and `1 / 6`. |

- **Show, then act.** The order is: reveal, move, outline, check again that the
  element is the same, act. If it changed on the way the call is refused, and the
  agent looks again. About 0.4 s a step, shorter in long runs, at most 2 s a
  call. The wait is on the server's thread, never the window's.
- **No one watching, no wait.** With the window hidden or on another chat the act
  goes at once. With reduced motion the pointer appears in place.
- **You win.** A click or key of yours in that window pauses its agents. A pill
  says who is using the window, with Pause and Stop.
- **Asks first.** A control can be marked `asks`, as commands can. The app then
  asks you before an agent's click on it, whatever the chat's mode.
- **Looks.** A name (at most 24 characters, one line, never yours), one of eight
  colors tuned for light and dark, one of a few cursors. Two agents on a board
  never share a color: the second gets the nearest free one. The pointer always
  leads to its chat, whatever name it took.
- **Seen on any color.** Pointers, outlines and pins have a thin edge in the
  window's background color, so a green outline still shows on a green bar.

The identity comes from the server's arguments, given by the app, never from a
tool's. As those can be read on this computer, a chat also gets a pass in a file,
as the accounts server does.

## 3. Boards

A **board** is data with a name of its own that windows show: a diagram, a table,
a plan. The window's code stays the chat's; the board is nobody's in particular.

```text
board   { id, title, kind, revision }
item    { id, kind, fields, order, revision, by }
change  { id, by, seen, ops: [ put | set | move | remove ] }
```

**Three rules for reads and writes**, as SQLite has readers that never wait and
one writer at a time, but for a part and not for the whole:

1. **A read never waits.** It gets the last finished revision, or what changed
   since one.
2. **A write is small.** The host applies changes one at a time, each whole or
   not at all. `seen` is the revision the writer looked at. If a field it sets has
   changed since, the change is refused, with what is there now. Two agents that
   set different fields of one item both succeed.
3. **A claim covers longer work.** An agent claims items or a group. Others read
   them; their writes are refused, naming the holder. A claim ends when it is
   released, the turn ends, the agent stops, or two minutes pass with no write.

- You need no claim and are refused by none. The holder is told what you changed.
- A claim is taken whole or not at all, and a wait for one lasts at most 30 s,
  refused at once where two agents would wait for each other.
- Undo is per author: it puts back what a change set, unless it was set again
  since. Removed items are kept for that, the newest 5,000 or so of a board.
- A change's `id` makes sending it twice harmless.
- Pointers, drafts and who is here are sent live and never saved.
- Limits: 5,000 items and 8 MiB a board, about 1,000 shapes and links a page (what a
  window draws), 900 operations a change.

**The code** of a window still has one writer: its own chat, unless you hand it
over. Agents of other chats change the board.

**Where it lives.** A crate, `moonframe-boards`: the model and rules with no GPUI,
then a provider that keeps boards in a SQLite file of its own. The app that
opened that file first is the host, and other processes ask it over a socket.
A window asks for a board and is sent its changes as messages, as the `msgvault`
provider does. Nothing of a board is in `app`.

**In Luau**, `diagram-board` takes `board = "<id>"` in place of `pages`. What it
now keeps as the user's changes over the parent's become changes to the board.
Next `listing`, then a plain hook for any window.

**For agents**, a server `moonframe-boards`: `board_list`, `board_open`,
`board_read`, `board_change`, `board_claim`, `board_release`, `board_note`.

### No CRDT for boards

A CRDT merges edits made apart. It can't tell that two valid edits contradict
each other, so claims and threads would still be needed. With one host there is
one order and nothing to merge. Pi Roam does the same: rows on a server, each
write only what it names, and an ordered log for text people type together.

Text written by two at once is the exception, and gets such a log in step 6.
Editing on both sides while apart would be the reason to look again. Lasting ids
and small operations keep that open.

## 4. Threads

A thread belongs to the board and is about one or more spots. Every chat with the
board open shows it.

- On the UI: a numbered pin on each spot, in the color of its state: under
  discussion, yours or answered.
- In the chat: the thread, with its state: open, settled, or yours to answer.
- Pointing at a pin outlines its spots. With the chat in sight, its thread there
  is brought into view and highlighted. With the chat hidden, or showing in
  another window, the thread floats over the UI instead, so nobody reads the same
  words twice. Pointing at a thread in the chat outlines its spots too.
- A choice that is yours always floats with its buttons, chat in sight or not.
- What floats never covers the spots it is about. It goes below, above or beside
  them, whichever has room, and to the window's edge when none has.
- Settled: the thread says what changed, old value crossed out, with Undo, and
  its pins go.
- A thread is for a clash, a missing fact or a question, not for approval.
- Whoever holds the item, else whoever made it, changes it. Others ask.
- After two replies from each agent the thread is yours, with the choices as
  buttons. Your word settles it.

What agents write to each other comes from agents: a chat is given it framed as
another agent's words, never as yours.

## 5. Several agents

**Helpers.** "Get 3 agents on this": the chat's agent proposes the split, and the
app asks you, saying how many and on which model. Each helper is a chat of its
own under yours, with its own pointer, that you can open, steer or stop.

- At most five at once, and a helper starts none.
- A helper may do no more unasked than its parent, and gets its board and task,
  not your conversation.
- Only the shell starts chats today (`starters`), and it stays so: the agent's
  command goes to the shell.
- An agent's own sub-agents share its connection, so their pointers show as one
  agent. On a board each is an author of its own ("Built in step 3").

**Another chat.** "Open the order flow" in a new chat finds the board by name.
You opening it is the permission. An agent that wants one you did not name has
the app ask you. A chat can leave a board; a board goes only when you delete it.

**Private data.** A table of msgvault results is a board that holds references,
not messages: the rows stay with the provider. Sharing it with a second chat asks
first, gives that chat those results and no search of its own, and can be taken
back.

## 6. Two computers

Follows [Sharing a Simple chat](simple-sharing.md), whose relay link, people,
names and trust it uses. Sheprd's shares are read only today.

- The host's changes go to the guest, who sends back requests. The guest's app
  shows its own change at once and takes it back if the host refuses.
- A guest's agent runs on the guest's computer and reaches one board: no files,
  accounts, other chats or window code. It is shown as theirs.
- You can remove someone at any time from the
  people list. Their claims go with them.
- What a guest's agent writes is from outside, and framed so for yours.
- Host off or link lost: the board stays readable as it was last seen.

The protocol between two processes on one Mac (step 3) is made to be this one.

## Steps

Each is one or more pull requests that work by themselves.

| | What | Done when |
| --- | --- | --- |
| 1 | Spots for elements; identity in the app's server; the pointer, pill, pause and `asks` | An agent ticks three boxes in a Simple window, one of them scrolled away, and you see each before it happens. Clicking there yourself stops it. |
| 2 | `locate` and `reveal` for `ui.diagram`; the spotlight and the presentation | An agent shows how to rename a shape, and presents a diagram in parts. |
| 3 | `moonframe-boards` and `diagram-board` on it; a second chat opens the same one | Two chats, then two processes, edit one diagram. A thousand random changes from four writers leave all with the same board and lose none. |
| 4 | Claims, threads and pins, helpers | Three helpers finish one diagram. One clash is settled by them, another comes to you. |
| 5 | Tables: `listing`, and msgvault by reference | A second chat works on a table of results after you allow it, and can search nothing. |
| 6 | The relay: read, then edit, then text typed together | Agents on two Macs edit one board. Removing the guest stops theirs at once. |

### Built in step 1

`crates/moonframe/src/presence.rs` has the pointers, `render/spots.rs` finds
where the element is drawn, and `agent_access.rs` paces the acts.

- **A chat's pass** is checked on every call, as the boards do, since Pause and
  Stop go by whose agent asks. An agent with no window of its own speaks for no
  chat, so it is held while any is. A program of the user's that reads the pass
  files could still pass for a chat.
- **A pause waits up to 45 seconds**, then the call says the user is using the
  window. A pause is forgotten a minute later; Stop holds until Allow.
- **A click or a key in the view pauses its agent**: typing in a field or
  terminal there, the keys of a row, dialog or shortcut of its mod, and any key
  after a press in it. Keys that go elsewhere do not.
- **A list's rows are named by their index**, not their place among the rows
  built, so scrolling one into view keeps its `ref`.
- **Every window that draws a mod** has them: the main one, a mod's own, and
  Settings, whose pages are mods. An agent's pointer and pill are in the window
  its element is in, the act runs in that window, and a question about it is
  asked over it (`Presence`'s `Home`).
- **Cost** of a frame of 500 rows with a button each, in release: 14.5 ms before
  and 14.3 ms after with no agent, 14.3 ms with one on its way, 15.9 ms with
  twenty (`e2e::agent_presence_bench`).
- **Providers that use a view** (`moonframe.view`) are refused a control with
  `asks`: nobody is there to ask.

### The shell, and pointing

- **`point`** sends an agent's pointer to an element, which glows, with a line
  of the agent's beside it. It does nothing to the element, so it never asks,
  and the user's next press anywhere takes it away without pausing the agent.
  The glow breathes four times, then stands still: no frames are drawn for it.
  It is the first part of `show`; nothing dims yet, and there is no Back or Next.
- **Simple's shell offers its view as `"ask"`**: agents see its controls and
  point at them. The shell holds the message box and the answers to agents' own
  questions, so the app asks the user before each act there, but a click on a
  control marked `asks = false` (the activity bar, Home, New chat, the panel).
  A new control asks until someone marks it.
- **What is said stays unread**: looking at the shell lists what there is to
  use, and neither texts nor what the user typed.

### Built in step 3

`crates/moonframe-boards` keeps the boards, `app/components/diagram-board.luau`
draws one with its `board` prop, and Simple's chats draw on them.

- **The app asks once for each chat and board** when a chat opens a board
  another chat made. Naming the board in the chat does not count as a yes yet:
  the app cannot tell the person's words from an agent's.
- **Agents have `board_undo`** too. It takes back their own last change and
  leaves what others changed since.
- **Claims** are step 4. Until then two agents can work on
  the same shape, and the later one is refused and reads it again.
- **A chat's sub-agents are authors of their own**. The chat pass grants
  access. Author names help cooperating agents avoid overwriting unseen edits
  or undoing one another's work. A dishonest agent process can report false
  calls or parents, so these names do not authenticate agents within a chat.
  Claude Code supplies a call ID. The app looks for a pending or running call
  in the last 128 entries of each matching transcript, retrying after 10 and
  40 ms. The main agent has a separate name from clients without IDs, which
  still share the original chat name. A helper's name uses a digest of its
  full parent ID. An unrecognized call gets a fresh name every time and cannot
  undo. This includes steps past the 64 that Sheprd lists for each helper.
- **A copy of a chat holds its boards as they were when it was sent**, as
  far as they fit in the 1 MiB of saved state a copy has. Its reader can change them, for themselves only. One that
  does not fit is listed with what the copy leaves out.
- **A change made in a window counts as yours**, for undo too. An agent writes
  its window's code, so that code can make a change that reads as yours, on the
  boards its chat may use. Telling your hand from the window's needs the host
  to draw the board's tools.
- **The user's apps show each other a pass**, made from a key beside the boards
  file, as the socket between them does whatever it is asked. An agent's own
  socket takes only that chat's pass. As with a chat's pass, a program of the
  user's that reads the key could use it.
- **Removing a page or a shape takes what stands on it**, and moving one to
  another page takes its links. It is refused when someone else worked on any of
  that since; an undo leaves it to them instead.
- **Nothing on screen deletes a board.** The provider can (`remove`, for the
  mods in `[settings] managers`).

### Built in step 4 so far

Threads and pins, on the diagram board. Claims, helpers and the thread in the chat
are not built.

- **Threads are kept beside the shapes** (`moonframe-boards/src/threads.rs`), so
  undoing a drawing leaves what was said, and no drawing tool can write as someone
  else. Agents have one tool for them, `board_note`.
- **Two replies each** hold in the app, not in a prompt: then the thread is yours,
  and no agent adds to it or settles it before you do.
- **Pins take their color from the state**, not from who began the thread. An
  agent picks its pointer's color, which a board in another app cannot know.
- **An answer waits for the agent.** It reads it the next time it uses the board.
  Nothing prompts an idle chat, since that would let one chat's agent start
  another's; the card says so.
- **Your words come from the window**, whose code an agent writes. So where another
  chat's agents take part, the app shows you the very words and asks before they
  count as yours, and drops them if more was said meanwhile
  (`moonframe-boards/src/answers.rs`). Among a chat's own agents nothing is asked,
  and the answer is kept as said in that window. Changes to shapes made there
  still count as yours, as in step 3.
- **A pin follows a pan in Rust.** The card is out of sight while the view moves
  and comes back 150 ms after it rests.
- **Cost** of a frame of 1,000 shapes, in release: 1.0 ms without pins and 1.3 ms
  with 50 at 60 % zoom; 3.3 ms and 5.5 ms with every shape in view and 400 pins
  drawn (`diagram::bench::frames_with_pins`).
- **Left for later:** the old value crossed out with Undo in a settled thread, pins
  on tables and charts, and threads in a copy of a chat.

Steps 1 and 3 do not depend on each other and can be built at the same time.
Step 6 waits for steps 0 to 3 of the sharing plan.

## Speed

- With no agent at work: no wrapped node, timer or frame more than today.
- A pointer moving redraws within 8.33 ms, and pins follow a pan at full rate.
- The SQLite file, the socket and applying changes stay off the main thread.
- Measure before and after: `just tabbench`; a benchmark of a 1,000-row list with
  20 spots; applying 500 operations to a board of 5,000 items.

## Other work this touches

- #677 changes `inspect.rs`, `render.rs` and `view_access.rs`. Start step 1 after
  it, or agree on the seams.
- #677, #681 and #682 all change the brief in `simple-chat.luau`.
- `view_access.rs`, `render.rs` and Simple's `main.luau` are at or near 1,000
  lines, so each new part is a module of its own.
- Diagrams sent through `moonframe mcp diagrams` keep working, and move onto
  boards once step 3 holds.

## Open questions

1. Are helpers kept in Earlier Chats once done, or folded into their parent?
2. Does a helper use its parent's model, or a cheaper one by default?
3. Should an always-on host come after step 6? It needs its own plan, as the
   sharing plan says.
