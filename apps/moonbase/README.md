<p align="center">
  <img src="assets/icon.png" width="140" alt="Moonbase icon">
</p>

<h1 align="center">Moonbase</h1>

<p align="center">
  A local-first personal knowledge base and second brain, built on <a href="https://github.com/moonframehq/moonframe">Moonframe</a>.<br>
  Standalone desktop app, embeddable library for any Moonframe host, and JSON CLI.
</p>

<p align="center">
  <a href="https://github.com/moonframehq/moonframe/releases?q=moonbase-v"><b>Download</b></a> ·
  <a href="#gallery">Gallery</a> ·
  <a href="#embed-in-another-moonframe-app">Embed</a> ·
  <a href="#cli">CLI</a> ·
  <a href="#views">Views</a> ·
  <a href="#vault-format">Vault format</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="docs/releasing.md">Releasing</a>
</p>

Moonbase keeps everything as ordinary UTF-8 Markdown files in a vault on disk.
A derived SQLite + FTS5 index powers instant search, backlinks, unlinked
mentions, and live views; the index never edits your files and can be thrown
away and rebuilt at any time.

It ships as three things from one workspace:

- **Standalone app** (`crates/moonbase-app`): native GPU desktop app with
  Library, Journal, Workspace, and Agent Chat.
- **Embeddable library** (`crates/moonbase`): drop Moonbase into another
  Moonframe app (such as Moonmail's activity bar) with one Rust call and
  `ui.mount "moonbase:app"`.
- **Vault CLI** (`moonbase <cmd>` or GPUI-free `moonbase-cli`): JSON commands
  for agents, scripts, and shells.

## Gallery

<p align="center">
  <img src="docs/screenshots/library.png" alt="The Moonbase Library window: vault sections and tags on the left, the note list beside it, Spaced repetition open in the in-place block editor, and Backlinks and Unlinked mentions on the right" width="900">
  <br>
  <sub><b>Library layout.</b> Sections and tags on the left, a virtualized note list, in-place block editing over plain Markdown, and live backlinks and unlinked mentions on the right.</sub>
</p>

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/journal.png" alt="The Journal layout: daily notes rendered as an outline on the left with tasks and wikilinks, and the append-and-review Inbox on the right with Keep, Note, Task, Done, and Let sink actions">
      <br>
      <sub><b>Journal &amp; Inbox.</b> Daily notes as an outline beside an append-and-review inbox (<code>⌥⌘2</code>).</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/workspace.png" alt="The Workspace layout: collapsible vault file tree on the left, tabbed Markdown editor in the middle, search bar across the top, and the Wiki card showing log.md, dangling links, and orphan pages on the right">
      <br>
      <sub><b>Workspace &amp; Wiki.</b> File tree, tabs, full-vault search, and wiki health (<code>log.md</code>, dangling links, orphan pages) (<code>⌥⌘3</code>).</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/chat.png" alt="Moonbase with the Agent Chat panel open on the right beside the Workspace layout">
      <br>
      <sub><b>Agent Chat.</b> Opens beside any layout (<code>⌘J</code>) to answer from your notes or maintain the wiki via ACP.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/dark.png" alt="The Moonbase Library layout in dark mode">
      <br>
      <sub><b>Light and dark.</b> Follows the system appearance with warm paper in light mode and charcoal in dark mode.</sub>
    </td>
  </tr>
</table>

## Embed in another Moonframe app

`crates/moonbase` exposes an embeddable Moonframe entry (`moonbase:app`) that
bundles the Library, Journal, and Workspace views, scoped styles over the host
app's theme colors, and an on-demand `moonbase:app` native notes provider (so
it only starts when opened). It pulls in only `moonframe`'s `markdown`,
`notes`, and `prose` features.

1. **Add the dependency** in your host app's `Cargo.toml`:

```toml
[dependencies]
moonbase = { git = "https://github.com/moonframehq/moonframe", branch = "main" }
```

*(For pure-Rust vault access and CLI without GPUI/Moonframe, set
`default-features = false`.)*

2. **Install it on your `Moonframe` builder** (e.g., in `moonmail-app/src/main.rs`):

```rust
let app = moonbase::install(app);

// Or point it at a specific vault directory (for example, in demo mode):
let app = moonbase::install_with(app, moonbase::EmbedOptions::new().vault(vault_dir));
```

3. **Mount it from an activity bar item** in Luau:

