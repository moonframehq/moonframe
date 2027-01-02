# Simple: creative studios and multi-surface workspaces

Status (2026-12-30): All three phases (Phase 1: live context chips,
multi-persona `app-chat`, `topbar = "own"` & activity `navigation = "own"`;
Phase 2: safe plugin access to `clip-editor`, WSOLA playback rate/frame stepping,
and editorial review controls; Phase 3: `moonframe-collections` SQLite provider +
MCP tools and `examples/plugins/studio`) are implemented in PR #904.

Make it easy to build rich, multi-surface knowledge-worker IDEs in Simple—the
kind of app people build on `pi-roam` (custom left navigation, workspace tabs in
the top bar, domain workshops such as film review/editing, songwriting or a
software factory, long-history named agents with personas in a side panel, live
context chips from the active surface into the composer, and shared persistent
project/artifact data).

Simple already has the hard half: native 120 Hz rendering, custom left
navigation (`region = "navigation"` and `navigation = "own"`), full-window
`activity` apps with a shell-owned side chat (`app-chat`), persistent kept chats
(`app:keep-chat`, Crew), live agent UI inspection and control (`look`, `act`,
`helpers`, `app:plugins`), and a native FFmpeg + VideoToolbox + CoreAudio media
engine (`moonframe-media`, `clip-editor`, `waveform-editor`, `ui.tracks`).

What is missing is the glue between a custom multi-surface app, its agents, its
media, and its data. This plan closes those gaps in three phases, each split
into reviewable pull requests that preserve Simple's security boundaries and the
1,000-line file ceiling.

## What already exists vs. what blocks studio apps

| Capability | Today in Simple | Gap |
| --- | --- | --- |
| Left sidebar | `region = "navigation"` and `navigation = "own"` (`simple-navigation.luau`) | Ready. |
| Top workspace tabs | `app-bar.luau` always draws a fixed 40 px bar with centered title | Apps with open tabs (`Studio`, `Film`, `JD · Film`) must stack a second bar underneath. |
| Side chat panel | `app-chat.luau` binds one chat per `app.id`, header hardcoded to `"Chat"` | Cannot host named agent personas (`Director`, `Songwriter`, `Ellis`), starter prompts, or switch between sessions/history. |
| Surface → chat context | `app-chat` routes `context` into `suggested` (writes into the draft textarea) | No live, removable context chip (`JD · Film · v1 · Cut 05 · 0:44:07 ×`) that updates as you scrub/select without clobbering what you type. |
| Plugin ↔ agent loop | `app-chat` starts a generic `window-N` chat; `app:brief` is global per plugin | Panel agent doesn't know its app's active surface, tools, or scoped brief; `activity` plugins and their panel chats are loosely coupled. |
| Media & video review | `providers/media/provider.toml` allows `clip-editor` only in `saved-*` and `window-*`; `media` has no playback speed; `clip-editor` has no frame step, FPS/frame readout, loop, compare, or comment callback | `activity` plugins cannot play video with `clip-editor` at all, and workshops cannot wire playhead/frame comments to the chat panel. |
| Shared persistent data | Per-mod `state` and transient topics only | Multi-view apps (Projects, Artifacts, Cuts, Beats, Comments) shared by UI and agents require writing a custom Rust/Wasm or process provider. |

## Security and architectural invariants

Every addition below follows Simple's existing trust model:

- **The shell owns every chat.** Apps and plugins never send a prompt, answer a
  permission, change a model/mode, or start an agent without a user action.
  Context chips and persona briefs are visible to the user before they send.
- **No hidden text reaches an agent.** Every label, detail and persona brief
  passes `unfit()` (UTF-8, bounded length/lines, no control or zero-width/bidi
  characters) and can be inspected and dismissed (`×`) over the composer.
- **Per-mod file isolation stays intact.** Opening `clip-editor` to plugins
  still funnels every file path through `moonframe-media`'s `reach.rs` file
  vetting (only app files, `Movies/Simple`, or files the user explicitly picked
  or dropped for *that* mod or the chat).
- **No frame waits, no idle redraws.** Playhead updates remain `publish =
  "latest"`, context chip updates never trigger chat re-renders while the panel
  is closed, and collections reads/writes go through `moonframe-store`'s
  existing background writer + read-only SQLite connections.
