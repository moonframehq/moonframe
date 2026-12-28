# Mooncast

A launcher on Moonframe, for macOS, Windows and Linux. A prototype: it runs
from this checkout, and has no installer or settings yet.

```sh
cargo run --release -p mooncast               # open it, then press ⌥Space (Ctrl-Space on Linux)
cargo run --release -p mooncast -- --check    # load it headlessly
MOONCAST_KEYS=ctrl-alt-space cargo run --release -p mooncast
```

| Key | Does |
| --- | --- |
| ⌥Space (Alt-Space on Windows, Ctrl-Space on Linux) | shows it over any app, or hides it |
| type, ↑ ↓, Return | finds an app and opens it |
| ⌘1 to ⌘4 (Ctrl elsewhere) | opens one of the apps you open most of late |
| Tab | asks the agent what you typed, or opens an empty question |
| a tool's name | runs a tool of your MCP servers (below) |
| Escape | goes back to the bar, then hides it |

Type `clipboard` for what you copied. Text is kept in memory until Mooncast
quits, and text that apps mark as private, as password managers do, is
skipped. Neither it nor what a tool answered is written to disk. The words you
opened an app for are, as are the agent's last finished answers.

Type `login` for **Open Mooncast at Login**, off until you turn it on, and
`quit` to quit. Login adds a launch agent on macOS, an autostart entry on Linux
or a value in the `Run` key on Windows. It names this executable, so it stops
working if you delete the build. The system's own settings list it too. On
Windows it starts with the usual shortcut, whatever `MOONCAST_KEYS` was.

## The apps it finds

The index is in memory, and in SQLite (`~/.local/state/mooncast/index.sqlite`)
so the apps of the last run show at once at the next start. The folders apps
are installed in are watched, and looked through again every ten minutes.

| | Apps from | Also found by |
| --- | --- | --- |
| macOS | the application folders | the English name, the bundle's names (`vscode`) |
| Linux | desktop entries, Flatpak's and Snap's too | what it is and its keywords (`browser`), its command |
| Windows | the Start menu, Store apps too | its program (`winword`) |

Accents and case do not matter, words come in any order (`code vis`), and
initials work (`vsc`). Apps opened often of late come first among equal
matches, and the app you opened for some words is first for those words again.

## Linux and Wayland

On X11 the shortcut works by itself. A Wayland desktop lets no app hold one:
in its keyboard settings, bind a shortcut to the `mooncast` program. Run again,
it shows or hides the one that is open. The window goes through XWayland.

The agent is Claude Code on Haiku, signed in as you already are, and asks
before it uses a tool. It leaves out your own MCP servers, hooks and settings,
which is what makes it quick; `app/providers/acp/provider.toml` changes that,
or picks another agent. Tab on an empty bar starts it while you type.

## MCP tools

Mooncast finds the tools of the MCP servers set up in Sheprd (Settings > MCP):
type part of a tool's or server's name, pick it, and fill in what it needs, a
field at a time. The last step shows all it will send, and only Return there
runs it. Return again copies the answer; Escape drops it. When the tool did
not take something, or failed, what you typed is still there to change.

It talks to Sheprd's gateway, `sheprd mcp gateway`, which keeps the sign-ins
and works with Sheprd's window closed. To use another server instead, name its
program in `app/providers/tools/provider.toml`. Only required fields are asked
for, or the first optional one when none is required.

The agent has the same servers, so "find my open issues about the launcher"
and Tab works too. It asks before each tool, showing what it will send.

## Why it opens at once

The window is made once, at launch, and hidden, not closed. The shortcut's
handler shows it directly, before any Luau runs, and on macOS draws what changed
in the same step. That is Moonframe's launcher mode
(`crates/moonframe/src/launcher.rs`), so any app gets it with
`Moonframe::launcher("alt-space")` and the `launcher` feature.

To time it, on a Mac with its screen unlocked:

```sh
MOONFRAME_LAUNCHER_BENCH=200 MOONFRAME_LAUNCHER_LOG=/tmp/mooncast.jsonl \
  cargo run --release -p mooncast
```

It shows and hides 200 times, then quits. Each line has, in milliseconds from
the press, `drawn`, `ordered` and `listed` (the window server has it on
screen); the display shows it at its next refresh, at most `refresh` later.

## Plugins

A plugin is a Moonframe package, as in Simple: a small Luau mod that adds rows,
and, for real work, a WebAssembly provider in any language that builds a
component. The provider is sandboxed and gets only the capabilities its
`provider.toml` asks for and the user allows.
[`plugins/calculator`](plugins/calculator) is a whole one.

```sh
rustup target add wasm32-wasip2
target/release/mooncast mod link apps/mooncast/plugins/calculator
target/release/mooncast mod install owner/repo
```

The mod subscribes to `launcher/query` and answers on
`launcher/rows/<the mod's name>`:

```lua
-- hears     { topic = "launcher/query", value = { text = "2+2" } }
-- answers   topic:launcher/rows/calculator
{
	query = "2+2", -- what it answers; rows for older text are not shown
	rows = { -- the first three show
		{ id = "answer", title = "4", detail = "Return copies it", icon = "calculator", copy = "4" },
	},
}
```

Return on a row with `copy` copies that text. On one without, the mod gets
`{ run = id }`.

A plugin hears what is typed in the search bar, which is what it answers, and
nothing else of yours. `app.index` (with what you copied), `app.tools` (with
what MCP tools answered) and `app.acp` (with what the agent said) are private:
Moonframe gives an installed plugin only `{ private = true }` for them, no topic,
and no way to read them off the launcher's own view. It can't type in the
launcher or press Return either. No permission changes that.
