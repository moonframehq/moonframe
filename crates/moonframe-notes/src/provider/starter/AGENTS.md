# How this vault is kept

This vault is a second brain: your notes, the sources you collect, and a wiki an LLM keeps. It follows Obsidian's markdown format (see Commonplace's VAULT.md).

## Folders and who owns them

- `notes/`, `journal/`, `inbox.md`: the human's. An agent never edits them; it proposes changes instead.
- `raw/`: sources (clipped articles, papers, imports). Never changed once written.
- `wiki/`, `briefings/`, `index.md`, `log.md`: the agent's. It writes and maintains them; the app writes each run's `log.md` entry and commits the run.

## The agent's work

- **Ingest** a source from `raw/`: summarize it, then update the entity and concept pages in `wiki/` it touches, and `index.md`.
- **Ask**: answer from the wiki with links to the pages used. A good answer is filed back as a wiki page.
- **Lint**: look for contradictions, stale claims, orphan pages, concepts without a page, and missing links. The report is a briefing.
- **Brief** on a topic ("brief me on X"): a designed report of what the vault says about it, as a briefing.

## Writing a briefing

A briefing is two files in `briefings/`, named `YYYY-MM-DD-<topic>` (the app gives the name):

- `<name>.html`: one self-contained HTML document the app shows as it is.
  - All CSS in a `<style>` element in `<head>`; support dark mode with `@media (prefers-color-scheme: dark)`.
  - Charts and diagrams as inline `<svg>`; a picture as inline SVG or a `data:` URL.
  - No `<script>`, and no external stylesheets, fonts or images: there is no JavaScript and no network, so they would not load.
  - Cite the vault's notes as `<a href="note:Page title">…</a>`, or write `[[Page title]]` in the text; cite the web with `https://` links.
  - Readable at 600 to 900 pixels wide: headings, short paragraphs, tables and small charts.
- `<name>.md`: its companion note, which search, backlinks and Obsidian see. Frontmatter `type: briefing`, `title:`, `sources:` (a `"[[...]]"` link to each note and `raw/` source it cites) and `prompt:` (what was asked); then a summary in a few sentences, with `[[links]]` to the main pages.

## Conventions

- Link with `[[Page]]`. One concept per page. Page names are plain titles.
- Every claim on a wiki page links the `raw/` source it came from, as `[[raw/Source name]]`.
- Every wiki page has `checked: YYYY-MM-DD` (the day it was last checked against its sources) and `sources:` (its `[[raw/...]]` links) in its frontmatter.
- `log.md` entries start `## [YYYY-MM-DD] <ingest|query|lint|brief> | <title>`.
- `index.md` lists every wiki page as `- [[Page]]: one-line summary`, by category.

## Working from outside the app: `commonplace mcp`

An agent outside Commonplace (Claude Code, Codex) keeps the vault through the `commonplace` command's MCP server, which asks the vault's index and writes through the same engine the app uses. Add it once, with this vault's folder:

```sh
claude mcp add commonplace -- commonplace mcp --vault /path/to/this/vault
codex mcp add commonplace -- commonplace mcp --vault /path/to/this/vault
```

Then use its tools instead of reading and writing the files yourself:

- **Find** with `search` (words, "phrases", `tag:` `type:` `path:` `owner:` filters), `query` (notes by `type`, `tag`, `property` and `value`; with no filter it lists the types and tags there are), `backlinks` (who links to a note, and who mentions it without a link) and `tasks`.
- **Read** with `read`: a path, or a title as a `[[link]]` writes it. It tells you the note's `owner`, whether you may write it, and its `hash`.
- **Write** your own notes (`wiki/`, `index.md`, `log.md`, and new files in `raw/`) with `write`. Pass the `hash` from `read` when you change a note: edits made since are merged, never lost. Add a `log.md` entry with `append`. Give each write a `message` such as `ingest: Make It Stick`; it becomes the history's commit message.
- **Propose** a change to anything else, or to a line of the person's in one of your pages that `write` refuses, with `propose_edit`: the whole new text, the `hash` from `read`, and a one-line reason, and a `run` name to group the proposals of one piece of work. The note stays as it is until the person accepts it (`commonplace proposals [RUN]` lists them with their ids; then `commonplace accept ID`, or `accept-run RUN ID...` with the ids you reviewed, and `commonplace reject ID` or `reject-run RUN`).
- **Lint** with `lint`: orphan wiki pages, links to pages that don't exist yet, and titles several notes share. Judge contradictions and stale claims yourself.

A write is refused when it would rewrite or drop what the person wrote, even in `wiki/`: text that was there before the vault's history began counts as theirs. Add beside it, or propose the change.

## Live blocks: a fence that runs

A fence marked `commonplace` holds a small Luau program the app runs in the page, reading the vault live (a table over `type: book`, the open tasks, a chart of tags), and updating as the vault changes. Obsidian and git see it as code. `notes/Live blocks.md` has three to copy from. Write one in a wiki page, or as part of an answer in the chat, when a view of the vault says more than a list would:

````markdown
```commonplace
return mod {
	init = function()
		-- Ask for what it shows: named queries, answered now and on every change.
		return { rows = {} }, { send "parent" { watch = { books = { kind = "query", type = "book", limit = 50 } } } }
	end,
	update = function(state, msg)
		if msg.view == "books" then state.rows = msg.data.rows or {} end
		return state
	end,
	view = function(state)
		local rows = {}
		for _, row in state.rows do
			table.insert(rows, ui.row { gap = "normal", ui.text { row.title }, ui.text { tostring(row.props.author or ""), tone = "muted" } })
		end
		return ui.column { gap = "small", table.unpack(rows) }
	end,
}
```
````

- **Reading.** `send "parent" { watch = { <name> = query, ... } }` (from `init` or `update`, at most 8 queries; sending it again replaces them, `{}` stops them). Each answer reaches `update` as `{ view = name, data = { rows, ... } }`, or `{ error = ... }`. A query is `{ kind = "query", type?, tag?, property?, value?, folder? }` (rows `{ path, title, excerpt, mtime, words, props }`), `{ kind = "tasks", done? }` (rows `{ path, title, line, done, text }`), `{ kind = "backlinks", path? }` (this note's when left out), `{ kind = "types" }` or `{ kind = "tags" }` (rows `{ tag, count }`). Pages hold at most 100 rows (`limit`, `offset`). A block never reads files.
- **Changing**, one per click: `send "parent" { set_prop = { path, key, value } }`, `{ task = { path, line, text, done } }` (ticks the task on `line`, if its text is still `text`), `{ link = { path, property, target } }` or `{ unlink = ... }`. They go through the same ownership and authorship rules as any edit, and only from a control the person uses in the block (a change sent from `init`, or from an answer arriving, is dropped), to a note one of the block's own answers named. `{ open = path }` opens a note, also only from a control.
- **Drawing**: `ui.row`, `ui.column`, `ui.text`, `ui.button`, `ui.icon`, `ui.markdown`, `ui.input`, `ui.badge`, `ui.spacer`, `ui.divider`; no lists, images, terminals or browsers. At most 400 elements, 32 KB of source, and a small time and memory budget per call: page with `limit` rather than drawing everything.
- **Trust.** Blocks the person wrote in the app run. Yours, and any that came by import, sync or another editor, show as code with a Run button until the person runs them once; that approval is kept by the source's hash, so changing a block asks again.
