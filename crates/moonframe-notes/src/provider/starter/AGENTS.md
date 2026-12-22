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
