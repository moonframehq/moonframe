# Diagrams

Diagrams in Moonframe that people draw and agents generate: a freeform
editor, Mermaid and Graphviz fences drawn in any markdown (chat answers
first), and live diagrams an agent builds and updates while it works.
All of it is built in Moonframe; Sheprd gets it when it moves onto
Moonframe's chats.

## Goals

- **Beautiful by default.** Diagrams are drawn with the app's own style
  (colors, fonts, corners, light and dark), not as a pasted Mermaid image.
- **Agents describe, Moonframe lays out.** An agent sends nodes and edges,
  never coordinates. Layout is stable: adding a node does not move the rest.
- **Live.** A diagram grows as an answer streams in or as an agent patches
  it; new nodes grow in, a highlighted path carries tokens.
- **Fast.** 1,000 shapes drag and zoom smoothly; layout runs off the UI
  thread.
- **One view everywhere.** Markdown fences, `ui.diagram` in Luau and the live
  provider all draw through the same Rust view.

## Architecture

```
mermaid / dot text ─┐
agent graph (MCP) ──┼─> moonframe-diagram: model -> layout -> view (GPUI)
.moonframe/diagrams ┘        ^                         │
Luau document (ui.diagram) ──┘           edits as messages back to Luau
```

- **`crates/moonframe-diagram`**: the model (nodes, edges, groups, kinds,
  styles), the parsers, the layout and the GPUI view. It depends only on
  gpui and gpui-kit, never on the `moonframe` crate, so any gpui-kit app can
  embed it. Parsing and layout are plain data with no gpui, tested
  headless. Split into modules by responsibility (`model`, `parse/mermaid/*`,
  `parse/dot`, `layout/*`, `view/*`).
- **`ui.diagram`**: a host element in `crates/moonframe` behind a `diagram`
  cargo feature (as `ui.map` is behind `map`), on in the starter.
- **`diagrams` native provider**: its own crate. Takes diagrams from agents
  and files and shares them as `app.diagrams`.

## Phases

### 0. Luau editor (done)

`app/components/diagram.luau` and `examples/diagram`: shapes, drag, resize,
connectors, selection, pan and zoom, undo, kept across launches. It is the
behaviour spec for the Rust view: every interaction it has, the view keeps.

The spec, as built:

- **Document is the parent's.** Props `shapes` (`id kind x y w h label?
  fill?`, world pixels, bottom first), `links` (`id from to label?
  dashed?`), `selected`, `tool`. The canvas keeps only its view (pan, zoom)
  and the gesture under way, and sends one message per gesture:
  `selected`, `moved` (list of `id x y`), `resized`, `created` (`kind x y
  w h`), `connected` (`from to`), `edited` (`id label`), `deleted` (ids),
  `duplicate` (ids), `tool`, `zoom`. The parent sends it `zoom_by`,
  `zoom_to`, `fit`.
- **Gestures.** Press a shape: select it (shift toggles), drag moves the
  selection. Press empty space: marquee (shift adds). Corner handles
  resize, side ports drag out a connector dropped on another shape. A
  shape tool clicks (default size) or drags (that box) a new shape.
  Double-click edits the label in place. Hand tool or middle button pans;
  scroll pans, pinch or ⌘-scroll zooms about the pointer (10 % to 400 %).
  Keys: delete, escape, ⌘A, ⌘D, arrows nudge (shift ×10), ⌘0, ⌘=, ⌘-.
  Single-letter tool keys (V H R D O T S C) live in the app's menu: a
  row's `keys` never take what types text.
- **Links** route as elbows out of the facing sides; boxes apart on both
  axes get one bend, into the other's top or bottom. Labels sit on the
  middle; a label (or a dot, without one) selects the link.

Measured (release build, M-series Mac, `RUST_LOG=moonframe::perf=trace`, a
60 Hz driver sending what a drag sends to `editor/diagram#main`; medians):