- **Line limits respected up front.** `apps/simple/main.luau` (976 lines),
  `app/components/agent-chat.luau` (997 lines), and
  `app/components/clip-editor.luau` (986 lines) are all near 1,000 lines; each
  phase extracts focused helper components rather than growing them past the
  limit.

---

## Phase 1: App-chat personas, live context chips, and titlebar slot

Goal: an `activity` app can look and feel like a multi-tab workspace with
switchable named agents in the right panel and a live context pill tracking the
active surface.

### 1A. Live surface context chips in `agent-chat` and `app-chat`

**Files:** `app/components/chat-files.luau`, `app/components/agent-chat.luau`
(extract chip/context helpers to `app/components/chat-context.luau` to stay
under 1,000 lines), `apps/simple/components/app-chat.luau`,
`apps/simple/components/simple-chat.luau`.

- Extend `simple/app-chat` messages with an optional `pin` field (separate from
  `context`, which keeps existing draft-suggestion behavior):
  ```lua
  {
    n = heard + 1,
    app = "<mod>",
    key = props.chat_key,
    show = "side",
    pin = {
      id = "jd-film-v1",              -- stable id; updates in place without resetting dismissed state for the same id
      icon = "film",                  -- optional Lucide icon
      label = "JD · Film · v1 · Cut 05 · 0:44:07", -- <= 80 chars, 1 line
      text = "Film: JD · Film\nCut: Cut 05 (v1)\nTimecode: 0:44:07 (frame 1063 @ 24fps)", -- <= 2000 chars, <= 40 lines
      still = "/abs/cache/still.png", -- optional: only accepted if already vetted in media cache / given to this mod
    }, -- or `pin = false` to clear
  }
  ```
- `chat-files.luau` renders `pin` as a pill beside attached files (with `×` to
  dismiss and a hover popover/tooltip showing the full `text` that will be sent).
  Updating `pin` while the user types **never touches `state.draft`**.
- When the user presses Send, `agent-chat` prepends the pinned `text` as a
  labeled context block (`[Context from <App>: <label>] ...`) in the sent
  prompt's `context` (and attaches `still` if present and user-visible on the
  pill). If the user clicked `×`, it is omitted until the app pins a new `id`
  or the user re-attaches it.
- Keep `simple/app-chat`'s existing single-use `chat_key` rotation; allow
  `pin`-only updates from the currently shown app without requiring `show` to
  reopen a closed panel (if the panel is closed, store the latest `pin` and show
  it when opened).

### 1B. Multi-agent personas and session switcher in `app-chat`

**Files:** `apps/simple/components/app-chat.luau`, new
`apps/simple/components/app-chat-head.luau`,
`apps/simple/components/simple-chat.luau`,
`apps/simple/providers/chat/provider.toml` (only if new chat settings are
needed), `crates/moonframe-core/src/workspace/agent_tools.rs` (scoped briefs).

- Let an `activity` app declare named **personas** in `tab.props.agents` (or
  send them via `simple/app-chat`):
  ```lua
  tab = {
    title = "Studio",
    icon = "clapperboard",
    props = {
      agents = {
        {
          id = "director",
          name = "Director",
          icon = "clapperboard",
          about = "Visual storytelling and editorial judgment",
          brief = "You are Director, helping review cuts, pacing, and framing...", -- <= 2000 chars
          starters = {
            { label = "Work through the story", prompt = "Let's walk through the story arc of this cut." },
            { label = "Keep the idea, change the frame", prompt = "Keep the story beat here, suggest a stronger frame." },
            { label = "Plan a different take", prompt = "Plan an alternate take for this beat." },
          },
        },
        { id = "songwriter", name = "Songwriter", icon = "music", about = "Lyrics, melody and arrangement", ... },
      },
    },
  }
  ```
- **Multiple sessions per persona:** `app-chat` stores
  `chats[app_id][persona_id] = { active = chat_id, list = { { window, chat, title } } }`
  instead of a single `state.chats[open.id]`.
- **`app-chat-head.luau`** replaces the hardcoded `"Chat"` header when an app
  declares personas (falling back to today's header when it doesn't):
  - Persona switcher dropdown (`Director ∨`) showing all declared personas with
    live status dots (`working` / `waiting` / `unread` from `app.chat.chats`).
  - Session history popover (switch between previous chats for this persona),
    **`+`** button (start a fresh session for this persona), expand-to-full,
    and close (`×`).
