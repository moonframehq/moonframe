# One Luau for Moonframe and Sheprd

Status (2026-12-29): the sandbox of step 1 is in Moonkit
([moonkit#10](https://github.com/moonframehq/moonkit/pull/10)); Moonframe and
Sheprd moving to it are in review. Making the Moonframe window Sheprd's default
has started.

The plan comes from reading Moonframe at `2c67da5d43` (Simple 1.11.164), Sheprd
at `2011686c0b` and Moonkit at `8a0bf17`. Check the code again before starting
a step.

Sheprd has a Luau of its own for chat blocks and mods: a sandbox, a set of
elements and the code that draws them. Moonframe has all three too. This plan
keeps one of each: the sandbox and the rules in Moonkit, the elements and the
drawing in Moonframe, and in Sheprd only what is about Sheprd.

## What prompted it

An agent in a Simple chat on another computer answered with a `sheprd-luau`
block. Simple showed its source. The same block runs as an interactive view in
Sheprd on the desktop, iOS, Android and the web page of a shared chat.

## What there is today

| Piece | Sheprd | Moonframe |
| --- | --- | --- |
| Sandbox | `sheprd-luau`: safe libraries, memory and interrupt limits, sealed globals | `moonframe-core/src/vm.rs`: the same, plus the prelude, components, the read-only `app` and a bytecode cache |
| Elements | `sheprd-mods`, about 20, for cards: `table`, `chart`, `select`, `slider`, `metric`... | `ui.*` for layout, and components in `app/components` for the rest |
| Drawing | `sheprd-gpui/src/mods/render*`, about 2,000 lines of GPUI | `crates/moonframe/src/render*` |
| Untrusted source | `chat/widgets/luau`: one worker thread, 100,000 interrupts, 2 MiB, 400 elements, 16 at once | `ui.luau`: one worker thread, 200,000 interrupts, 2 MiB, 400 elements, 16 at once |
| Phones and web | `design/components/kit.luau` (643 lines) checks a block and returns its tree as plain data; Swift, Kotlin and JavaScript draw it | none |
| API for a mod | `sheprd.mod { watch, init, update, view }`, `require("@sheprd/ui")`, effects from `update` | `mod { ... }`, a global `ui`, sends from `update` |

Four facts shape the plan:

- **Sheprd already links Moonframe.** Its beta window is laid out by it, but
  what is in the panes, chats included, is still Sheprd's own GPUI. The classic
  window is the default today and is to be retired as soon as possible.
- **`ui.luau` can't run a Sheprd block as it is.** It has no `sheprd` or
  `require`, no timers, and its components list is empty, so no charts, tables
  or sliders either.
- **`kit.luau` already gives a neutral form of a block**: a checked tree of
  plain data, with every default filled in and test cases beside it. That is
  the thing to share, not either app's Rust types.
- **Blocks outlive versions.** They are in saved chats, and phones and hosts
  update at their own pace. `sheprd-luau` must keep working for good.

## Where each piece goes

| Piece | Goes to | Why |
| --- | --- | --- |
| Opening, limiting and sealing a state | Moonkit, `moonkit-luau` | Automations, mods, blocks and Moonframe's mods all need it, and it is security code |
| The block format: fence names, limits, `kit.luau`, its test cases, the rules on `send` | Moonkit, `moonkit-chat-blocks` | Both apps, both phones and the web page must agree on it. It draws nothing |
| Elements, components, running and drawing a block | Moonframe | "Anything that draws" stays out of Moonkit |
| `watch` topics, `sheprd.run`, reviews, chat rail effects, `mod.toml`, approvals | Sheprd | One app uses them |

Not moving: Moonframe's prelude, component library, `app` proxy, bytecode cache
and stylesheets. Only Moonframe has them.

## The Moonkit crates

### `moonkit-luau`

`sheprd-luau` nearly as it is (about 170 lines):

- `Limits { interrupts, memory }`, `Meter`, `Policy::{Deterministic, Interactive}`
- `open(limits, policy, &meter)`, `text(&lua, source, name)`, `seal(&lua)`
- `OutOfInstructions`, which today is defined twice

Moonframe calls `open`, sets its own compiler, installs its prelude, then
seals. Its different limits and its small-memory case are arguments. `text`
must stay the only way to load a chunk: bytecode is not verified, so loading it
could escape the sandbox.

### `moonkit-chat-blocks`

- `LANGUAGES`: `moonframe-luau` and `sheprd-luau`; `MAX_SOURCE` (32 KB) and the
  other limits
- `message(source)`: a fence longer than any run of backticks inside
- Finding closed blocks in a message. An open one, still streaming, is not one
- `kit.luau` and the test cases, as text the apps embed
- The rules on what leaves a block: one `send` per click, a summary of 300
  characters, 8 KB of data, and nothing sent from a timer

The part that needs no Luau is the default. Sheprd's static Linux
`sheprd-acp` has no Luau, so the parts that do are behind a `luau` feature.

The phone builds read `design/components` by path. They keep a copy there, and
a Sheprd test compares it with the crate's, so the two can't drift.

## Steps

Each is its own pull request, or one per repository, and leaves every app
working.

### 1. One sandbox

- Moonkit: add `moonkit-luau` with `sheprd-luau`'s tests, and tests for what
  Moonframe relies on. Add it to `check-boundaries.sh`.
- Moonframe: `vm.rs` uses it and drops its copy.
- Sheprd: `sheprd-automation` and `sheprd-mods` use it; `sheprd-luau` goes.

**Done when** both copies are gone and nothing changed on screen. Opening a
state is a hot path, as each component instance has one: give before and after
numbers from `simple_shell_bench` and `agent_chat_bench`.

### 2. Sheprd blocks run in Simple

This is what fixes the chat that prompted the plan.

- Moonkit: add `moonkit-chat-blocks`, with `kit.luau` and the test cases from
  Sheprd.
- `ui.luau` takes `format = "sheprd"`. It runs the block under `kit.luau`, and
  a new component, `chat-block`, draws the resulting tree with Moonframe's own
  components (`table`, `slider`, `segmented`, `metric`, `ui.diagram`...).
- The kit does in Luau what the desktop does in Rust, so this format gets the
  phones' budget: 400,000 interrupts and 4 MiB. Other `ui.luau` blocks keep
  theirs.
- Timers, for this format only and with Sheprd's limits: one waiting, at least
  a second, 5 seconds in all until the next click.
- `chat-markdown` splits an answer at its closed blocks, as it does for a
  machine's screen, only when the caller asks for it. Simple's own chats do.
- A `send` goes into the message box as text to read and send. It is never sent
  by itself, and what is typed there stays.
- A header on the block has **Show code**, and **Run again** after an error or a
  pause.

A block runs without asking, as in Sheprd: it sees no `app`, files or network,
and a click can only fill the message box. In a chat someone sent you, it stays
code.

`ui.button { shell = "..." }` is drawn disabled at first, as on Sheprd's web
page. A follow-up lets it run where the chat runs, under the chat's permission
mode: asked about in a mode that asks, at one press in one that doesn't. The
whole command is always shown.

**Done when** every test case from Sheprd draws in Simple, on this computer and
in a chat on another one, with light and dark screenshots. A chat with 16
blocks must scroll within 8.33 ms a frame.

### 3. Agents write Moonframe's Luau

- A `moonframe-luau` block is a plain `mod { init, update, view }` with the
  global `ui`, and `use` for a fixed list of components.
- The list starts with what every client can draw, which is what the kit has
  today. `kit.luau` learns the new spelling and returns the same tree, so the
  phones and the web page need no new drawing code.
- Simple's briefs, local and remote, describe the block, and say when to use it
  rather than the window: the window for what stays in view, a block for a
  choice or a figure inside an answer.
- Sheprd's `show` tool teaches the new form only once clients that know it are
  the ones people run. Until then it writes the old one.

**Done when** the same `moonframe-luau` test cases pass on the desktop, iOS,
Android and the web page.

### 4. Sheprd's chat draws blocks with Moonframe

- Sheprd's chat stays Sheprd's own GPUI in the Moonframe window too, so
  Moonframe still needs a way to draw a block inside a host's view: source, a
  place, and a callback for what it sends. It only has to work inside a
  Moonframe window, with that window's theme, worker thread and styles.
- Sheprd's chat uses it, and `chat/widgets/luau` goes. The classic window is
  not supported: this step ships once the classic window is gone.
- The four looks (`card`, `quiet`, `tiles`, `instrument`) become styles of
  `chat-block`.

**Done when** the test cases look right beside today's, the chat tests
pass, and Sheprd's chat scrolls no slower. Measure before and after.

This is the riskiest step, and the one to prove early: a small trial of the
hosted block, in the Moonframe window, belongs before step 3.

### 5. Sheprd's mods use Moonframe's API

- New mods use `mod { ... }`, `ui` and `use`. What Sheprd knows arrives as
  `app.sheprd`, as in its Moonframe window, and commands are sends to
  `provider:sheprd`.
- `mod.toml` API 1 keeps working through the same kit. API 2 is Moonframe's.
- The status bar, sidebar, panel and chat rail host the view from step 4, and
  `mods/render*` goes.

**Done when** the example mods run on both APIs, and `sheprd-mods` holds only
the manifest, sources, approvals, state and Sheprd's effects.

## Retiring Sheprd's classic window

Its own track, in Sheprd, beside steps 1 to 3. Step 4 waits for it. "Classic"
the layout stays: the Moonframe window offers it, and it is the default there.
The native regions (`window/host_regions.rs`) stay too, as Moonframe places
them.

What still needs the classic window, from `docs/moonframe.md` and
`luau_window.rs`:

| Gap | Today | Needed |
| --- | --- | --- |
| New Window | Opens a classic window: Moonframe hosts one main window | Several main windows in Moonframe, each with its own state |
| `--socket`, `--session` | Always open the classic window | The Moonframe window takes them |
| Windows | Moonframe needs `HOME` or the XDG variables to keep its files, and Windows sets neither for apps | Use the user's profile folder |
| Moving over | The classic window keeps its own window state, under `herdr` | Check what a person would lose at the switch, and carry it over |
| A broken layout | `--classic` is the way out when a person's own copies fail | A launch that ignores them |

In order:

1. **Make Moonframe the default**, with the setting and `--classic` still there.
   Before that: moving over, the Windows folders, the open fixes to the
   Moonframe window, and `just bench-moonframe` and `bench_terminal.py` showing
   it no slower than classic. New Window may still open a classic one.
2. **Close the other gaps.** Several main windows is the large one, and is work
   in Moonframe.
3. **Remove it**, after at least one release with the new default and no
   blocking reports: the classic root view, `--classic`, `moonframe_window`, the
   ⌥ Option launch, and the scripts and docs that name them.

This list comes from the docs and the launch code. Go through the classic
window's features once by hand, on macOS, Linux and Windows, before step 1.

## The disk map for chats on other computers

The other half of the first question, and separate from the steps above.
`disk-window` measures the computer Simple runs on, so an agent on another one
is told not to use it.

Add `disk-boxes-static`: folder names and sizes as data in the window's file,
drawn as `disk-window` draws them. The agent measures its own computer and
writes the numbers. It says when they are from, and going deeper than what was
measured means asking the agent. The remote brief lists it.

It needs a layout of boxes from plain data: the one in `moonframe-diskmap` is
behind a provider that only reads this computer's disk. It can ship at any
time, and may later be offered in blocks.

## Risks

- **Two versions of `mlua` in one program.** Moonkit, Moonframe and Sheprd must
  agree on it. Moonkit names the version, and the apps move together.
- **Moonkit builds with Rust 1.91**, and the apps with 1.100. `mlua` 0.12.2
  needs 1.88, so it fits; the moved code still has to be built there.
- **Licenses.** Sheprd is Apache-2.0, Moonkit MIT. The log shows one author for
  `sheprd-luau`, `sheprd-mods` and `design/components`, so they can move.
- **Weakening the sandbox in the move.** Tests move with the code, and each step
  gets a security review. Compare what is refused, not only what works.
- **The budget bounds steps, not time.** One library call is one step, so a
  plain `string.find` over long text, or a loop of `table.find`, can hold its
  thread for hours. Both apps' old copies had this too. A limit on time, checked
  at each interrupt, stops the loops; the few library calls that are slow alone
  need a cap on their input. Do it in `moonkit-luau` before step 2 runs blocks
  in Simple, and measure it, as the check is on a hot path.
- **Drift between the desktop and the phones.** The test cases are the contract:
  nothing is added to a block that lacks one.
- **Pins in a circle.** Moonframe and Sheprd pin each other. Moonkit merges
  first, then Moonframe, then Sheprd.

## Decided (2026-12-28)

| Question | Decision |
| --- | --- |
| Commands in a block, in Simple | Disabled in step 2, then under the chat's permission mode |
| The classic window | Retired as soon as possible. Nothing new is built for it |
| Name of the new fence | `moonframe-luau` |

## Open question

**MoonSwift.** The phones could draw blocks with it, from the same Luau as the
desktop. Proposed: later, and only if step 3 shows the kit is a limit.

## Order

1 and 2 first, with the classic window's retirement started beside them. Then
the trial of the hosted block, 3, 4 once the classic window is gone, and 5. The
disk map fits anywhere.
