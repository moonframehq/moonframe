# Tailor: apps that improve from how they are used

Status (2026-12-06): implemented (phases 1–5). Decided: the name
Tailor, and the writer and proposer run on the user's own agent through
`acp`, as Make it yours does.

- **Log (`crates/moonframe-activity`, host hooks in `crates/moonframe`)**:
  local `activity.sqlite` / `activity-<profile>.sqlite` (WAL, coalescing
  writer thread, bounded non-blocking `try_send` channel, 30-day raw
  retention, field names only, scroll/typing burst coalescing, per-app
  pause/enable with opt-in for cask-installed apps).
- **Miners & memories**: deterministic idle miners (launch rituals,
  repeat bursts, 2-gram sequences, mouse-only frequent actions, slow
  actions, palette misses, agent undos), durable SQLite aggregates,
  Markdown + YAML frontmatter memory files (`memory/<profile>/` +
  `MEMORY.md`, decay & floor, permanent `rejected` protection), wired
  into Make it yours's `brief.rs`, and cross-app promotion to
  `memory-user/`.
- **Consent, suggestions & outcome tracking**: explicit per-app agent
  consent naming agent & model (re-asked on change), audit log of exact
  inputs sent, daily writer (`Allow::Read`) & proposer (`Allow::App`)
  runs via host-only `acp` senders, Keep/Undo/Never cards, usage-limit
  guardrail, and 14-day outcome measurement.
- **UI**: Developer tools **Activity** tab (`app/mods/devtools-activity`),
  strictly gated through `app:devtools` for trusted devtools mods only.

Today an app changes only when the user asks: they open Make it yours
(sparkles → `feedback` mod → `acp` provider), describe the change, and an
agent edits the app's folder, with `history` ready to undo it. Tailor
does the asking for them. The host keeps a local log of what the user
does, distils it into short memories (habits, friction, preferences), and
turns the strongest ones into changes the user can accept or undo with
one click, or that apply on their own when they are small.

Three loops, each useful without the next:

1. **Log**: what happened, cheap and local.
2. **Remember**: what it means, as memory files an agent can read.
3. **Improve**: what to change, through the Make it yours pipeline we
   already have, and whether the change helped.

## 1. The activity log

### 1.1 Where to record

Every interaction that matters already passes one place: a control's
message delivered to a module (`crates/moonframe-core/src/workspace/messages.rs`),
plus keys (`keys.rs`), menus (`menus.rs`) and the command palette. A
message is semantic (`toggle_sidebar`, `open = id`), so it is a better
event than a pixel click, and it survives restyling.

Record at those choke points in the host, never in each mod, so every
app (starter, Moonmux, Riptide, Chorus...) gets it for free.

### 1.2 What an event holds

```
time, app (profile), mod, instance, view path,
via   = click | key | menu | palette | drag | scroll | type,
msg   = message name and the *names* of its fields, never their values,
shortcut = the key chord when via = key,
dur   = dwell / time since the previous event,
frame = the frame's cost when it was slow (from the perf log)
```

Window level events too: launch, quit, focus, resize, panel opened,
closed or resized, split moved, tab switched, theme changed.

Derived signals, computed when logged or later:

- **Repeats**: the same message three times in a second (a dead button,
  a slow response).
- **Undo of an agent's change**: `history` marks a run's start, so an
  undo past one is the strongest "no" there is.
- **The same fix every launch**: a panel resized to the same width, a
  sidebar closed, a sort changed back. The default is wrong.
- **Palette misses**: a search that ends with Escape or no result names
  a command the user expected.
- **Mouse for a frequent action** with no shortcut, or a shortcut the
  user never learned.
- **Never used**: features that cost space and are never touched.
- **Slow actions**: a message whose handling made a frame slow.
- **Make it yours runs**: that one was started, its `acp` run id, and
  whether its change was kept or undone. Never the prompt's text, which
  may hold pasted code or messages; it stays only in `acp`'s own saved
  runs, where the user typed it.

### 1.3 Privacy, by default

- The log is local: no event, raw or counted, leaves the machine on its
  own. What goes to an agent is a separate choice (1.5).
- No content: field names, not values; for typing, a count; no prompt
  text; nothing from terminals, mail bodies, chat or file contents.
- Per app, on by default for the user's own apps, asked for apps
  installed from a cask.
- Visible: a devtools **Activity** tab shows the raw log, with pause,
  forget a day, forget all.
- Kept 30 days raw; aggregates kept longer (counts, not events).
- Host owned: mods cannot read the raw log. Only the distiller does.

### 1.4 Speed

A log write is a struct pushed on a bounded channel, never I/O on the
main thread; full channel drops the event. A writer thread batches into
SQLite (the `moonframe-store` pattern: one transaction, WAL). Scroll and
typing coalesce into one event per burst. Measure with `just tabbench`
and `MOONFRAME_FRAME_LOG` before and after; the budget is well under
10 µs per event on the main thread.