- **Empty-state persona hero:** when a persona session has no messages yet,
  `simple-chat` displays the persona's icon, `name`, `about`, and clickable
  `starters` above the composer (reusing `agent-chat`'s existing `suggestions`
  prop).
- **App-driven switching:** an app can ask `simple/app-chat` with
  `agent = "director"` (e.g., when the user clicks `Director` in its left
  navigation, or opens a Film tab) to switch the right panel to that persona's
  active chat without starting an agent until the user sends.
- **Scoped brief & tighter app ↔ agent loop:**
  - When a chat starts inside an `activity` app, `simple-chat` includes the
    persona's `brief` (shown as an inspectable "Role" badge/popover on first
    start so a plugin can never smuggle hidden instructions), names the active
    app mod as the primary `look`/`act` surface (when the app sets
    `agents = true`), and lists the app's own `agents.tools` (if permitted via
    `chats.tools`).
  - Long-history retention: chats started for a persona can opt into
    `app:keep-chat` (with the existing `chats.keep` permission for installed
    plugins) so named studio agents are never pruned by chat-age cleanup.
  - Also relax the `app:start-chat` restriction only if needed—keep `agents =
    true` blocked from `app:start-chat`, because `app-chat` itself handles
    starting chats on user Send, not on programmatic mod clicks.

### 1C. Titlebar workspace slot in `app-bar`

**Files:** `apps/simple/components/app-bar.luau`,
`apps/simple/components/simple-frame.luau`,
`apps/simple/components/simple-apps.luau`.

- Mirror `navigation = "own"` with `topbar = "own"` in `tab.props`:
  ```lua
  tab = { title = "Studio", icon = "clapperboard", props = { topbar = "own", navigation = "own" } }
  ```
- When an `activity` app declares `topbar = "own"`, `app-bar.luau` mounts
  `ui.mount { found.id, id = "topbar", props = { topbar = true, app = found.id } }`
  in the middle slot (between the macOS traffic lights / back button on the left
  and Simple's account-asks, pin, copy-link, and chat-toggle controls on the
  right).
- **Safety:** Simple still owns the drag area, traffic lights, escape button
  back to Chats, pin/link, and `Cmd-K` / `Cmd-,`. A broken `topbar` view falls
  back cleanly to the app's title text.
- **State sharing:** Just like `navigation = "own"`, the `topbar` mount shares
  the same package and communicates tab switches/closes to the main view via a
  mod-scoped topic (e.g. `studio/tabs`).

---

## Phase 2: Media & editorial review controls for creative workshops

Goal: an `activity` plugin (or chat window) can build a full film-review
workshop like Limspace's `Watch / Frames / Story / Review / Edit` surface using
Simple's native Metal/FFmpeg media engine, with frame-accurate controls wired
straight into the side chat panel.

### 2A. Open `clip-editor` (and `media`) safely to `activity` plugins

**Files:** `crates/moonframe-providers/src/mods.rs`,
`crates/moonframe-media/src/native.rs`,
`crates/moonframe-media/src/native/reach.rs`,
`apps/simple/providers/media/provider.toml`.

- Today `Components::allows` (`crates/moonframe-providers/src/mods.rs`) rejects
  every sender containing `:` (all installed plugins, e.g.,
  `acme:studio/clip-editor#main`) and only matches numeric suffixes like
  `window-*`.
- Add a clean, explicit pattern in `Components`—e.g. `plugin:*/clip-editor` (or
  a dedicated `app_components = ["clip-editor"]` setting in `media`'s
  `provider.toml`) that matches **only** when:
  1. the leaf component is Simple's built-in `clip-editor` (already guaranteed
     unshadowable by plugins per `docs/plugins.md`), and
  2. the calling mod is an active `activity` / `window-*` / `saved-*` mod.
- Keep `reach.rs` strictly scoped by calling mod (`window(from)`): a file the
  user picks for plugin A is never readable by plugin B or `window-3`. Update
  `reach::window()` so `acme:studio#shown/clip-editor#a` resolves to
  `acme:studio` (unit-tested in `reach.rs`).

### 2B. Playback speed, frame stepping, loop, and A/B compare in `moonframe-media`