| Shapes on screen | Drag: views per step | Drag: frame build | Pan: views | Pan: frame |
| --- | --- | --- | --- | --- |
| 100 (fit) | 3.3 ms | 1.7 ms | 2.8 ms | 1.3 ms |
| 500 (fit, all visible) | 11.6 ms | 4.8 ms | 9.1 ms | 3.1 ms |
| 500 at 100 % (about 60 visible, the rest culled) | 3.6 ms | 0.8 ms | 4.2 ms | 0.8 ms |
| about 1,000 | no longer works | | | |

What it shows:

- Hundreds of shapes on screen at once miss 60 Hz: 500 cost about 16 ms
  a step (Luau builds every visible node again for each pointer move).
- **A hard ceiling near 700 shapes.** State and props may hold 10,000
  values; at about 1,000 shapes the document is too big to be saved and
  to reach the canvas, which then draws nothing. The canvas instance's
  Luau memory reached 4.1 of its 8 MiB at 500.
- Text cannot scale with zoom (sizes are tokens), so labels hide below
  45 %; corners and strokes don't scale either. Diamonds need a rotated
  shape Luau can't draw: `pill` stands in.
- The Rust view must take the document once and edits as messages, not
  the whole document as props each frame.

Two host fixes came out of measuring: `RUST_LOG` printed nothing for an
app without log layers of its own (an empty layer list turned every event
off), and `measure` was not sent again in a headless window that reused an
id (so a second render drew an empty canvas).

### 1. The model, layout and view (done, with phase 2)

`crates/moonframe-diagram`: `model`, `geometry`, `layout` (`rank`,
`order`, `place`, `layered` and its `route`, `placed`, `sequence`,
`groups`) and, behind its `view` feature, `view` (`camera`, `scene`,
`hit`, `input`, `snap`, `paint`, `style`).

As built:

- Ranks by longest path after breaking cycles with a depth-first walk;
  sources pulled down beside what they point at. Long edges get a
  stand-in per rank. Order by barycenter sweeps (12) with neighbour swaps
  in ranks of up to 48, a Fenwick-tree crossing count, and group members
  kept side by side. Coordinates by isotonic regression (pool adjacent
  violators) toward the neighbours' weighted middle, stand-ins pulling
  hardest so long edges run straight. Edges leave a node's facing side at
  ports spread in the order of where they go, and bends in one gap take
  tracks of their own.
- Incremental: a node keeps at least its previous rank, and ranks start
  in the previous order, which a sweep only replaces with fewer crossings.
- Placed diagrams: routes chosen among elbows and L shapes by what they
  cross (a grid index of the nodes), length, bends and whether they enter
  the target's facing side; detours only around what blocks the plain
  shapes. A node with no place goes beside a placed neighbour.
- The view lays out up to 150 nodes at once and bigger diagrams on a
  background thread, easing nodes to their new places (240 ms) and fading
  edges in. Drags reroute only the edges touching what moves. Labels wrap
  at words to the box; text under 4 px is not drawn.
- Not yet: edges avoiding each other (labels of two edges in one gap can
  touch), a jog where one edge meets a node whose side spreads several
  ports, label editing for edges, `icon`.

Measured (release, M-series Mac):

| Layout (`cargo run --release -p moonframe-diagram --example layout-bench`) | 100 nodes | 500 | 1,000 |
| --- | --- | --- | --- |
| layered (about 1.4 edges a node) | 0.6 ms | 3.8 ms | 9.1 ms |
| placed, routed | 1.9 ms | 21 ms | 58 ms |
| one node added to 500, from the last layout | | 3.8 ms | |

| A frame while dragging (`diagram::bench`, headless, CPU) | idle | one node | 100 nodes |
| --- | --- | --- | --- |
| 1,000 nodes, all in view (21 %, labels too small to draw) | 3.3 ms | 3.7 ms | 4.0 ms |
| 1,000 nodes at 60 % (labels drawn) | 1.5 ms | 1.3 ms | 1.4 ms |
| 500 nodes, all in view (33 %) | 2.4 ms | 2.5 ms | 2.6 ms |

Both targets are met: 500 nodes lay out in 3.8 ms (target 30 ms), and a
drag frame with 1,000 shapes costs under 4 ms, where the Luau canvas
spent about 16 ms on 500.

