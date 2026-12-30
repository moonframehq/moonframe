# Developing Simple and bundled plugins

Use this guide when contributing a bundled plugin under `examples/plugins/<name>`
or hacking on Simple itself under `apps/simple/` (or Moonframe's crates). For a
standalone plugin in its own repository, follow [SKILL.md](../SKILL.md) and
[publish.md](publish.md) instead.

## 1. Clone Moonframe where Simple finds it

Clone <https://github.com/moonframehq/moonframe> directly into `~/code/moonframe`
(or directly under `~/code`, `~/dev`, `~/src`, `~/Projects`, or `~/work`):

```sh
git clone https://github.com/moonframehq/moonframe.git ~/code/moonframe
```

Simple's **Worktrees** sidebar and **Project Editor** discover git repositories
directly under `~/code`, `~/dev`, `~/src`, `~/Projects`, and `~/work`
automatically. Keeping the checkout at `~/code/moonframe` lets you open a
worktree chat on a branch right inside Simple without extra setup.

Work on a branch or a dedicated git worktree (from Simple's Worktrees sidebar or
`git worktree add`) so the main checkout stays clean.

## 2. Run a separate dev Simple instance

Never clobber the installed Simple app or its live chats while testing changes
from a checkout. `just app simple` builds from your checkout and launches Simple
against a separate user folder (`~/.local/share/moonframe/demo`):

```sh
just app simple
```

To isolate an experiment even further, pass `MOONFRAME_USER`:

```sh
MOONFRAME_USER=/tmp/simple-dev just app simple
```

Headless check of Simple from the checkout without opening a window:

```sh
just app simple --check
```

## 3. Adding a bundled plugin (`examples/plugins/<name>`)

Bundled plugins live in `examples/plugins/<name>/` and share the same package
layout as standalone plugins:

```text
examples/plugins/<name>/
  moonframe.toml              [plugin] title, description, access, miniature
  mods/<name>/main.luau
  providers/<name>/           optional Wasm or process provider
  tests/                      optional Luau plugin tests (PluginTest)
  README.md
```

- Check `apps/simple/moonframe.toml` to see how Simple lists its bundled plugins.
- Add tests either in `examples/plugins/<name>/tests/` (run with
  `just test-plugins <name>`) or in `crates/moonframe-core/src/tests/`.

## 4. Checks before opening a PR

Read `AGENTS.md` in the repository root before editing. Run the matching checks
from the checkout:

```sh
# Luau type-checking (strict mode against types/moonframe.d.luau)
just types apps/simple
just types examples/plugins/<name>
just types-apps

# Bundled plugin Luau tests and Rust core tests
just test-plugins <name>
cargo test -p moonframe-core --lib <test_filter>

# Repo rules from AGENTS.md
just check-file-size          # every Rust, Python, shell, Swift and Luau file <= 1,000 lines
just check-sorted             # keep-sorted start/end regions (just sort fixes them)

# Full CI suite
just ci
```

## 5. Screenshots for visible changes

Any pull request that changes something visible on screen should include
screenshots of the real window (and both light and dark variants when colors or
theming change):

```sh
# Capture a running dev window on macOS (pass its PID)
just screenshot target/shot.png <pid>

# Capture one Simple component's preview in a background instance (no focus stolen)
just component-shot <component-name> "" apps/simple
```

If no desktop is available to capture screenshots, say so in the PR description.
Do not add AI attribution trailers or tool footers to commits or PRs (`AGENTS.md`).
