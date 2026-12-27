# Shared Luau modules

Status (2026-12-24): phase 1, the loader, is built; the rest is not. The types were tried with the
pinned luau-lsp (1.70.1); the rest comes from reading the code named here.

A Luau file can share a drawn piece (`use "table"`) but not a function. So
functions are copied, and a big file can't be split. This adds modules: files
that return a table of functions, loaded with Luau's own `require`.

```lua
local pan_zoom = require("@lib/pan-zoom")   -- lib/pan-zoom.luau, shared
local history = require("./shell/history")  -- a file of this app or mod's own

type View = pan_zoom.View
state.view = pan_zoom.zoomed(view, 1.25, x, y)
```

## Why

- **Copies.** 96 functions of `app/`, `examples/` and `apps/` are copied word
  for word into other files, some 2,000 lines. `positional` is in 25
  components, `loose` in 16. Part of the count is whole pages Commonplace and
  Moonbase both hold, which modules alone don't mend. Near copies are not
  counted: `cluster-map`, `system-map` and `diagram` each pan and zoom.
- **Files at the limit.** `examples/simple/main.luau` has 999 lines of the
  1,000 allowed, and 40 merges in 45 days had changes to it on both sides.
  `style.luau` and mods have the same problem: one mod is one file.

It does not mend the busiest conflicts, which are generated files
(`types/moonframe.d.luau`, the components skill) and lists everyone adds to
(Simple's README and brief). Those are separate, smaller changes.

## Decisions

| Question | Decision |
| --- | --- |
| Name | `require`, not a word of our own. The type checker follows it: functions, generics and `export type` all come through. A `lib "name"` of ours could only return `any`, or need generated types in the file that conflicts most. |
| Shared modules | `require("@lib/<name>")` is `lib/<name>.luau`, flat, found over the layers as components are. |
| Private ones | `require("./<path>")` is a file below the folder of the file that asks. Never `..`, an absolute path or a link that leads out. |
| What one may use | What a component's file may: the sandbox's globals, `ui`, `use` and `require`. |
| What it returns | A table, frozen all the way down, so no user of it can change it for another. |
| State | None shared. Each mod and each instance has a Luau state of its own and loads its own copy. |
| Lifetime | Run once per state, on first `require`, and again after a reload. |
| Loops | An error that names the files, as `use` has for a component that uses itself. |
| Across packages | A package's mods see the app's `@lib` and their own package's, never another package's, so removing one breaks no other. |
| Simple's agents | Told of `./` files, for a window that outgrows one file. |
| Where they are listed | `--check` prints their names. Not in the components skill, one of the files that conflicts most. |
| Names | A literal string: the type checker follows no other, and a sealed bundle refuses a computed one. |

Two forms, because replacing by name is wrong for an app's own parts. If
Simple had a `lib/history.luau` and the toolbox later added one, Simple's
would replace it under every toolbox component. `./` can't clash with
anything.

## Rights

A module runs with all the rights of the mod that loads it, as a component
does, so it takes the same rules:

- An installed package never replaces the app's `lib/<name>`, so there is
  nothing for `mod install` to ask. Which `lib` a file sees follows from the
  folder it is in, not from what was installed.
- A module only a package brings is found by that package's own mods and
  components, and by no one else. This is stricter than components, which any
  mod may use.
- A miniapp entry's `lib/` is its own, found before the app's and seen by
  nobody else (`workspace/scope.rs`).
- A received window may use the reader's own `@lib`, as it does components.
  Its limits are on what it reads, draws and sends, not on what it loads.
- `ui.luau` blocks get no `require`: their source is one text, with a cap.
- Text only, never bytecode, through `vm::text`. A module's size, and how
  many one state loads, are capped, and its time counts against the caller's
  instruction budget.

## Where it goes

| Part | Change |
| --- | --- |
| `vm.rs` | `require` stays removed from the globals; the library installs its own, bound to the file that asks. |
| `component.rs` | `Library` holds modules beside components, with the same snapshots, `-- feature:` line and cache per state. The file is 667 lines, so loading moves to `component/modules.rs`. |
| `roots.rs` | `lib` found by the rules of `components`; a check that a `./` path stays in its folder. |
| `workspace/load.rs`, `incremental.rs` | A changed module is a full reload, as a changed component is. The quick path takes only `main.luau`, so it must refuse one whose modules changed too. |
| `--check` | Loads every `lib` file even if nothing uses it, and names the line that asked for a missing one. |
| `scripts/luau-types.py` | Per app, a folder in `target/` with the winning file of each `lib` name, given as the alias `@lib` with `--base-luaurc`. `./` needs nothing. |
| `scripts/sealed_luau.py`, `sealed_plan.py` | Follow `require` as `use`, and bundle only the modules reached. |
| `moonframe-packages` | `lib` among the folders a package may bring. |
| Simple's kept versions and sent copies | Both already hold several files of a window. Check that `./` files are among them, with a test. |
| Docs | The moonframe skill, `docs/library.md`, `docs/plugins.md`. |

`target/` holds the alias rather than `.luaurc`, as an example app sees two
`lib` folders, its own and the toolbox's, and an alias names one. An editor
needs one too: `app/.luaurc` gets `"lib": "./lib"`, which is right for the
toolbox and close for the rest.

A mod in the user's folder replaces the app's whole. One that copies only
`main.luau` of a mod with `./` files then misses them: the error says to copy
the folder, and "customise this mod" does.

MoonSwift and MoonKotlin load the same Luau. Until they have `require`, a mod
that uses it is not portable, so no component in the shared core moves to it
before they do. The conformance case waits for them too, as they play the same
folder.

## Cost

A module is compiled once for the process (`vm::compiled`) but run in every
state that asks for it, and a view may hold 256 instances. So modules stay
small and do nothing as they load but build their table. Before the first
move, measure on one machine, before and after:

- `agent_chat_bench` and `plugins_bench`;
- opening 256 instances of one component that takes a module;
- launch of the starter, whose 273 components load for the catalogue.

If launch or an instance gets more than 2% slower, the plan stops there until
that is mended.

Measured for phase 1 against main (2026-12-24, release, best of 14 runs taken
in turn on a busy Mac). Only a file that mentions `require` is given one; when
every state was, 250 instances took 3.3% longer.

| | main | phase 1 |
| --- | --- | --- |
| Open the starter | 216.5 ms | 213.6 ms |
| Open 250 instances, no module | 35.6 ms | 35.6 ms |
| A redraw of Simple's window, of an agent chat | 2.7-4.3, 1.9-3.4 ms | the same |

A module adds some 20 µs to each instance that asks for it: 250 of a small
component went from 42.0 to 46.9 ms (`opening_with_a_module`). So a component
drawn by the hundred, a row, keeps its helpers in its own file, and phase 3
measures each component it moves.

## Phases, a PR each

1. **Loader.** `@lib` and `./`, rights, `--check`, reload, types, the skill.
   Tests: each rule above, a loop, a frozen table, a path that leads out, a
   package with a module of the same name. Nothing moves yet.
2. **Bundles and packages.** Sealed plans, `mod install`, Simple's versions
   and copies. Before anything shipped depends on a module.
   Then Simple's brief says that a window may have files of its own: one file
   until it nears some 400 lines, then a `./` file for each page or tab, with
   `main.luau` keeping the state. They go in the window's folder, which its
   agent may already write without asking. An agent given only the brief
   tries it on a window with several pages before it goes in.
3. **First modules.** `@lib/pan-zoom` for `cluster-map` and `system-map`,
   then `diagram`; `@lib/props` for `positional` and `loose`, but not in rows (see Cost). Numbers in the
   PR.
4. **Split `examples/simple/main.luau`** by subject under `./shell/`: history,
   saved UIs, panes, what agents may run. `init` and `update` stay in
   `main.luau` and pass each message on. Behaviour does not change, and it
   goes in when few open PRs touch that file.
5. **Others at the limit** as they are next changed, never all at once:
   `cabinet/mods/browser` (1,000 lines), `chorus` (973), `studio` (925).

## Not in this

- Replays of a mod that uses modules, for the Developer tools' previews of an
  interaction or an edit. A replay runs a mod's source with nothing else in
  reach, and its tests hold it to that, so it fails for such a mod. Giving it
  the modules as they were loaded is a change of its own.
- Subfolders in `lib/`, versions, or a package manager for modules. Packages
  share code between apps already.
- Modules with state shared between mods. Topics and providers do that.
- Moving what draws out of `components/`: a drawn piece still has a preview,
  props and docs there.
