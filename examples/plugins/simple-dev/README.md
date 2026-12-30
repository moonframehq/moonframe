# Simple Dev

Build and test [Simple](../../../apps/simple) from inside Simple, in a tab of
the right panel.

```sh
moonframe --profile simple mod link examples/plugins/simple-dev
moonframe --profile simple mod remove simple-dev
```

## What it does

Simple Dev detects the active `moonframe` worktree from the current chat (via
`simple/chats`, `app.chat`, and `app.projects`) or lets you pick any `moonframe`
checkout discovered in `app.projects`. If no checkout is found, it shows a
copyable `git clone https://github.com/moonframehq/moonframe ~/code/moonframe`
command.

Nothing runs automatically. Every action starts only when you click a button:

1. **Launch Dev Simple** — builds `moonframe-app` (`cargo build --release -p
   moonframe-app`), links `<worktree>/apps/simple` into a dedicated isolated
   profile directory under `$XDG_CACHE_HOME/moonframe/simple-dev/<checkout>/`,
   and launches `moonframe --user <isolated>/user --profile simple --dev` with
   isolated `XDG_STATE_HOME` and `XDG_CACHE_HOME` so your live Simple window,
   chats, and SQLite state are never touched. Click **Stop Dev Simple** to
   terminate it cleanly.
2. **Checks** — each check shows live running state, pass/fail badge, duration,
   and a scrollable monospace output log:
   - **Check Luau**: `just types apps/simple`
   - **Check Sizes & Sorting**: `just check-file-size && just check-sorted`
   - **Run Simple Tests**: headless `apps/simple` `--check` in a temporary user
     folder followed by `just test-plugins`
3. **Screenshot**:
   - **Capture Window**: runs `just screenshot target/screenshot.png [pid]`
     (targeting the running Dev Simple window's PID when active)
   - **Component Shot**: runs `just component-shot <name> target/components/<name>.png apps/simple`
   - Displays the saved output path with a **Copy Path** button and renders a
     live `ui.image` preview copied into `$XDG_CACHE_HOME/moonframe/images/`.

## Security and lifecycle

- The `simple-dev` mod is `guarded = true`, so no other mod can trigger builds,
  checks, or launches through it.
- The `simple-dev` process provider (`providers/simple-dev/simple_dev.py`)
  ignores messages from any sender other than `simple-dev`, validates that the
  target folder is a real `moonframe` checkout containing
  `apps/simple/moonframe.toml`, `justfile`, and `Cargo.toml`, and only executes
  a fixed allowlist of commands with `shell=False` (never shell strings).
- Idle when nothing is running: zero polling loops or timers.
- Child processes run in their own process groups and are cleanly terminated
  when stopped or when the plugin exits.

## Requirements

- `python3` (standard library only), `just`, and `cargo` installed locally.
- macOS / Linux for window and component screenshots (`scripts/screenshot.sh`
  and `scripts/component-shot.sh`).