**Files:** `crates/moonframe-media/src/native.rs`,
`crates/moonframe-media/engine/src/input.rs`,
`crates/moonframe-media/engine/src/player.rs`,
`crates/moonframe-media/engine/src/audio.rs`,
`crates/moonframe-media/src/clock.rs`, `docs/media.md`.

- Add `"loop"`, `"rate"`, `"scrub"`, and `"peaks"` to `WATCHES` (kept sorted) in
  `crates/moonframe-media/src/native.rs` so `clip-editor` can loop ranges,
  scrub smoothly, change playback speed, and display audio waveforms.
- Implement variable playback rate (`{ rate = 0.25 | 0.5 | 1 | 1.5 | 2 }`) in
  the media engine:
  - Scale the video presentation clock by `rate`.
  - For audio, use FFmpeg's `atempo` filter (or pitch-preserved resampling) at
    common review speeds (`0.5x`, `1x`, `1.25x`, `1.5x`, `2x`), muting cleanly
    outside supported bounds.
  - Publish `rate` in `app.media`.
- Expose exact frame info in `app.media`: `fps` is already published; add
  `frame` (integer frame index at `playhead`) or compute deterministically from
  `(playhead, fps)` and support `{ step = -1 | 1 }` in the engine so single-frame
  stepping decodes the exact previous/next frame reliably even on variable-FPS
  or B-frame H.264/HEVC clips.

### 2C. Editorial review props & callbacks on `clip-editor`

**Files:** `app/components/clip-editor.luau` (split transport/review bar into
`app/components/clip-controls.luau` and frame-note overlay into
`app/components/clip-annotator.luau` so every file stays well under 1,000
lines).

