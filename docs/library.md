# Moonframe as a library

The `moonframe` binary is the starter app. The same window, with its Luau
shell, mods, components, providers, packages and profiles, is a library
crate any app can depend on, so an app with Rust of its own never has to
fork this repository.

## Start one

For sandboxed, end-user miniapps outside `app_dir`, see
[host capabilities and runtime entries](wasm-providers.md#host-defined-capabilities-and-external-miniapps):
`Moonframe::capability`, `root`, `entry`, `entry_embedded`, `entry_handle`,
`on_entry_status`, `check_entry`, and the serde guest SDK. Native providers remain code compiled into the host.
[Checking what miniapps draw](#checking-what-miniapps-draw) covers live
element diagnostics, checks with data, snapshots, headless renders and the
element schema.

```sh
moonframe init ~/code/notes                 # a new crate: Cargo.toml, src/main.rs, app/
moonframe init ~/code/herdr --name herdr    # an existing crate: app/ and docs only
moonframe init ~/code/notes --path ~/code/moonframe   # depend on a checkout
```

`init` writes the app folder (`app/main.luau`, `app/style.luau`, an example
native provider's `provider.toml`), `types/moonframe.d.luau` for luau-lsp,
and the `moonframe` and `moonframe-components` skills in `.claude/skills`
so an agent can build in it. It never overwrites a file you have; the types
and skills, which follow Moonframe's version, are refreshed. In an existing
crate it leaves `Cargo.toml` and `src/` alone and prints what to add.

The new crate is [examples/host](../examples/host), renamed.

## Desktop commands from Rust

The optional [moonframe-desktop contracts](../crates/moonframe-desktop/README.md)
let a host register commands and authenticated applications (`AppDirectory`),
stage ordered display references on a host-scoped typed `Shelf` with independent
owners, export standard representations (`ExportRegistry`) to unprivileged
consumers, approve a specific object revision for a chosen receiver, and observe
cancellable operations. `Documents` adds drafts, checked saves, conflicts and
recovery, and `SessionFile` a versioned checkpoint of what was open, restored
without playback. `desktop::session::DesktopSessionHost` in the providers crate
gives one mod both (see [Documents and sessions](desktop-commands.md#documents-and-sessions)).
An `UndoHistory` per document, layout or player keeps that owner's checked
undo and redo for this session. See [undoing a draft](desktop-workflow.md).
Use one client per authenticated connection on a worker.
Registration and read grants stay in the trusted host. The crate alone leaves
existing applications and provider interfaces unchanged.
`CollectionRegistry` lets a host grant one app bounded, revisioned pages of
another app's collection, such as Cabinet's open folder (see
[Collections from another app](desktop-commands.md#collections-from-another-app)).
With the optional `desktop` feature enabled, both GPUI and Rune hosts also
support `.desktop_capabilities(DesktopCapabilities)` to expose per-instance
`desktop.objects` and `desktop.actions` capabilities to Wasm and portable
providers without changing WIT (see
[Desktop objects and actions](wasm-providers.md#desktop-objects-and-actions)).
`moonframe_providers::desktop::review` adds
[reviewed layout edits with undo](desktop-commands.md#reviewed-layout-edits-and-undo).

## HTML without a browser

[moonframe-html](../crates/moonframe-html/README.md) lays untrusted HTML and
CSS out with litehtml into a flat display list, off the UI thread, with no
scripts, no network, no external stylesheets and bounded memory; it has no
GUI dependency, so a server can use it too. Images come only from inline
`data:` URIs and the `Resources` the host supplies, under a `LoadPolicy`.
[moonframe-html-view](../crates/moonframe-html-view/README.md) is its GPUI
view (`HtmlView`): painting, selection, copy, theme colors, and link clicks
reported as events for the host to open. Moonmail's reader is built on both.

## The dependency

```toml
[dependencies]
moonframe = { git = "https://github.com/moonframehq/moonframe", branch = "main" }

# In the workspace root: GPUI and Luau are unusably slow unoptimised.
[profile.dev.package."*"]
opt-level = 2
```

`Cargo.lock` pins the commit (`cargo update -p moonframe` moves it). It pins
[moonkit](https://github.com/moonframehq/moonkit) too, which Moonframe takes from
its main branch: if Moonframe does not build after an update, move moonkit as
well, with `cargo update -p moonkit-time`. The library needs the toolchain in
[rust-toolchain.toml](../rust-toolchain.toml) or newer.

Features: `acp`, `alacritty`, `browser`, `chat`, `docs`, `forge`, `git`,
`herdr-core`, `markdown`, `prose`, `shell`, `studio`, `tokio`, `updates`, `usage` and
`wasm` by default. `ghostty` (a second terminal emulator, built from Ghostty's
source with Zig; see `mise.toml`) is opt-in: `features = ["ghostty"]`, and
so are `chat-ui` (chat UI components and call/chat icons), `map` (`ui.map` street maps), `speech` (dictation), `voice` (talking with a chat), `video` (`ui.video`) and what long runs
and live machines ask for (`awake`, `crash`, `displays`, `dock`, `guard`,
`hotkey`, `launchers`, `restart`, `share`, `socket`, `status-item`), which few apps
need. The starter has them all.

**Keep every default.** They are what lets the people using the app change
it: Developer Mode (`studio`: Inspect Element, the Developer tools), Make
it yours (`acp`, the agent behind the sparkles), and the mods and providers
they add, many of them Wasm (`wasm`, which also runs the toolbox's `system`
provider: CPU and memory). A feature left out is gone for every user of
that build, and nothing at run time brings it back: a mod reading
`app.system` sees nil, and an installed Wasm provider says the feature is
off. So the plain line above is the one to use.

When the app must turn a default off (to make `herdr-core` a feature of its
own, say), write `default-features = false` and list every other default,
so nothing else goes with it:

```toml
moonframe = { default-features = false, features = [
  "acp", "alacritty", "browser", "chat", "docs", "forge", "git", "markdown",
  "prose", "shell", "studio", "tokio", "updates", "usage", "wasm",
], git = "..." }
```

A built-in provider a feature leaves out (`git`, `docs`, `acp`) publishes
nothing: the starter's mods reading `app.git` see nil and carry on, and only
a message to it reports that the feature is off.

`wasm` is the runtime for sandboxed WebAssembly (WASM) providers (wasmtime, the
largest dependency). Leaving it out builds faster and ships a smaller
binary, but the app then runs no WASM provider, the toolbox's `system` and
those its users install among them: nothing published, and a message to one
says the feature is off. `bundle` then builds none of them. Only a sealed
app that ships a fixed set of native providers has a reason to.

To add a sandboxed component alongside native providers, follow
[Building WebAssembly (WASM) providers](wasm-providers.md).

### Choosing capabilities

Flags follow native capabilities and their dependencies. Basic UI and the
Luau component library remain available in ordinary builds; sealed bundles
ship only their selected components.

| Feature | What it includes |
| --- | --- |
| `accounts` | The `accounts` native provider (`app.accounts`) and `moonframe mcp accounts`: sign-ins the app keeps, and requests it makes with them for the windows and agents the user allows. Opt-in; includes `secrets`. |
| `audio` | The `audio` native provider (`app.audio`): full-quality recording, playback, input device selection, stereo dBFS metering, waveform peak envelopes, undoable punch-in/crop/delete editing, and 16/24/32-bit float WAV I/O. Opt-in. |
| `awake` | `app:awake`: keeping the machine from sleeping during a long job, on macOS, Windows and Linux. Off by default. See [Live video](video.md#long-runs). |
| `chat-ui` | Umbrella opt-in for chat UI components and icons (`chat-ui-activity`, `chat-ui-composer`, `chat-ui-embeds`, `chat-ui-messages`, `chat-ui-nav`, `chat-ui-people`, `chat-ui-primitives`, `chat-ui-voice`). Off by default in the library; the starter turns it on. |
| `chat-ui-activity` | Chat activity, search & channel details components (`activity-feed`, `search-results`, `channel-details`) and their demos in the embedded toolbox. Off by default; enabled by `chat-ui`. |
| `chat-ui-composer` | Rich team chat composer (`chat-composer`) and its demo in the embedded toolbox. Off by default; enabled by `chat-ui`. |
| `chat-ui-embeds` | Chat rich-media components (`embed-card`, `media-grid`, `audio-clip`, `poll-card`, `mention-chip`) and their demos in the embedded toolbox. Off by default; enabled by `chat-ui`. |
| `chat-ui-messages` | Message feed and thread components (`message-row`, `message-actions`, `reaction-bar`, `date-divider`, `thread-summary`, `thread-panel`, `system-message`, `typing-indicator`, `jump-to-present`) and their demos in the embedded toolbox. Off by default; enabled by `chat-ui`. |
| `chat-ui-nav` | Team-chat navigation components (`workspace-rail`, `channel-row`, `dm-row`, `channel-header`, `channel-browser`) and their demos in the embedded toolbox. Off by default; enabled by `chat-ui`. |
| `chat-ui-people` | People, presence and profile chat components (`presence-dot`, `member-row`, `member-list`, `profile-card`, `self-dock`, `status-editor`, `people-picker`) and their demos in the embedded toolbox. Off by default; enabled by `chat-ui`. |
| `chat-ui-primitives` | Compatibility feature kept alongside `chat-ui` (Moonframe now bundles the full Lucide icon catalog directly). Off by default; enabled by `chat-ui`. |
| `chat-ui-voice` | Voice channel, huddle bar and call stage components (`voice-channel-item`, `huddle-bar`, `call-stage`) and their demos in the embedded toolbox. Off by default; enabled by `chat-ui`. |
| `connections` | **Settings…**: what the app is connected to, who may read it, and its plugins; the `connections` provider and `Moonframe::connections`. Off by default. See [Connections](#connections). |
| `crash` | A panic leaves a report in the state folder, and the next launch offers it as `app.crash`. Off by default. |
| `desktop` | Optional session-scoped desktop commands (`Moonframe::desktop`) and Wasm capabilities `desktop.objects` / `desktop.actions` (`Moonframe::desktop_capabilities`) on GPUI and Rune. Off by default. |
| `displays` | `app.displays`, and a mod's window placed with `display` and `fullscreen`. Off by default; without it such a window opens where it would have, and the mod hears why. |
| `dock` | `app:dock`: a badge and a progress bar on the Dock icon (macOS). Off by default. |
| `guard` | `app:guard`: a mod holds back closing and quitting. Off by default. |
| `hotkey` | `app:hotkey` and `app.hotkeys`: system-wide shortcuts for mods (macOS, Windows and X11, with no permission to ask for; a Wayland desktop lets no app hold keys). Off by default. |
| `http` | The `http` capability: wasm providers reach the hosts their provider.toml names, or a mod grants them with `app:allow-http`, over https with addresses checked after every redirect. Off by default; without it each request is refused. |
| `launcher` | `Moonframe::launcher`: the main window as a launcher's, shown over any app by one system-wide shortcut (macOS, Windows, Linux). Turns on `hotkey` and `status-item`. Off by default, and not in the starter, which is no launcher. |
| `launchers` | `app:launcher`: the shell installs one of its mods as an app of its own, in the system's list of apps (macOS and Linux). Off by default. |
| `status-item` | `app:status-item`: a mod's item in the menu bar, with its menu (macOS). Off by default. |
| `restart` | `app:restart`, and `restart = "on-failure"` for process providers. Off by default; without it a process that goes stays gone. |
| `share` | `app:share`: the system's share menu for a web address, text or the app's files (macOS). Off by default. |
| `socket` | Socket providers (`kind = "socket"`), on Unix. Off by default; without it one fails as it starts. |
| `storage` | The `storage` capability: a wasm provider's own data (keys and JSON values in an SQLite file of its own), kept across launches. Off by default. |
| `secrets` | The `secrets` capability: a wasm provider's own sign-in secrets, in the system's keyring. Off by default. |
| `events` | The `events` native provider: streams of events that mods publish and others follow, kept on disk. An app without the starter's folder ships `providers/events/provider.toml` with `kind = "native"`. Off by default. |
| `env` | The `env` native provider (`app.env`): environment variables and secrets the user keeps, kept in its `secrets` and added to the terminals and chat agents the app starts, by folder or agent; no mod reads a secret's value. It also makes agents an SSH key when a chat asks (`ssh_key`, `moonframe mcp ssh`, on Unix): the app keeps its private half in the keyring, and itself signs the logins of what that chat runs. For Git commits, the user can create a separate GPG key in Settings → Security and copy its public certificate to their Git host. A newly launched chat with `gpg_key` has ten minutes to submit one commit with the chosen committer email. Git waits up to three minutes. In Settings → Security, choose Review commit to open the native confirmation dialog. Check the full unsigned commit and scroll to the end before signing. The dialog escapes control and non-ASCII bytes. Settings components can request a dialog but cannot approve it. Folder scope checks where the chat started. Any process in the chat can request approval for a commit from any repository. Check the tree and parent IDs before approving. Back up the revocation certificate privately when creating the key or from the Commit signing card in Settings → Security. Without a backup, losing the keyring also loses the certificate. Remove deleted keys from your Git host. On Linux any program of the user's can read an unlocked keyring, so a key's scope limits what the app signs, not who could copy the key. A macOS development build has no keyring, and makes none. Opt-in; includes `secrets`. See crates/moonframe-env. |
| `feeds` | The `feeds` native provider: the RSS, Atom and JSON feeds the user follows, for `use "feed-reader"`. An app ships `providers/feeds/provider.toml` with the mod that draws the reader in `writers`. Off by default. |
| `boards` | The `boards` native provider: diagrams that several chats, and the user's other apps, show and change at once, for `use "diagram-board"` with a `board`, with tools for agents (`moonframe mcp boards`, on Unix). One app keeps them all in one file, and the others ask it. An app ships `providers/boards/provider.toml`, with the mods that may show every board in `managers`; a chat's own window needs no leave for the boards its chat made. Off by default. |
| `memories` | The `memories` native provider: what the user and their agents want remembered, shared by the user's apps, for `use "memories"`, with tools for agents (`moonframe mcp memories`, on Unix); what an agent saves waits for the user to keep it, and what is pinned goes with each new chat's first prompt. An app ships `providers/memories/provider.toml` with the mod that draws the panel in `managers`. Off by default. |
| `metrics` | The `metrics` native provider: the tokens and turns of an app's own Claude Code, Codex and Pi chats, read from their logs, the memory the app and its agents use, looked at every five minutes and kept for two months, and the actions taken most, from the activity log. It answers only the mods in `readers`. For Simple's Metrics plugin (`examples/plugins/metrics`), which ships it, off until turned on. Off by default. |
| `files` | The `files` capability: wasm providers read the files the user picked, once a mod hands them over with `app:allow-files` (macOS and Linux). Off by default. |
| `browser` | Native web views and Wry on macOS/Windows, and `app:pdf` (pages made into PDF files, macOS). Linux keeps its system-browser fallback. |
| `terminal` | Terminal rendering, local PTYs and tmux; choose an engine below to run a shell. |
| `alacritty`, `ghostty` | Each enables `terminal` and its respective emulator. |
| `herdr-core` | herdr-core state storage and, with `terminal`, persistent terminals. |
| `video` | `ui.video`: live frames from another process in a 16-bit, colour-managed Metal view (macOS). Off by default. See [Live video](video.md). |
| `media` | The `media` native provider: previews an edit document into `ui.video` with its sound, and exports it to .mp4, through Moonframe's media engine. Off by default. See [Media](media.md). |
| `photo` | The private `photo` provider for [Film Lab](../examples/plugins/film-lab). Indexes selected folders, develops photos with a spectral CPU or Metal renderer and exports tagged PNGs. Off by default in the library. |
| `agent-map` | `ui.agent_map`: agent sessions over time, laid out and drawn in Rust for thousands of them, or with `show = "list"` what they said to each other, or with `show = "flow"` which mods sent events to which. Off by default; the starter has it. |
| `agent-skill` | The `agent_skill` native provider (`app.agent_skill`): copies the skill an app ships beside its `provider.toml` to `~/.claude/skills` and `~/.agents/skills`, once a mod in `writers` asks, and keeps it up to date; a copy the user edited is left alone. Off by default; the starter has it. See crates/moonframe-agent-skill. |
| `runs` | The `runs` native provider: when each Claude Code, Codex and Pi session on this computer worked and which one started it, and what they said to each other, read from their logs, and when those on the user's other computers worked, as an installed Sheprd tells (`sheprd traces runs`), as `ui.agent_map` takes it. An app ships `providers/runs/provider.toml` with the mod that shows it in `readers`. Off by default. |
| `map` | `ui.map` street maps: tiles from OpenStreetMap and other listed providers, pins, and routes along streets, fetched over HTTP. Off by default. |
| `map-benchmark` | A `ui.map` run with `MOONFRAME_MAP_BENCHMARK` drives itself through input events, reports what that cost, and quits. For measuring; off by default. |
| `map-vector` | `vector-*` map providers: OpenFreeMap vector tiles drawn on the GPU by [gpui-maps](https://github.com/swatmobility/gpui-maps), tiltable, under the same pins, routes and buttons as the raster map. Off by default: it brings in wgpu and the map engine. |
| `messaging` | The messaging components: `conversation-list`, `message-thread`, `rich-thread`, `contact-header`, `contact-inspector`, `pinned-banner`, `message-request-bar`, `voice-recorder`, `call-pip`, `safety-number`, `invite-card` and `qr-code` (enables `chat-ui-embeds` and `chat-ui-messages`). Without it they are missing for `use` and the gallery. Off by default. |
| `markdown` | Rich `ui.markdown` rendering (headings, lists, tables, links and code). |
| `prose` | The writing editor for `ui.input` with `prose`, `dim` or `typewriter`. Ordinary single-line and multiline inputs remain available without it. |
| `sealed` | Staged app resources instead of the full embedded toolbox. |
| `moondata` | Filtered topic subscriptions (`subscribe_where`) and sandboxed Luau transforms for [Moondata](../runtimes/moondata/README.md). Off by default in both the library and the starter. |
| `studio` | Developer Mode: Inspect Element, the Developer tools (their code editor colors Luau), Reload Modules and the component gallery. Without it the app is always in release mode. |
| `updates` | Release checks, downloads and in-place app updates. Omitting it hides the updater menu and disables automatic checks. |
| `acp`, `chat`, `docs`, `forge`, `git`, `shell`, `usage` | The respective built-in native providers. |
| `speech` | The `speech` native provider: dictation from the microphone (`use "dictation"`), through Apple's on-device recognizer, a local program or a remote service, and the models `parakeet` and `tinyasr` add. Opt-in. |
| `voice` | The `voice` native provider: a spoken conversation with a chat's agent. An open model on this computer (no key), the system's voice, a local program or a remote service reads the answers; it hears with the same engines as `speech`, so add `parakeet` or `tinyasr` to hear on this computer with no key. Opt-in. |
| `parakeet` | Speech engines of kind `parakeet`, for `speech` and `voice`: 25 European languages, recognized on this computer once the user downloads the model (740 MB). Off by default; the starter turns it on. |
| `tinyasr` | Speech engines of kind `tinyasr`, for `speech` and `voice`: over 70 languages, one heard at a time, recognized on this computer in downloads of about 35 MB. Off by default; the starter turns it on. |
| `words` | The `words` native provider: the words spoken in a media file, each with its start and end, through Apple's on-device recognizer or a local program such as whisper.cpp, for editors and captions. Opt-in. |
| `terminals` | The `terminals` native provider: every terminal herdr-core and tmux run, the coding agents in them and what each is doing, for an agent workspace such as Moonmux. Opt-in. |
| `tokio` | Async native-provider support. |
| `wasm` | Wasmtime and building/running Wasm providers. |

A sealed app with just ordinary UI can use `default-features = false` with
no features (its users then get no Developer Mode or Wasm providers). SQLite state saving still works. Without `terminal`, Moonframe's
terminal crate and PTY dependency are omitted. `herdr-core` is independent:
it can keep state without Moonframe terminals, although its upstream client
currently brings its own terminal dependencies.

Views can check `app.capabilities.browser`, `app.capabilities.alacritty`,
`app.capabilities.wasm`, etc. Every feature above has a boolean entry;
hyphenated names use brackets (`app.capabilities["herdr-core"]`). These are
compiled capabilities, not checks that a backend is installed, a provider
is configured, or the platform implements native web views. They are present
in headless checks as well as the window. Requesting an omitted browser or
terminal displays a diagnostic explaining which feature to enable.
The same applies to rich Markdown and writing fields. On GPUI, enable
`docs` for both the editor's native `docs` provider and Explorer's read-only
`files` provider. The separate `files` feature controls WASM access.
The `docs` providers, `markdown` renderer and `prose` editor are independent. Select the
ones the app uses. For example, a Markdown preview needs `markdown`, while
a prose-writing app needs `prose`. `chat-markdown` draws through the native
renderer, so it needs `markdown` too. `markdown` brings `syntax`, the
tree-sitter grammars its code blocks are highlighted with, and `math` adds
LaTeX through latex-rust, with its font.

`updates` controls the host's updater, not all networking: providers such
as `forge` and `usage` can bring their own HTTP dependencies. With every
optional capability off, Ureq, Rustls and Ring are absent. Some shared GPUI
dependencies (including Markdown parsing and image codecs) are unconditional
upstream, so renderer flags remove linked code but do not eliminate those
crates from the build graph.

The starter forwards these same flags explicitly:

```sh
# Full starter (including both terminal engines), as before:
cargo build -p moonframe-app --release
# The library's defaults, including Alacritty, without Ghostty/Zig:
cargo build -p moonframe-app --release --no-default-features --features moonframe/default
# Basic UI, with no optional capabilities:
cargo build -p moonframe-app --release --no-default-features
# Local/tmux terminals and web views, with no Wasm or built-in providers:
cargo build -p moonframe-app --release --no-default-features --features alacritty,browser
```

Select one app/package when building lean. Cargo features are additive:
building the entire workspace or another app that enables defaults can
enable those dependencies again. Changing Luau at runtime cannot change
what the executable includes; changing capabilities requires a rebuild.

For comparisons, build each selection in a fresh `--target-dir` with
`--release --timings`, then repeat the same build to measure the warm-cache
case. Compare executable and staged bundle sizes separately. The embedded
Luau toolbox and shared GPUI dependencies remain in lean builds, so dependency
removal does not imply the same proportional reduction in bundle size.

The first macOS release measurement, after gating browser and terminal
support but before adding `markdown`, `prose` and `updates`, used fresh Cargo
target directories and cached downloads:

| | Full starter | Minimal |
| --- | ---: | ---: |
| Clean build, wall time | 4m28s | 3m52s |
| Executable | 73.2 MiB | 38.0 MiB |
| Staged `.app` bundle | 74.8 MiB | 39.8 MiB |

These are single-run timings, with some Cargo cache-lock contention. Warm
no-change builds took 8.29s and 16.44s respectively, so this run demonstrates
size savings rather than a reliable incremental-build speedup. Both bundles
used the same staging script and retained the toolbox resources.

With `markdown`, `prose` and `updates` also optional, the same macOS release
profile produces a **35.36 MiB** minimal executable and **37.18 MiB** staged
bundle, versus **73.22 MiB** for the full executable. That saves another
2.60 MiB (6.8%) over the first minimal build, or 51.7% versus full. The
minimal build graph drops from 450 to 437 distinct packages (full: 614).

Enabling each new capability alone on that minimal build gives:

| Selection | Executable | Added over minimal |
| --- | ---: | ---: |
| Minimal | 35.36 MiB | — |
| `markdown` | 35.45 MiB | 88.5 KiB |
| `prose` | 35.58 MiB | 219.8 KiB |
| `updates` | 37.75 MiB | 2.39 MiB |

These marginal sizes are not additive: capabilities can share linked code.
All five measured selections (these four and full) passed the headless
starter check. Build timings were not repeated for this second comparison.

`python3 scripts/check-features.py --lint` checks dependency removal and
lints minimal and individual-capability builds; CI runs it on every platform.

The `bundle` command remains available without `studio`, so a library host
can package its executable without including developer tools.

For profile apps, [sealed bundles](sealed-bundles.md) select these features
from the app's Luau and provider manifests and prune the shipped toolbox.

Use the GPUI the library re-exports, `moonframe::gpui_kit` (GPUI with
gpui-component): one app links one GPUI. If your crates name `gpui`
directly, pin the same version (`gpui` 0.3.0 today).

## The app

```rust
use moonframe::{Moonframe, gpui_kit::*};

fn main() -> std::process::ExitCode {
    Moonframe::new("notes")
        .title("Notes")
        .app_id("com.example.notes")
        .version(env!("CARGO_PKG_VERSION"))
        .updates("example/notes")
        .icon(include_bytes!("../assets/icon.png"))
        .app_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/app"))
        .keep(["terminal"])
        .native("index", Index::default)
        .view("editor", Editor::new)
        .run()
}
```

| Call | Does |
| --- | --- |
| `Moonframe::new(name)` | the app's name: `~/.config/<name>`, `~/.cache/<name>`, `~/.local/state/<name>`, its document in herdr-core, its default id `dev.moonframe.<name>` |
| `.title`, `.app_id`, `.version`, `.icon` | how the menu bar, About panel, Dock and bundle name it; an `icon.png` (or a `moonframe.toml` `[app]` title and icon) in its app folder wins |
| `.updates("owner/repo")` | the GitHub repository it is released from: **Check for Updates…** in the app menu, an hourly check in a release build, and on macOS an install over the running `.app`; see [updates.md](updates.md) |
| `.update_tags("notes-v")` | what its release tags start with, when that repository releases other apps too |
| `.url_scheme("notes")` | a URL scheme its bundle claims (once per scheme, as `schemes` in a `moonframe.toml`): a `notes:` link opened in a browser or another app brings it forward, and its mods hear it on `app/url` (macOS, from the bundle) |
| `.app_dir(path)` | its app folder while it runs from source; edits reload live |
| `.embedded_app::<E>()` | its app folder compiled in (`#[derive(moonframe::rust_embed::RustEmbed)]`, `#[crate_path = "moonframe::rust_embed"]`), for a lone executable |
| `.project_dir(path)` | the source checkout for an embedded app's debug branch bar; pass `env!("CARGO_MANIFEST_DIR")` from the host crate, including when Cargo builds into an external target folder |
| `.keep(mods)` | the starter's mods it shows (from `app/mods` here), as a profile's `keep`; the Developer tools come whatever it names, and `feedback` adds their Agent tab |
| `.agent_guide(text)` | what the agent behind `feedback`'s sparkles is told about this app, after Moonframe's own short guide: its conventions, which files hold what (`include_str!("agent.md")`) |
| `.agent_check(command)` | the shell command that agent checks the app with, instead of this executable's own `--check` on the same folders (about a second, no build) |
| `.native(name, make)` | a native provider (below) |
| `.native_async(name, make)` | a native provider written with `async fn`, on tokio (below) |
| `.tokio(handle)` | the tokio runtime async providers and `on_runtime` use (below) |
| `.view(name, make)` | a view (below) |
| `.speech_engine(name, title, engine)` | a speech engine the app answers itself, for dictation (below) |
| `.assets(source)` | the app's own `AssetSource`, for its views: its paths win over Moonframe's, and the rest fall through. Its `icons/app-NAME.svg` is the icon `ui.icon "app-NAME"`; an app with no Rust assets puts the same file in its app folder's `icons/` instead |
| `.log(filter)` | the log filter when `RUST_LOG` is unset |
| `.single_instance()` | one instance at a time, per user folder and profile: a second launch brings the running window forward (restoring it if minimized), hands it the links to the app's schemes its command line carried (delivered on `app/url`, as an opened link; Windows passes one as an argument), and quits; a relaunch (`app:command` `relaunch`, an update) waits for the old one to let go instead |
| `.hand_over_if_running()` | for a `single_instance` app, at the very top of `main`, before its own start-up: `Some(code)` when the app already runs (asked to come forward with the command line's links: return the code), else `None` and this launch holds the lock (start up, then `run()` the same builder). Commands that open no window (`--check`, `mod`, ...) always get `None` |
| `.option(name, takes)` | a command-line option of the app's own (below): `OptionTakes::Flag` (`--name`) or `OptionTakes::Value` (`--name=value` or `--name value`); Moonframe leaves it to the app, and still refuses any option nobody declared |
| `.on_options(hook)` | runs with the app's options (`AppOptions`) before anything else (in `hand_over_if_running`, when the app calls it): before logging starts, the instance lock is taken or any state is opened; an `Err` ends the launch with its message |
| `.launcher("alt-space")` | the app is a launcher (macOS, Windows and Linux, with the `launcher` feature): no Dock icon, and its main window, transparent and frameless, is shown over any app by that shortcut and hidden by it, a click elsewhere or `close-window`. It stays open while hidden, so nothing is made at the press. The shell draws the launcher's shape in it. With `single_instance`, starting the app again shows or hides it: on a Wayland desktop, which lets no app hold keys, that is what to bind a shortcut to in the desktop's settings, and the window goes through XWayland. See [Mooncast](../apps/mooncast) |
| `.run()` | the command line: the window, `--check`, `--release`, `--profile`, `mod`, `app`, `init`, `bundle`; see `--help` |

An app's own options, chosen before anything is opened (a profile of its
own, a folder for its data):

```rust
use moonframe::{Moonframe, OptionTakes};

Moonframe::new("acme")
    .option("acme-profile", OptionTakes::Value)
    .option("safe-mode", OptionTakes::Flag)
    .on_options(|options| {
        if let Some(profile) = options.value("acme-profile") {
            choose_profile(profile)?;
        }
        Ok(())
    })
    .run()
```

`acme --acme-profile=work`, `acme --acme-profile work --safe-mode` and
`acme --check --acme-profile work` all run; `acme --other` is refused, as
any option nobody declared. `options.value(name)` is the last value given,
`values(name)` each one, `given(name)` whether it came at all; the same are
readable later anywhere as `moonframe::app_options()`. Moonframe's own
options (`--profile`, `--check`, `--user`...) are never an app's: declaring
one is an error at `run`, as is a name outside a-z, 0-9 and `-`. An app's
options come before any word that is no option: the app's folder or a
command (`acme init DIR --name notes`) ends them, and what follows is the
command's, as is anything after `--`. A relaunch (`app:command`
`relaunch`, an update) starts the app with the same options and values.

The debug branch bar reads the selected app folder (`DIR`, then the bundle's
app folder, then `.app_dir`). An embedded app instead uses `.project_dir`;
without it, no checkout is assumed and no bar is shown. Release builds and
checkouts on `main` or `master` show no bar.

### Its layers

Lowest first:

1. **The toolbox**: Moonframe's `app/`, giving its components, providers and
   stylesheet, but not its shell or mods unless the app keeps them. From
   the bundle (`Resources/toolbox`), else this checkout's `app/` when the
   binary runs where it was built, else the copy compiled into the library,
   written once per version to `~/.cache/<name>/toolbox/<hash>`.
2. **The app's own folder**: its shell, mods, components, providers and
   style: `DIR` on the command line if given, else the bundle's
   `Resources/app`, else `.app_dir` or `.embedded_app`.
3. **Packages** the user installed (`<app> mod install`). They can replace
   the app's mods and components by name, but never its shell. A component
   runs as the mod that draws it, so one that replaces the app's is asked
   about as it is installed, as is a mod the app's providers trust. Without
   a yes (`replaces.toml` in the user's folder) the app's own is used, and in
   an app with the `chat` provider it always is.
4. **The user's folder**, `~/.config/<name>`, on top.

Terminals are the app's own: a tmux server named after it (`tmux -L
<name>`, `<name>-<profile>` in a profile) and a label in herdr-core, so two
apps never attach to each other's shells.

Profiles work as in the starter: `<app> --profile NAME` runs another app
(installed with `<app> app install`) on the same toolbox, and a profile
without an app of its own runs the host's.

### Native providers

Rust that publishes data as `app.<name>` and answers messages from mods.
Implement `moonframe::Native`, register it with `.native("index",
Index::default)` (the closure runs each time the provider starts, so it
may capture what it needs), and put a folder in the app that runs it:

```toml
# app/providers/index/provider.toml
interval = 1.0      # seconds between `tick`s
kind     = "native"
```

Like every provider, it starts only once something wants it (a view reads
`app.index`, a mod hears `provider/index` or sends it a message), unless
its manifest says `start = "always"`. Moonframe's own providers (git,
github, system, ...) cost an app nothing until it uses them.

Each call runs on the provider's own thread; `Handle` (`publish`,
`publish_json`, `send`, `fail`) can be cloned into others. A mod sends it
messages with `to = "provider:index"`.

A wasm provider written with the `moonframe-provider` SDK can be linked in the
same way: `.native("counter", moonframe::Portable::<counter::Counter>::new)`
runs the very crate its `kind = "wasm"` folder builds, for a folder with
`kind = "native"` (see [Compile it into the
app](wasm-providers.md#compile-it-into-the-app)). `Handle::host_call` and
`Handle::system_load` give any native provider the capabilities its
provider.toml declares.

### An app's own permissions

A plugin the user installs can read what every provider publishes and send any
of them messages, but for [what Moonframe guards itself](plugins.md#your-chats).
Where that would let it read or do too much in your app, declare permissions
of your own, once, as the app starts:

```rust
use moonframe::{Data, HostPermission, HostPermissions, Needs};

fn needs(message: &Data) -> Needs {
    match message.get("kind") {
        Some(Data::String(kind)) if &**kind == "find" => Needs::Nothing,
        Some(Data::String(kind)) if &**kind == "open" => Needs::Click("index.open"),
        // The app's own mods only.
        _ => Needs::Never,
    }
}

let permissions = HostPermissions::new([
    HostPermission {
        name: "index.read",
        title: "Read your index",
        icon: "eye",
        what: "Read the names of your files. It could send them to a website.",
    },
    HostPermission {
        name: "index.open",
        title: "Open files",
        icon: "file",
        what: "Open a file when you click something it drew.",
    },
])
.reading("index", "index.read")
.sending("index", needs);

moonframe::Moonframe::new("notes")
    .native("index", Index::default)
    .permissions(permissions)
```

- A plugin lists the ones it wants in its `moonframe.toml`, beside
  Moonframe's. The user is asked in the words of `what`, so say there what
  could go wrong. Changing `what` asks everyone again.
- Without a permission `.reading` names for a provider, a plugin gets
  `{ private = true }` as its `app.<name>`, hears nothing on
  `provider/<name>`, and can't read what the app draws. Named twice, either
  permission does.
- `Needs::Click` also takes the user's own click in what the plugin drew: a
  timer, a provider's news and an agent's press don't count.
- A component runs for whoever drew it, so one of the app's gives a plugin
  nothing more. A refused message is the mod's error.
- A plugin's mod must be `guarded` (`true` or `"package"`) to send what takes a
  permission, so no other plugin can have it do so. So must each mod it draws
  with `ui.mount` that sends such a thing.
- What a plugin was allowed to read it can give away: to a website, or to
  another plugin its mod answers. Moonframe shows it to no one else, but can't
  hold what the plugin's own code passes on, so let `what` say so. A plugin
  that reads should be `guarded` as well, so no other can ask it.
- The app's own mods, those it ships turned on, and the user's need none, and
  are trusted with what they do for others. One that sends a guarded provider
  what another mod told it, or publishes what it read there, lends that mod its
  leave, click and all: set `guarded = true` on it, or `"package"` if only the
  app's own should message it. One that is left open for plugins should take
  only what any of them may ask for.
- Start the names with your app's (`notes.read`): Moonframe's own are taken.
  32 at most.

### The Plugins page in your own Settings

An app with a Settings window of its own can show Moonframe's Plugins page in
it: the list, each plugin's switch and settings, and installing from a Git
repository.

```rust
moonframe::Moonframe::new("notes").plugins_in_settings(|plugin, cx| {
    // Open Settings on its Plugins page; keep `plugin` for `show`.
})

// In that window, whose root is `gpui_kit::component::Root`:
let page = moonframe::PluginsPage::new(window, cx); // none in a sealed build
page.update(cx, |page, cx| page.show(plugin, window, cx));
```

**Plugins…** and a plugin that opens its settings then go to your window. Call
`hide` as you turn to another page and keep this one, so nothing hidden runs.

### Connections

With the `connections` feature the app has **Settings…** (⌘,): what it is
connected to, who may read each connection (its agents, each of its mods),
and its plugins. The host draws that window, so nothing an agent wrote can
let itself in. `calendars` adds this Mac's calendars to it; an app adds its
own, such as the accounts its server keeps, with a
`moonframe::connections::Service`:

```rust
use moonframe::connections::{Act, Connection, Service, State};

struct Accounts(Client);

impl Service for Accounts {
    // Called on a thread of its own, so it may wait for the server.
    fn connections(&self) -> Result<Vec<Connection>, String> {
        Ok(self.0.accounts()?.into_iter().map(|account| Connection {
            account: Some(account.address),
            state: if account.expired { State::SignIn } else { State::Connected },
            ..Connection::new(account.id, "mail", account.name)
        }).collect())
    }

    // A switch, Connect, Sign In or Disconnect in Settings.
    fn act(&self, id: &str, act: Act) -> Result<(), String> {
        self.0.change(id, act)
    }
}

Moonframe::new("my-app").connections("accounts", Accounts(client))
```

The service keeps its data, its sign-ins and its users' answers: this only
shows and changes them. Call `connections::shared().changed()` when one
changes, and Settings reads the list again. Before the app's agents read an
account, `connections::shared().ask(&question)` asks the user and waits, so
call it on a thread that may.

It asks in a dialog, or on a card in the chat (`connect-card`, which
`agent-chat` has) once the app runs the `connections` provider and names the
mods whose card may answer:

```toml
# app/providers/connections/provider.toml
interval = 60.0
kind     = "native"
start    = "always"

[settings]
askers = ["shell"]     # never a mod an agent can write
```

A card counts only while this manifest and the mod it names come with the app
or are the user's own, and no installed package replaces one of the app's
components: a package's button inside the shell would answer as the shell. The
app asks in its dialog otherwise.

The types and the asking are a crate of their own, `moonframe-connections`,
which needs no window: a server or another toolkit can use it alone.

### Speech engines

Dictation (the `speech` provider, `use "dictation"`) turns a take into text
with an engine: Apple's, a local program or a remote service its settings
name, or one the app answers in its own Rust, with its own key and client:

```rust
use moonframe::{SpeechCancel, SpeechEngine};
use std::path::Path;

struct AcmeSpeech { keys: acme::Keys }

impl SpeechEngine for AcmeSpeech {
    fn status(&self) -> Result<(), String> {
        self.keys.speech().map(|_| ()).ok_or_else(|| "No key: sign in from Settings".into())
    }

    fn transcribe(&self, wav: &Path, cancel: &SpeechCancel) -> Result<String, String> {
        acme::transcribe(self.keys.speech().ok_or("No key")?, wav, || cancel.is_set())
    }
}

Moonframe::new("acme").speech_engine("acme", "Acme", AcmeSpeech { keys })
```

It shows in `app.speech.engines` as kind `host`, with what `status` says
when it is not ready. Unless the settings' `prefer` names it among the
others, a ready one is chosen first and one not ready falls back to them.
Both calls run off the window's thread; `transcribe` gets a 16-bit mono WAV
and should give up once `cancel.is_set()`. `remote()` (true unless the
engine says otherwise) tells a mod whether the voice leaves the machine.

### Async and tokio

With the `tokio` feature (on by default), a provider can be written with
`async fn` and use any tokio library (an HTTP client, a database driver):

```rust
use moonframe::{AsyncNative, Data, Handle};

#[derive(Default)]
struct Weather { client: reqwest::Client }

impl AsyncNative for Weather {
    async fn tick(&mut self, host: &Handle) {
        match self.client.get(URL).send().await {
            Ok(reply) => host.publish_json(&reply.json().await.unwrap_or_default()),
            Err(error) => host.fail(error.to_string()),
        }
    }

    async fn receive(&mut self, host: &Handle, from: &str, message: Data) { /* ... */ }
}

// .native_async("weather", Weather::default)
```

`start`, `tick` and `receive` keep a native provider's order: each is
awaited in turn on the provider's own thread, while the runtime's workers
drive its sockets and timers; each has a default that does nothing. Work
that should go on past a call goes on the runtime with `tokio::spawn` and
a clone of the `Handle`.

A view awaits what needs tokio with `moonframe::on_runtime`, from GPUI's
own executor:

```rust
cx.spawn(async move |this, cx| {
    if let Ok(page) = moonframe::on_runtime(fetch(url)).await {
        let _ = this.update(cx, |view, cx| view.show(page, cx));
    }
})
.detach();
```

Construct timers and other futures that need a runtime inside an `async`
block, so their constructors run on Tokio too:

```rust
moonframe::on_runtime(async {
    moonframe::tokio::time::sleep(std::time::Duration::from_secs(1)).await;
}).await?;
```

Passing `on_runtime(tokio::time::sleep(...))` directly from GPUI panics:
`sleep` needs a reactor when it is called, before the future is awaited.

The runtime is the app's own when it gives one, so providers and views
share its clients and pools. GPUI holds the main thread, so `run` blocks
there; keep the runtime on other threads:

```rust
fn main() -> std::process::ExitCode {
    let runtime = moonframe::tokio::runtime::Runtime::new().expect("a tokio runtime");
    Moonframe::new("notes")
        .tokio(runtime.handle().clone())
        .native_async("weather", Weather::default)
        .run()
}
```

`#[tokio::main]` works too: `run` takes the multi-thread runtime it is
called in. A current-thread runtime is passed over (the window would starve
it), and without one, Moonframe makes a multi-thread runtime the first time
something needs it. `moonframe::tokio` is the tokio it uses, and
`moonframe::runtime()` the runtime's handle. [examples/host](../examples/host)
has an async provider (`lookup`) and a view that awaits a tokio timer.

### Views

A GPUI view that Luau places where it likes:

```lua
ui.view { name = "editor", id = "main", props = { path = state.open } }
```

```rust
struct Editor { messenger: Messenger, /* ... */ }

impl Editor {
    fn new(init: &ViewInit, window: &mut Window, cx: &mut Context<Self>) -> Self { /* ... */ }
}

impl HostView for Editor {
    fn set_props(&mut self, props: &Data, cx: &mut Context<Self>) { /* new props */ }
}

impl Render for Editor { /* ... */ }
```

- `make` runs the first time a mod draws that `name` and `id`, after the
  frame (the first frame shows the empty box). The view is then kept by
  mod and id, like a terminal: across reloads, and while its pane is
  hidden.
- `ViewInit` gives the mod (`owner`), the `id`, the first `props`, and a
  `Messenger`. `messenger.send(data)` reaches that mod's `update`, from any
  thread.
- When the mod's `props` change, `set_props` runs and the view draws again.
- In the main window, hosted views draw over placeholders beside the cached
  Luau shell. Notifying a hosted view, its descendant, or a model read while
  drawing it schedules a redraw without rendering the shell again. Hosted
  roots are not implicitly cached: they render on each scheduled window
  frame. A host can cache its own subviews when it can satisfy GPUI's cache
  contract: notify the cached view or a descendant view when it changes.
  Notifying only a separate model does not invalidate a cached view in
  GPUI 0.3.12.
  Placement metadata (IDs, geometry, clipping and inherited text style) is
  reused while the shell is replayed, but discarded whenever a placeholder
  prepaints or the shell changes its placements. This does not cache hosted
  content or suppress host rendering.
- The `view` stylesheet rule styles the box it fills (`radius`, `padding`,
  `border`, ...). Previews in the Components window show a placeholder.
- Trackpad gestures: GPUI's `on_pinch` and `on_mouse_pressure` work as
  usual, and `moonframe::gestures::gestures()` adds what it lacks, as a
  child of the element it listens for (macOS; elsewhere it hears nothing):
  `div().relative().child(gestures().on_rotate(|event, window, cx| ...))`,
  with `on_smart_zoom` and `on_swipe` beside it.

`moonframe::Data` is what crosses between Rust and Luau: `Data::map`,
`get`, `as_str`, `as_i64`, `as_f64`, `as_bool`, and `From` for strings,
numbers, booleans and lists.

The hosted redraw regression tests run without a desktop:

```sh
cargo test --locked -p moonframe --no-default-features --lib hosted::
cargo test --locked -p moonframe --no-default-features --lib hosted_signal_redraw_benchmark -- --ignored --nocapture --test-threads=1
```

The benchmarks drive 50,000 model notifications with one or eight hosted
placements and check that every new value is painted while the shell and
host-owned cached sidebars never render again. Their elapsed time measures
the headless draw loop, not GPU presentation or display FPS. For comparisons,
build both versions with the same optimization settings (for example,
`--config 'profile.dev.package.moonframe.opt-level=2'`), alternate their test
binaries across multiple runs, and compare medians.

### More than one window

`moonframe::open_main_window(cx)` opens another main window of the app, a
little below and right of the front one (only the first window reopens
where it last was): its own copy of the Luau layout
and of each view (made again from `.view`), sharing the app's providers. A
host with its own menus calls it from its File > New Window; Moonframe's own
bar has **New Window** in the app menu (⌘N, Ctrl-N elsewhere), and a shell
can run `command = "new-window"`. A provider's data reaches every window;
its reply to a mod reaches that mod in the window that asked. Only the
first window keeps its mods' state across launches and its terminals in
herdr-core or tmux: another starts from each mod's `init`, saves nothing,
and its terminals are local shells that end with it. The app quits when its
last window closes.

When each window shows something of its own (another account, another
project), the host keeps that by the window's number:

- `moonframe::open_main_window_with(options, setup, opened, cx)` opens one at
  `options.bounds`, its mods starting from the front window's state with
  `like_front`. `setup` runs in it before it draws, with its number, and
  `opened` once it is open, or with `None` when it could not open.
- `ViewInit::window()` is the number of the window a view is made in, and
  `host.origin().window()` inside `Native::receive` that of the one a message
  came from.
- `Handle::publish_json_to(window, value)` shares `app.<name>` in that window
  alone, so its mods read it as they would any provider's. A window that opens
  later starts without it: publish to each as it opens.

## Check, run, ship

```sh
cargo run                       # the window, reloading app/ as it changes
cargo run -- --check            # load every module headlessly: run after each edit
cargo run --release -- bundle   # target/bundle/<Title>.app, or a Linux prefix
cargo run --release -- bundle --dist dist   # and dist/<Title>-<version>-<target>.zip + SHA256SUMS
```

`bundle` ships the running binary with the app's folder and the toolbox,
each with its WASM providers prebuilt and no sources, plus an icon and an
Info.plist, signed ad hoc. `--dist DIR` also writes what a GitHub release
carries: the bundle archived under a name with its version and platform,
and `SHA256SUMS`. With [`.updates("owner/repo")`](updates.md), the app
finds and installs those releases itself.

**Developer Mode**, in the app menu beside About, switches the tools for
changing the app as it runs (the Developer menu's Components…, Inspect Element ⌥⌘I,
Developer Tools ⌥⌘J, Reload Modules ⌘R) on and off, at once and without a rebuild, and is kept
for the app (and each profile) in `$XDG_STATE_HOME/<name>/developer`. It is
on until the user turns it off, in every build, a bundle included; an app
that must never show the tools builds without the `studio` feature. `--dev` and `--release` set it for one run. Its keys are bound in the
`developer` key context, so with it off ⌘R is the app's own again.

## Moving an existing GPUI app over

The way in is to make Moonframe the host from day one, with one big view:

1. `main` becomes `Moonframe::new("app")...run()`, and the app's current
   root view is registered as a view (`.view("app.workspace", ...)`).
2. `app/main.luau` is a shell that draws `ui.view { name =
   "app.workspace" }` filling the window. Nothing looks different, but the
   Luau shell, live reload, menus, themes and packages are already there.
3. Move pieces out one at a time: a sidebar, a status bar, a dialog becomes
   Luau (with the components), or a smaller `ui.view`, with the app's state
   as native providers.

The app's crates must use the library's GPUI version.

## Checking what miniapps draw

When a view gives an element something it does not take
(`ui.row { padding = 8 }`, `ui.button { selected = true }`, an icon that does
not exist), the window draws a warning sign in that element's place and the
rest still draws. The same problem reaches the host as data, so an agent
writing a miniapp can see that its page is broken.

**Live diagnostics.** Each refused element becomes a `ViewDiagnostic`:

| Field | Example |
| --- | --- |
| `module` | `user:fuubar`, `shell`, `files` |
| `path` | `column[1].row` (the element, as errors name it) |
| `element` | `row` |
| `key`, `value` | `padding`, `8` |
| `line` | the line of the mod's file that built the element |
| `message` | `expected one of none, small, normal, large` (without the path) |
| `suggestion` | `padding takes none\|small\|normal\|large on an element; pixels belong in styles`, `ui.button has no selected; use variant`, close icon names, `did you mean label?` |
| `level` | `Broken` (warning sign), `Deprecated` (still draws), `Strict` (only in strict checks) |

Each is told once per module and source revision. A module's set clears when
its source changes or its view draws without problems, so one that comes back
is told again. They are delivered three ways:

- `Moonframe::on_view_diagnostic(|d| ...)`, for every mod: the shell, the
  app's mods, entries and their instances. It runs on the UI thread, so keep
  it short.
- `EntryStatus::view_errors` through `on_entry_status`, for entries. A status
  is sent when the set changes, not on every frame, and is empty once fixed.
- The log, once each, at warn level (`view: user:fuubar:5: column[1].row.padding: ...`).

The warning sign's tooltip shows the same message and suggestion.

**Checks with data.** `moonframe::check_entry(path, &policy, &CheckOptions)`
(and `moonframe_core::entries::check_in` for the Luau alone) draws the view in
every case the options give. It returns each element diagnostic, Luau errors
with `file:line`, and instruction-budget overruns (`ran out of instructions`):

```rust
use moonframe::{CheckOptions, Data, RootPolicy, check_entry};

let found = check_entry(path, &RootPolicy::default(), &CheckOptions {
    name: Some("user:fuubar".into()),        // what app["user:fuubar"] holds
    roots: None,                             // Some(app roots): resolve the app's components
    app: vec![Data::map([("user:fuubar", sample)])], // fake `app` tables, each drawn
    state: vec![],                           // starting states, each drawn
    messages: vec![Data::from("open")],      // sent to `update`, drawn after each
    sizes: vec![],                           // for render_entry; views read no size
    strict: false,                           // see below
    capabilities: vec!["acme.entities".into()],
    luau_lsp: None,                          // Some(binary): also type-check statically
});
for diagnostic in &found {
    eprintln!("{diagnostic}"); // main.luau:10: error: column[1].row.padding: ... [app case 1]
}
```

The view is drawn with no data first, then with each `app` case. If the
entry has `sample.json` (or `provider/sample.json`), it is one more case,
under the entry's name. Ship one with every miniapp whose view depends on its
provider's data. With `strict`, classes and states that no rule styles, and
deprecated keys, are errors too.

**Static type-check.** With `luau_lsp` set (the binary
`scripts/setup-luau-lsp.sh` downloads), the entry's Luau is checked against
`types/moonframe.d.luau` in strict mode, with line numbers. It catches wrong
token values and wrong types where they are literals (`padding = 8`,
`tone = "loud"`). It does not catch unknown keys, which the drawing check
does. `moonframe_core::entries::typecheck(path, lsp)` runs it alone.

**Snapshots.** `entries.snapshot_view("user:fuubar")` on the `Entries` handle
(from any thread) returns the entry's view as the window last drew it, as a
`ViewSnapshot`:

- `tree`: plain data with `kind`, `path`, `line`, `class`, `text`, the sizes
  the view asked for, and `children`.
- `diagnostics`.
- `state`.
- `reads`: the `app` keys the view read.
- `error`.
- `draws`: a counter.

It is cut at 256 KiB (`truncated`). Laid-out sizes come from a headless render.

**Headless render.** With the `capture` feature,
`moonframe::render_entry(path, &policy, &options, (width, height))` draws the
entry alone in an offscreen window, with the first `app` case (or its
`sample.json`), from the first state and after its messages. It returns PNG bytes for an agent or a
vision model, the snapshot, and each element's laid-out bounds.

**The element schema.** `moonframe::schema()` returns as data (`to_data`,
`to_json`) the element kinds, their keys with types and allowed tokens, icon
names, style properties and token sets. It is built from the reader's own key
lists, so it cannot drift. Put it in an agent's prompt, or validate against it.

**Deprecations.** `schema().version` (`SCHEMA_VERSION`) is raised when an
element key is removed or renamed. Before that, the key keeps working for at
least one version with a `Deprecated` diagnostic naming its replacement. Once
removed, it is an unknown key whose suggestion still names the replacement.
Unknown keys are never tolerated silently: an element that has one draws a
warning sign and is reported.

For Luau declarations, connected component descriptors, transport
subscriptions, owner checks, cancellation and opt-in provider wiring, see
[Desktop commands](desktop-commands.md).