The plan as first written:

- Model: node `id`, `label`, `sublabel`, `kind` (box, rounded, pill,
  diamond, circle, cylinder, note, text), `icon`, `tone`, `group`; edge
  `from`, `to`, `label`, `kind` (arrow, line, dashed, thick), `ends`;
  groups (nested); optional fixed positions (the editor's), else laid out.
- Layout: layered (Sugiyama-style: ranks, crossing reduction, coordinate
  assignment) for flowcharts, top-down or left-right; lanes for sequence
  diagrams; orthogonal edge routing around nodes with rounded corners.
  Incremental: a new layout keeps existing nodes' ranks and order where it
  can. Runs on a background executor; the view animates to the new spots.
- View: hit-testing, selection (click, shift-click, marquee), drag, resize
  handles, connecting from a node's edge, pan (drag on empty space, scroll),
  zoom (pinch, cmd-scroll, fit), snapping guides, keyboard (delete, arrows,
  cmd-A, cmd-Z handled by Luau). Read-only mode for agent diagrams.
- Benchmarks in the crate (layout of 100 / 500 / 1,000 nodes; frame time
  while dragging). Targets: layout of 500 nodes under 30 ms, drag at the
  display's frame rate with 1,000 shapes.

### 2. `ui.diagram` (done)

As built: a hosted view registered by Moonframe itself behind the
`diagram` feature (on in the starter; `app.capabilities.diagram`), so
`ui.diagram { ... }` is `ui.view { name = "diagram", props = ... }` with
the props spelled out. `crates/moonframe/src/diagram.rs` reads props
(`read.rs`) and turns the view's events into messages (`tell.rs`).

- Props: `shapes`/`links` (the Luau canvas's document, as it is) or
  `document`; `mode`, `tool`, `selected`, `highlight`, `camera` (`fit`,
  `zoom`, `zoom_by`, acted on per `seq`), `scroll = "focus"`.
- Messages keep the Luau canvas's names (`selected`, `moved`, `resized`,
  `created`, `connected`, `deleted`, `edited`, plus `opened`, `zoom`,
  `tool`) rather than the ones first planned, so `examples/diagram` uses
  either canvas with the same `update`.
- `examples/diagram` uses `ui.diagram` when the build has it, else the
  Luau canvas; diamonds draw as pills there.
- `flows` (tokens travelling paths) and `layout` as a prop are left for
  later; `direction` sits in the document.
- Rune draws its "not here" placeholder for any `ui.view`.
  `docs/rune-coverage.md` is generated from components, so it is noted
  here rather than there.
- The 10,000-value limit stays: a document is props, so about 1,000
  shapes is the most a mod can hand over (as for any mod state).
  Diagrams bigger than that come from a provider (phase 5) or from text
  (Mermaid, phase 3), which is one value however many nodes it names.

The plan as first written:

- Props: `document` (model as a table), `mode` (`view`, `edit`),
  `selected`, `highlight` (node and edge ids), `flows` (paths with tokens,
  as `flow-diagram` has), `fit`, `layout` (`down`, `right`), `to`.
- Messages back to the mod: `select`, `move`, `resize`, `connect`, `delete`,
  `edit_label`, `open`, each with ids and values, so Luau owns the document
  and undo. A view never changes its document on its own.
- The Luau editor of phase 0 switches its canvas to `ui.diagram` when the
  feature is built, and keeps its Luau canvas otherwise.
- Catalogue entry in `crates/moonframe-core/src/catalogue/elements.md`,
  types in `types/moonframe.d.luau`, `just components`. Rune draws a
  placeholder with the title; note it in `docs/rune-coverage.md`.

### 3. Mermaid and Graphviz (done)

As built: `crates/moonframe-diagram/src/parse` (`mermaid/{flowchart,
sequence,state,class,er}.rs`, `dot.rs`) and `src/write.rs`, hand-written
(no dependency): front matter, `%%{init}%%` and comments passed over;
labels lose `<br>`, tags, markdown strings and `#quot;` entities.

- Flowchart: every bracket shape, `-->` `---` `-.->` `==>` `--o` `--x`
  `<-->` `~~~`, `|labels|` and `-- inline -->` labels, `&`, chains,
  nested subgraphs, `classDef`/`class`/`:::`/`style` as fills (a class
  named `danger`, `success`... gives that tone), Mermaid 11's `@{ label }`.
- Sequence: participants and actors with aliases, every arrow, `+`/`-`
  activations, notes; `loop`/`alt`/`opt`/`par`/`rect`/`critical`/`box`
  keep their messages but draw no frame yet.
- State (composites as groups, `[*]` as dots, transitions into a
  composite to its start), class (members under the name, every
  relation's heads), ER (attributes; "many" as an open head).
- DOT: `graph`/`digraph`, attribute lists, scoped `node`/`edge` defaults,
  chains, subgraphs as edge ends, `cluster_*` as groups; `rankdir`,
  `shape`, `style`, `fillcolor`, `dir`, `arrowhead`/`arrowtail`.
- `ui.diagram { mermaid = "..." }` or `{ dot = "..." }` draws text; what
  does not parse shows its reason in the view's corner.
- Fixtures in `crates/moonframe-diagram/tests/fixtures` (my own, modelled
  on what agents write) with readable snapshots, each also laid out (no
  overlaps, every edge routed), and round trips through the writer.

What agents write (the fenced diagrams in this Mac's Claude transcripts,
2026-11): about 100 flowcharts and 50 sequence diagrams, nothing else; no
DOT. Two thirds of flowcharts label edges with `|...|`, 43 % use `{}`
decisions, a third quote labels; most sequence diagrams alias
participants. `cargo run --release -p moonframe-diagram --example
parse-corpus -- DIR` over the 129 intact ones: 127 parse (98 %); the
other two are not valid Mermaid (`D>S:`, likely `<<->>` lost on the way).
The transcripts stay out of the repository.

Layout fixes found on these: labels sit on the leg into their target
(their own column, so labels of edges bending in one gap no longer
meet), and a long edge's stand-ins a few pixels off its line are put on
it, so it runs straight.

Not yet: frames for sequence blocks, an edge going back up the ranks
still meets its target where the forward edges leave it.

The plan as first written:

- Our own Mermaid parser (no Node, no mermaid.js), into the model:
  `flowchart`/`graph` (all node shapes, edge kinds, labels, subgraphs,
  `classDef`/`class`/`style` mapped onto tones), `sequenceDiagram`,
  `stateDiagram-v2`, `classDiagram`, `erDiagram`. Others (gantt, pie,
  mindmap, timeline, git graph) later, by what agents write most.
- Graphviz DOT: check whether `layout-rs` parses enough; else a small DOT
  parser of our own. Layout is always ours, so both look alike.
- Unsupported syntax: the fence shows as a normal code block, as math does,
  with a small note why.
- Writer: model to Mermaid, for "copy as Mermaid" and round trips.
- Fixtures: a folder of real agent-written diagrams (collect from
  transcripts) with snapshot tests of parse and layout.

### 4. Fences in markdown (done)

As built: `crates/moonframe/src/render/markdown/diagram.rs`, a block
parser and renderer as `math.rs` is, behind `diagram`, so every
`ui.markdown` (`chat-markdown`, `agent-chat`, docs, notes) draws
` ```mermaid `, ` ```dot `, ` ```graphviz ` fences.

- Drawn with moonframe-diagram's new `view::picture`: stateless, fitted
  to the width (never past 100 %), at most 480 px tall, labels measured
  in the theme's font. No scroll is taken, so a chat scrolls past it.
- Each fence's text is laid out once and cached (256 kept). Streaming:
  a version that parses is laid out from the longest earlier one it grew
  from (nodes keep their places); one that doesn't yet shows that earlier
  one, so it never flickers back to source.
- "Copy as Mermaid" (the writer's text, also for DOT) and "Copy source"
  in the corner.
- What doesn't parse, or has over 300 nodes (laid out as the document
  draws, so a bigger one would hold the window up), shows as code with
  why.
- Not yet: pan and zoom after a click, and "Open" in a pane with "Edit a
  copy". A picture has no state, and a block renderer can't keep a view
  entity safely (gpui keyed state only works while laying out or
  painting); this comes with the chat cards of phase 6, which own their
  views.

The plan as first written:

- A markdown plugin, as `crates/moonframe/src/render/markdown/math.rs` is,
  behind the `diagram` feature: ` ```mermaid ` and ` ```dot ` (and
  ` ```graphviz `) draw as diagrams in every `ui.markdown`, so
  `chat-markdown`, `agent-chat`, docs and notes get them at once.
- Streaming: while the fence is open, keep showing the last version that
  parsed and lay out again as it grows; never flicker to source and back.
- In a chat: full width, a height cap, no scroll hijack (pan and zoom only
  after a click inside); a corner with "Source", "Copy as Mermaid", "Open".
  Open shows it in a pane in `ui.diagram`'s view mode, with "Edit a copy".

### 5. Live diagrams from agents (done)

As built: `crates/moonframe-diagrams` (behind `diagram`), with the MCP
server and the provider meeting in a folder, one JSON file per diagram
(`store.rs`): `$MOONFRAME_DIAGRAMS`, else the cache's
`moonframe/diagrams`. Files keep the two apart: the server can start
before the app, outlive it, or belong to an agent the app didn't start.

- `moonframe mcp diagrams [--dir] [--agent]` (`mcp.rs`, routed first
  thing in `cli::main`, as stdout is the protocol's): JSON-RPC over stdio
  with `diagram_show` (Mermaid, DOT or a graph; a parse error goes back
  to the agent with its line, so it can fix it), `diagram_patch` (add or
  remove nodes, edges, groups; set fields), `diagram_highlight` (ids and
  a note), `diagram_close`. A restarted server picks diagrams up from
  their files.
- moonframe-acp offers it in every `session/new`
  (`moonframe_providers::mcp::offer`, set by Moonframe at launch to its
  own executable), and the `chat` provider gives it to `agent-chat`'s
  agents (below). Agents in a
  terminal can add the same command to their MCP settings.
- The `diagrams` native provider (`provider.rs`) reads that folder and
  the project's `.moonframe/diagrams` (`.mmd`, `.dot`, `.json`) each
  second, reads a file again only when it changed, and publishes
  `app.diagrams` (typed in `app/providers/diagrams/types.luau`) only when
  something did: newest first, each with the `document` `ui.diagram`
  takes, documents dropped past a budget of 8,000 values so a publish
  stays under 10,000. `{ close = key }` removes an agent's diagram (only
  a JSON file the MCP server wrote, `agent/<id>.json`). Files are read
  through the folder opened, never through a link.
- `examples/diagram` lists them under FROM AGENTS (the app's
  `live-diagrams` component) and shows one read-only with the agent's
  highlight and note.

Checked end to end: the release binary driven over stdio like an agent
writes the file, and the app (captured with a driver mod picking it)
draws it with its highlight.

- Agents in `agent-chat` get the tools too: the `chat` provider passes
  the same list to Sheprd's `sheprd-acp` with `--mcp-server`, which hands
  them on as it does its own thread server (ACP sessions, Claude's
  `--mcp-config`, Codex's `-c mcp_servers.*`, every agent `--choose`
  switches to; Pi takes none). A `sheprd-acp` whose `--help` lacks the
  option starts the chat without them.
- Not yet: "Send to agent" for a user's edits waits on phase 6.

The plan as first written:

- The `diagrams` provider takes diagrams two ways:
  - **MCP tools**, from a stdio MCP server Moonframe runs
    (`moonframe mcp diagrams`), passed to the agents it starts:
    `crates/moonframe-acp/src/run.rs` sends `mcpServers: []` today.
    Tools: `diagram_show { id, title, mermaid | graph }`,
    `diagram_patch { id, ops }` (add or remove nodes, edges, groups; set
    labels and tones), `diagram_highlight { id, nodes, edges, note }`,
    `diagram_close { id }`. Short tool descriptions so agents use them
    unprompted when relations matter.
  - **A watched folder**, `.moonframe/diagrams/*.{mmd,dot,json}` in the
    project, for agents Moonframe did not start (a terminal Claude, Codex).
- Shares `app.diagrams`: the open diagrams, each with its source agent,
  revision and highlight, so mods can show them in a pane or a side panel.
- Edits the user makes to an agent's diagram stay local unless they press
  "Send to agent", which sends the new Mermaid as a prompt.

### 6. Chats (done)

As built:

- Every diagram knows the agent run that showed it: offered MCP servers'
  arguments may hold `{run}` and `{agent}`, which moonframe-acp fills in
  per session, and `moonframe mcp diagrams --run` stamps it on each
  diagram, which `app.diagrams` carries as `run`.
- `diagram-card`: a diagram from `app.diagrams` with its title, agent and
  note over `ui.diagram` (`scroll = "focus"`, so the chat scrolls past
  it until a click inside), fitted again with each revision, so a turn
  shows one diagram growing.
- `agent-run` (and the Send feedback dialog through `feedback`) takes
  `diagrams`: the run's own draw as cards, and its `diagram_*` tool rows
  go.
- `tool-group` (and so `agent-chat`) takes `diagrams`: a `diagram_*`
  call's answer names its diagram (`` Showing `plan` ... ``), so each
  draws as one card, open or folded, and those rows leave the list. A
  server the app gave no run stamps its diagrams with its own session and
  every answer ends `[run ID]`, so a chat draws a diagram only while its
  own session last wrote it, never another chat's of the same id; this
  works for any agent given the server.
- `tool-group` lost a `state` no rule styled, which redrew it each frame.
- `agent-chat`'s agents get the server from the `chat` provider with no
  `{run}` (so each stamps its own session) and the agent the chat
  started with as `{agent}`; with an older Sheprd they get it only when
  the user adds `moonframe mcp diagrams` to their own settings.
- Not yet: "Send to agent" of a user's edits.

The plan as first written:

- In `agent-chat` and `tool-group`, a `diagram_show` or `diagram_patch`
  tool call draws as the live diagram instead of a folded row; later
  patches update that one card in place, so a turn shows one diagram
  growing, not ten.
- This is what Sheprd uses once it moves onto Moonframe's chats, with no
  diagram code of its own.

### 7. Finish (done)

As built:

- `moonframe_diagram::export::svg`: a laid-out diagram as SVG, drawn as
  the view draws it (shapes, rounded edges and every head, labels,
  groups, a sequence's lifelines and notes, the highlight), in
  `export::Colors`; `view::export_colors` reads them from the theme, so
  an export matches the app, light or dark. Font families fall back to a
  sans serif any renderer knows. What only the view knows comes through
  `export::Pen`: a node's colors (`Palette::node`) and each line of text's
  width and baseline in the theme's font, so labels wrap, shorten and sit
  as on screen. Boxes and text land on a Retina screen's pixels as GPUI
  puts them, and a group's border has its dashes. The one difference left
  is smoothing: macOS thickens text on screen, and a file doesn't.
- `ui.diagram { export = { format = "png" | "svg", seq } }` writes the
  diagram to the app's share folder (where `app:share` may take it, and
  nowhere a mod names) and sends `{ exported = { path, format } }`, or
  `{ exported = { error, format } }`; PNG is the SVG rasterized at 2x by
  GPUI's SVG renderer. An export waits for a big document's background
  layout (a new document first turns it down), and each file, its own,
  is drawn and written off the UI thread. ⌘C in the view
  copies it as Mermaid: the user's action, as a mod may not write the
  clipboard by itself.
- With `export.to`, the path a save panel (`app:pick`) just answered with, the
  file is written there: the panel's one-time grant (`take_save`) is what
  allows it, not the path. `format = "mermaid"` answers with the text, for a
  control's `copy`. `diagram-board`'s Export menu (`diagram-export`) is made of
  both, so every board has it.
- Only strict `#rgb`/`#rrggbb` fills are taken (`model::is_hex_color`),
  and every SVG attribute is escaped, so text from an agent can't inject
  markup into an exported SVG.
- `examples/diagram`: Document > Export PNG…, Export SVG… (handed to the
  system's share menu) export the diagram on show, the editor's or an
  agent's; a failure shows in the top bar.
- Light and dark: every PR's screenshots show both.
- A parser fix found on the way: a node named before a subgraph and
  listed inside it joins it, as Mermaid has it.

The plan as first written:

- Export PNG and SVG; copy as Mermaid; light and dark checked against
  style.luau.
- Screenshots in each PR (`just screenshot`, `just component-shot diagram`).

### 8. Several diagrams, edited by a user and an agent (done)

As built:

- `diagram-board`: pages as tabs, layers on each, tools, undo and redo, over
  `ui.diagram`. The pages are the parent's data; the user's changes are kept
  beside it, by field with the value each replaced, so either may write
  without undoing the other. Simple's agent is told to use it for every
  diagram.
- An agent's `look` lists the shapes and links of a `ui.diagram` as they are
  now, and what is selected (`view_access/diagram.rs`).
- Labels wrap closer to a box's edges and shrink to 84 % before they are cut,
  the same in the view and in exports (`label.rs`).

### 9. Excalidraw (done, macOS, as a plugin)

For sketches, freehand, pictures and the hand-drawn look, the real editor
rather than an imitation: `diagram-board` stays what an agent uses for a
structured diagram.

As built:

- A plugin, `examples/plugins/excalidraw`: Excalidraw 0.18.1 (pinned, with its
  licenses, 3.8 MB), the `excalidraw` component and a tab. No app carries any
  of it until it is installed. Simple tells its agent of it only then.
- Under it, `ui.web_view` (the `web-view` feature, on in the starter): a page
  any package brings, under a folder app's policy (opaque origin, no network),
  that talks with its mod. Where there is none (Linux, Windows) the component
  draws the same elements on a `diagram-board`.
- The host keeps the drawing (`web_view/store.rs`): 1,000 labelled boxes are
  1.1 MB, past what a mod may hold. The page keeps each element by name, so
  only those that changed are sent, to a thread that saves them.
- A mod lists `elements`; the page writes only the fields that changed in that
  list since the last one (`merge.js`). Excalidraw's own `reconcileElements`
  takes whole elements, which loses one side's change when both touched the
  same shape.
- An agent's `look` reads an outline the page writes, as a board's.
- At most four pages at once, each a process of 100 MB or more: the one out
  of sight longest closes, and comes back from what it kept.
- Measured in a release build with 900 labelled boxes: a drag costs the main
  thread under 0.5 ms each time the outline changes, an agent's edit about
  1.2 ms, an idle drawing no frames. WebKit makes a web view on the main
  thread only: about 125 ms for the app's first, 50 ms for each after it,
  each time a page opens.

Not yet: Windows (its web view has to be placed and hidden by hand, as
`ui.browser`'s), a repository of its own to install the plugin from, importing an `.excalidraw` file into `ui.diagram`, frames and
pictures from an agent. The tldraw SDK is not open source and needs a license
key in production, so only reading its files is worth weighing.

## Rules

CLAUDE.md applies: 1,000-line files, new features in their own modules,
keep-sorted markers, no hard-coded counts, narrow APIs, no AI attribution.
One PR per phase where it can stand alone (1 and 2 may go together).

## Open questions

- Which Mermaid types after flowchart and sequence? Agents here wrote no
  others (2026-11 survey, above), so state, class and ER stay basic and
  gantt, pie, mindmap and the rest wait for a use.
- Is the watched folder per project (`.moonframe/diagrams`) or global?
  Both, as built: agents' diagrams go to one folder for the user (the
  cache), a project's own files sit in the project.
- Should the user's edits to an agent's diagram be sent back automatically?
- Should `ui.diagram` name a provider's diagram (`source =
  "diagrams:<id>"`) so documents past the 10,000-value limit never cross
  into Luau? Decide with phase 5, when the provider exists.