- Add optional props to `clip-editor` (all off or backward-compatible by default
  so existing chat video windows stay clean and minimal):
  - `review = true`: shows frame-step buttons (`|<` `>|`), SMPTE timecode +
    `24 fps · Frame 1063`, speed selector (`0.5× / 1× / 1.5× / 2×`), loop
    toggle, volume popover, and `Comment` (`M`) shortcut button.
  - `markers = { { id, label, from, to? } }`: named beats/scenes (e.g.
    `B02 - The embrace`) shown in a compact footer selector with In/Out loop
    buttons; selecting a marker seeks to `from` and optionally loops `from..to`.
  - `compare = { label, path }` (optional second cut): toggles a side-by-side or
    wipe-still comparison view (one active `ui.video` + synchronized still from
    the comparison cut, respecting macOS's one-active-player design).
  - `on_moment` / `on_comment` message templates: emit
    `{ at, frame, fps, timecode, shot, marker?, note?, still? }` to the parent
    mod whenever the playhead pauses/seeks or the user adds a comment—so a
    workshop mod can push a live `pin` directly to `simple/app-chat` in 5 lines
    of Luau.

---

## Phase 3: Shared workspace/artifact store + reference Studio plugin

Goal: pure-Luau multi-surface plugins (and the agents assisting them) can share
structured Projects, Artifacts, Cuts, Beats, and Comments across mods without
writing a custom Rust Wasm or process provider—Simple's lightweight answer to
`pi-roam`'s Things layer.

### 3A. Built-in `collections` (workspace records) native provider

**Files:** new crate `crates/moonframe-collections/` (wired into
`crates/moonframe-providers`, `apps/simple/providers/collections/provider.toml`),
backed by `crates/moonframe-store` SQLite patterns (`SQLITE_OPEN_READ_ONLY`
readers + dedicated writer thread, numbered migrations).

- **Data model:** scoped namespaces (one per plugin package or user workspace,
  never shared across unrelated plugins unless explicitly declared):
  - `kind`: short string (`"project"`, `"film"`, `"cut"`, `"beat"`, `"comment"`,
    `"artifact"`, `"song"`)
  - `id`: stable string
  - `parent`: optional parent `id` (for Project → Film → Cut → Beat trees)
  - `title`, `status`, `tags`, `updated_at`, and `data` (bounded JSON map,
    e.g. <= 64 KiB per record, <= 10,000 records per namespace)
- **Mod API (`provider:collections`):**
  - Mutations: `{ put = { kind, id?, parent?, title, status?, tags?, data } }`,
    `{ patch = { id, ... } }`, `{ delete = id }`.
  - Queries / reactive views: `{ watch = { namespace, kinds?, parent?, query? } }`
    publishes filtered summaries to `app.collections[namespace]` (bounded to
    keep Luau views fast and under the 1 MiB publish cap), plus one-shot
    `{ get = id }` for full record `data`.
  - Multiple mods in the same plugin (`navigation`, `topbar`, main `activity`
    surface, `right` tabs, `settings`) automatically stay in sync through the
    same namespace.
- **Agent MCP tools (`moonframe-collections`):**
  - Exposes `collection_list`, `collection_get`, `collection_put`,
    `collection_patch`, `collection_delete` to chats running inside an app that
    opts in (or with user approval), scoped to that app's namespace.
  - Because writes publish immediately to `app.collections`, when `Director`
    adds a beat, updates a cut, or resolves a review comment via a tool call,
    the Film workshop UI updates live on the very next frame—no file rewrite or
    mod reload required.
- **Security:**
  - Every plugin gets its own isolated namespace (`<plugin-id>`) with no extra
    permission needed for local-only storage (like `mod` state today, just
    structured and shared across the plugin's mods and agents).
  - Reading/writing *another* namespace or exposing tools to chats outside the
    app requires explicit user approval, matching `boards` and `memories`.

### 3B. Reference plugin: `examples/plugins/studio` + updated `simple-plugins` skill

**Files:** `examples/plugins/studio/` (`moonframe.toml`, `mods/studio/main.luau`,
`components/studio-nav.luau`, `components/studio-tabs.luau`,
`components/studio-film.luau`, `tests/studio.luau`),
`apps/simple/providers/agent_skill/simple-plugins/SKILL.md`,
`apps/simple/providers/agent_skill/simple-plugins/reference/luau.md`,
`apps/simple/README.md`, `docs/plugins.md`.

- Build a clean, pure-Luau reference plugin (**Studio**) demonstrating every
  new primitive together:
  - Left navigation (`navigation = "own"`) with Projects, Workshops, and Agents
    (`Director`, `Editor`).
  - Top workspace tabs (`topbar = "own"`).
  - Film review workshop using `clip-editor { review = true, ... }` with beat
    markers, frame comments, and live `pin` context chips sent to `Director` in
    `app-chat`.
  - Persistence via `provider:collections` so both the UI and `Director` read
    and update Cuts, Beats, and Comments live.
- Update the `simple-plugins` skill and `docs/plugins.md` so any user can ask
  Simple (or Claude Code / Codex / Pi) *"build me a songwriting / film / book
  studio plugin"* and get it right on the first try.

---

## Pull request sequence and verification

| PR | Scope | Verification |
| --- | --- | --- |
| **PR 1** (Phase 1A) | Live `pin` context chips in `app-chat` + `chat-files` + `agent-chat` (with `chat-context.luau` split) | Luau unit tests via `moonframe mod test`, `just ci`, light/dark screenshots of pinned chip + hover preview + dismiss |
| **PR 2** (Phase 1B) | Multi-persona & multi-session `app-chat` (`app-chat-head.luau`), starter hero, scoped persona brief | Luau tests for persona switching, session history, unseen-character rejection; `just ci`; screenshots |
| **PR 3** (Phase 1C) | `topbar = "own"` slot in `app-bar.luau` and `simple-frame.luau` | Luau tests + fallback test on broken topbar; `just ci`; screenshots |
| **PR 4** (Phase 2A–2B) | Plugin access to `clip-editor` (`Components` + `reach.rs`), `WATCHES` expansion, playback `rate` & `step` in `moonframe-media` | `just test-media`, Rust unit tests in `mods.rs` and `reach.rs` proving cross-plugin isolation, `just ci` |
| **PR 5** (Phase 2C) | `clip-editor` review bar (`clip-controls.luau`, `clip-annotator.luau`), beat markers, compare view, `on_moment` / `on_comment` callbacks | `just check-file-size`, `just ci`, screenshots in light/dark mode |
| **PR 6** (Phase 3A) | `moonframe-collections` crate + Simple provider + scoped agent MCP tools | Rust concurrency/migration/isolation tests, benchmark confirming zero main-thread blocking, `just ci` |
| **PR 7** (Phase 3B) | `examples/plugins/studio` reference plugin + `simple-plugins` skill & docs updates | `just test-plugins studio`, `just ci`, end-to-end screenshots of Studio running in Simple |