```lua
-- Activity bar item:
{ id = "brain", icon = "book-open", tooltip = "Moonbase", msg = "brain" }

-- When selected:
elseif state.pane == "brain" then
	reader = ui.mount "moonbase:app"
```

## CLI

Every command prints JSON. The vault comes from `--vault DIR`, else
`$MOONBASE_VAULT`, else `$COMMONPLACE_VAULT`, else the current directory. Both
the desktop `moonbase` binary and the GPUI-free `moonbase-cli` binary support
the same subcommands:

```sh
moonbase --vault ~/Moonbase scan
moonbase --vault ~/Moonbase search "spaced rep tag:learning" --limit 20
moonbase --vault ~/Moonbase switch srs
moonbase --vault ~/Moonbase backlinks "notes/Spaced repetition.md"
moonbase --vault ~/Moonbase outgoing "notes/Spaced repetition.md"
moonbase --vault ~/Moonbase mentions "notes/Spaced repetition.md"
moonbase --vault ~/Moonbase info "notes/Spaced repetition.md"
moonbase --vault ~/Moonbase list notes --by-title
moonbase --vault ~/Moonbase read "notes/Spaced repetition.md"
moonbase --vault ~/Moonbase rename "notes/Old.md" "notes/New.md"
moonbase --vault ~/Moonbase tags
moonbase --vault ~/Moonbase tasks
moonbase --vault ~/Moonbase unresolved
moonbase --vault ~/Moonbase orphans wiki
moonbase --vault ~/Moonbase import apple-notes --dry-run
```

Build the headless CLI without GPUI:

```sh
cargo build -p moonbase --no-default-features --bin moonbase-cli --release
```

## Views

Switch layouts from **View** (or the switcher bar when embedded) at any time —
all three operate live over the same vault:

- **Library (`⌥⌘1`)** — sections (`Inbox`, `Today`, `All notes`, `Notes`,
  `Journal`, `Wiki`, `Sources`), tags, search, virtualized note list, in-place
  block editor, and a Links / Outline context card.
- **Journal (`⌥⌘2`)** — today's daily note and recent days rendered as an
  outline alongside an append-and-review **Inbox** (`Keep`, `Note`, `Task`,
  `Done`, `Let sink`).
- **Workspace (`⌥⌘3`)** — vault file tree, tabbed editor, search bar, and a
  **Wiki** card showing `log.md`, dangling links, and orphan pages.
- **Agent Chat (`⌘J`)** — opens beside any layout in the standalone app to ask
  questions about your notes or have a coding agent (via ACP) maintain the wiki
  while asking before making edits.

## Vault format

Moonbase reads and writes Obsidian-compatible Markdown (`[[wikilinks]]`,
`![[embeds]]`, `#nested/tags`, YAML frontmatter, `^block` anchors, tasks,
callouts) with journaled atomic writes, three-way merge, and conflict copies.
See [docs/vault.md](docs/vault.md) for the full format contract and
[docs/plan.md](docs/plan.md) for the architecture and roadmap.

## Build from source

Requires Rust (see `../../rust-toolchain.toml`) and [just](https://github.com/casey/just).

```sh
just run          # open Moonbase; edits to crates/moonbase-app/app/ reload live
just cli --help   # run the GPUI-free vault CLI
just check        # load every mod, component and provider headlessly
just types        # type-check standalone app and embedded entry in strict mode
just screenshots  # retake the README screenshots against the demo vault
just package      # build a local macOS .app and .dmg in target/dist
just ci           # format, file-size, sorted-list, clippy, tests, check, types
```

Releases are published for macOS (universal DMG), Linux (`x86_64` and `aarch64`
tarballs), and Windows (`x86_64` zip) with `just release-product moonbase` from the repository root; see
[docs/releasing.md](docs/releasing.md).

## How it is built

| Part | What it does |
| --- | --- |
| [Moonframe](https://github.com/moonframehq/moonframe) | Native GPU window, Luau shell, components, themes, ACP agent chat, and the `notes` vault engine (`crates/moonframe-notes`) |
| `crates/moonbase` | Reusable library, JSON vault CLI (`moonbase-cli`), and self-contained embedded Moonframe entry (`embed/` -> `moonbase:app`) |
| `crates/moonbase-app` | Standalone desktop app binary (`moonbase`) with `app/` shell, Agent Chat, and CLI subcommand dispatch |

Contributors and agents: read [AGENTS.md](AGENTS.md).

## License

MIT; see [LICENSE](LICENSE).