Storage: `activity.sqlite` in the profile's state folder, from a new
crate `moonframe-activity` (keeps the feature out of shared files).

### 1.5 Consent for agent runs

The writer (2.1) and the proposer (3.2) run on the user's own agent, and
an agent may send its prompt to a remote model. Logging consent never
covers that, so those runs need their own:

- Off until the user turns them on, per app, in a dialog that names the
  agent and its model, says that usage summaries go to it, and shows an
  example of what is sent.
- Each run's exact input (aggregates, memories, the guide) is kept and
  shown in the Activity tab beside the run, so the user can see what
  went out.
- Turning it off stops runs at once; the log and the miners carry on,
  and their memories stay local.
- Changing the agent or its model asks again.

## 2. Memories

### 2.1 Two distillers

**Miners**, plain Rust, no model, run on idle (after a minute without
input, at most hourly): counts, n-grams of messages ("after `open` the
user always does `split_right`"), launch-start rituals, the derived
signals above. Cheap, deterministic, testable.

**The writer**, an agent run through `acp`, only with the consent of
1.5, at most daily and only when the miners found something new: it gets the miners' aggregates (never raw
events), the current memories, and the app's guide, and writes or
updates memory files. It may merge, reword, and drop memories; it never
edits the app.

### 2.2 The memory file

Same shape as the agents' own memories, so any agent can read them:

```markdown
---
name: sidebar-closed-on-launch
description: closes the sidebar within 10 s of 9 of the last 10 launches
type: habit | friction | preference | idea | rejected
app: moonmux
evidence: { seen: 9, of: 10, since: 2026-11-20 }
confidence: 0.86
---
The user closes the sidebar right after launch and opens it with ⌘B
when they need it.

**Suggest:** start with the sidebar closed.
```

Kept in the app's state folder (`memory/`), with an index like
`MEMORY.md`. Confidence decays when the habit stops; a memory under a
floor is dropped. **`rejected`** memories record a change the user undid
or dismissed, so it is never proposed again.

### 2.3 Who reads them

- Make it yours: its brief gets the app's memories, so a vague request
  ("make this nicer") is shaped by real use.
- The improve loop (3).
- Upstream: for an app we ship, the user may send distilled memories
  (not events) to its developer, by hand, as an issue. Later, maybe.

## 3. Improvements

### 3.1 Three sizes of change

| Size | Example | How |
|------|---------|-----|
| Setting | sidebar closed at launch, width 280 | state only, applies at once |
| Small | a shortcut, a palette alias, a default sort | agent edit, auto with undo |
| Larger | a new toolbar button, reordered panel | agent edit, as a suggestion |

The user picks the level per app: **off** (until the consent of 1.5 is
given), **suggest** (the default once it is), **apply small**. Setting
changes come from the miners alone and need no agent run.

### 3.2 A suggestion

The proposer, an agent run with the consent of 1.5, works in a copy of
the app folder (or with a `history` mark), then the host checks its
change before the user sees anything:

1. the app's check command passes (types, lint);
2. a capture before and after (`MOONFRAME_CAPTURE`) for the card;
3. no new slow frames in a short replay of the related messages.

The card says what was seen, what changes, and shows both pictures:
**Keep**, **Undo**, **Never**. A suggestion that fails a check is dropped
and logged, not shown.

### 3.3 Did it help?

Every change names the signal it should move ("sidebar closed after
launch: 9 of 10"). Two weeks later the miners measure again. Better: the
memory is marked done. Same or worse, or undone: a `rejected` memory, and
the change is offered for undo.

### 3.4 Guardrails

- At most one suggestion a day per app; none while the user is busy.
- Never touches data, accounts, providers' permissions, or anything
  outside the app's folder.
- Every change is one `history` snapshot, undoable from the card later.
- An agent run costs money: count it in the usage meter, and stop when
  the plan's limit is near.

## 4. Phases

1. **Log**: `moonframe-activity`, host hooks, the Activity devtools tab,
   retention. Benchmark numbers in the PR.
2. **Miners and memories**: aggregates, memory files, a Memories view.
3. **Suggestions**: writer and proposer runs through `acp`, checks,
   cards, Keep/Undo/Never.
4. **Apply small and measure**: auto apply, outcome tracking, rejected
   memories.
5. **Across apps**: habits shared by every app (shortcut style, density,
   theme) as user-level memories.

## 5. Open questions

- Settings-size changes need app state a host can set without code
  (panel widths, open panels): which apps expose it today?
- Stable names: is mod + message name enough, or do views need ids?
- One log per profile, or one per user with app as a column?
