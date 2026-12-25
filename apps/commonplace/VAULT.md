# The Commonplace vault format

This is the contract between your files, the notes engine
(`crates/moonframe-notes`), the app, and any agent that edits the vault.
It is Obsidian's format. Whatever Obsidian reads, we read; whatever we
write, Obsidian reads.

The rationale behind it is in `plans/commonplace.md`.

## 1. The files are the truth

- A vault is a folder of UTF-8 markdown files (`.md`) and their
  attachments.
- Everything the app derives (the index, search, the link graph) lives in
  the cache folder (`~/.cache/commonplace/<hash of the vault's path>/`),
  outside the vault and whatever syncs it, and can be deleted at any time.
- `.commonplace/` in the vault holds only the write journal, the trash,
  the edits agents proposed (`proposals/`, see section 3), and the wiki's
  runs (`wiki/runs.json`, see section 9) with a running run's drafts
  (`runs/<run>/drafts/`, transient: turned into proposals when the run
  ends, and deleted) and the lock its app holds (`wiki/run.lock`).
- `.git/` in the vault is the notes' history: every save is a commit, so
  each past version of each note stays in it, including text later edited
  out or a note sent to the trash. It is never pruned, and it syncs
  wherever the vault does. To remove text for good, quit the app and
  delete `.git/`. The history then starts over from the files as they are
  on the next launch. Files under `attachments/` and `raw/assets/` are
  never in it.
- The engine only ever reads files into the index. It never edits the
  index directly: every change is a file write, which is then indexed
  again.
- App state (folded blocks, open tabs, scroll position) is never written
  into notes.

## 2. Layout

```
AGENTS.md      how the LLM keeps the wiki (the schema); the human edits it
index.md       catalog of wiki pages, kept by the LLM
log.md         append-only record of agent runs, kept by the LLM
inbox.md       the append-and-review note: newest at the top
journal/       daily notes, journal/YYYY-MM-DD.md
notes/         your own notes
raw/           sources: clipped, imported, never rewritten
raw/assets/    images and PDFs the sources and notes use
wiki/          pages the LLM writes
briefings/     HTML reports the LLM writes, each with a .md companion
.commonplace/  the write journal and the trash; gitignored
.git/          every saved version of every note (see section 1)
```

- Only `.commonplace/` is required. An imported or existing vault with
  other folders works: each folder is treated as `notes/` unless settings
  map it.
- `.obsidian/` is left alone.
- The vault may be anywhere: File > Choose Vault Folder… picks it, for every
  app that shows these notes, from its next launch in one already open. An
  empty folder gets the layout above; one with files is opened as it is. A
  chosen folder that is not there is waited for: the app never opens or makes
  another vault in its place.

## 3. Ownership

| Path | Owner | What an agent may do |
| --- | --- | --- |
| `wiki/`, `briefings/`, `index.md`, `log.md` | llm | write |
| `raw/` | source | add new files on ingest; never change an existing one |
| everything else | human | propose a change; the human accepts or rejects it |

A frontmatter key `owner: human | llm` overrides the folder for that one
note.

A proposed change is kept as one JSON file per change in
`.commonplace/proposals/`, and the note is left alone until the human
decides:

- `proposals/<id>.json` for a change on its own, or
  `proposals/<run>/<id>.json` when an agent run made it, so a run's
  changes (an ingest touching several notes, say) are reviewed together.
- Each file holds the note's path, the text the change started from (none
  for a new note), the whole text proposed, why, who proposed it, and the
  run.
- Accepting a change, or a whole run, writes the proposed text as the
  human's edit, merged with what changed in the note since. Rejecting
  deletes the file. Nothing else in the vault reads them.

## 4. A note

- Its file name, minus `.md`, is its **title**. A `title:` in the
  frontmatter is shown instead, but links still resolve by file name and
  aliases, as in Obsidian.
- **Frontmatter** is optional YAML between `---` lines at the very top.
  Known keys:

  | Key | Meaning |
  | --- | --- |
  | `id` | a ULID, written when the app creates the note; never changes on a rename |
  | `aliases` | other titles that resolve to it |
  | `tags` | list or string, without `#` |
  | `type` | a free word (`concept`, `person`, `book`), our "supertag" |
  | `created`, `updated` | ISO dates |
  | `source` | a link or URL the note came from |
  | `owner` | see section 3 |
  | `checked` | on a wiki page, the ISO date it was last checked against its sources |
  | `sources` | on a wiki page, the `"[[raw/...]]"` sources its claims come from |

  Any other key is a property, kept as written. Values are YAML scalars,
  lists, or `"[[links]]"`.

## 5. Inline syntax

| Syntax | Meaning |
| --- | --- |
| `[[Title]]` | link to a note |
| `[[Title\|text]]` | link shown as `text` |
| `[[Title#Heading]]` | link to a heading |
| `[[Title#^ab12cd]]` | link to a block |
| `[[#Heading]]` | link within the same note |
| `![[Title]]`, `![[Title#Heading]]`, `![[Title#^id]]` | embed (transclusion) |
| `![[raw/assets/x.png]]`, `![alt](raw/assets/x.png)` | image |
| `[text](https://…)`, `[text](Other%20note.md)` | markdown links, both resolved |
| `#tag`, `#tag/nested` | tag: letters, digits, `_` `-` `/`, at least one non-digit |
| ` ^ab12cd` at the end of a block | block anchor: 1–32 of `a-z 0-9 -` |
| `- [ ] task`, `- [x] done` | tasks |
| `> [!note] Title` | callout |
| `%% comment %%` | hidden comment |

Links, tags and anchors inside code spans, code blocks and comments
don't count. In frontmatter, `[[links]]` in property values count (as in
Obsidian) and tags come only from the `tags` key.

## 6. Resolving a link

`[[Target]]` resolves in this order, case-insensitively:

1. a path relative to the vault root (with or without `.md`)
2. a path relative to the linking note's folder (`../wiki/Target.md`),
   the way markdown links are usually written
3. a file name
4. an alias, only when no file name matches

`Target#Heading` and `Target#^block` lead to Target; `#Heading` stays in
the linking note.

When several notes match, the one closest to the linking note's folder
wins, then the shortest path. The engine reports the ambiguity, and the
app offers to rewrite the link as a path. An unresolved link is a
**dangling link**, listed as a page that doesn't exist yet, as in
Obsidian.

## 7. Blocks and the outliner

- A block is a paragraph, a list item (with its children), a heading's
  line, a quote or a fence.
- Outline mode (the journal, the inbox, any list) edits list items as an
  outline: indent, outdent, move, zoom, fold. The file stays a plain
  markdown list: two-space or tab indentation, as it was written.
- A block gets a `^id` anchor only when something links to it. The app
  adds the anchor at the moment the link is made.
- Folding is app state and is never written into the file.

## 8. Daily notes and the inbox

- `journal/YYYY-MM-DD.md`. An Obsidian `.obsidian/daily-notes.json`
  folder or format is honoured on import.
- `inbox.md` holds a list of captures, newest first.
  - Review moves an item to the top (keep), into a note (make note), into
    a task, or leaves it (let it sink).
  - Each item is a list block, so it can be linked like any other.

## 9. The agent's files

- **`log.md`**: each entry starts `## [YYYY-MM-DD] <op> | <title>`. `op` is
  one of `ingest`, `query`, `lint`, `brief`, `review`. A short body follows: the
  pages touched, and the commit. The app writes each run's entry itself,
  pages as code spans so the log does not count as linking them:

  ```
  ## [2026-12-21] ingest | Rollei history

  - Created `wiki/Rollei.md`
  - Updated `index.md`
  - Proposed changes to `notes/Cameras.md`
  - Commit `ingest: Rollei history`
  ```
- **`index.md`**: one section per category. Each entry is
  `- [[Page]]: one-line summary`.
- **`AGENTS.md`**: the schema. A template is written into a new vault, and
  you and the agent refine it together.
- **Commits**: each run is one git commit when the vault is a git
  repository, with the message `<op>: <title>`, authored by the assistant.
  Accepting its proposals is one commit of the person's for each.
  Rejecting or undoing it puts its pages back in one commit credited to
  the assistant, since the text it restores is the assistant's own, and
  any proposals it had applied in one commit of the person's.
- **Proposals**: what a run would change outside `wiki/` and `index.md`,
  or in a page there marked `owner: human` or holding text a person wrote,
  waits as a proposal of the run (section 3) until the person accepts or
  rejects the run. While it goes, the agent drafts such changes under
  `.commonplace/runs/<run>/drafts/`; they become proposals as the run
  ends, and a run cut short drops them. A page there the agent deletes
  and may not is put back, and the run says so. While a run goes, a
  save of its pages waits until it ends, and notes are not renamed, in
  every app with the vault open: they see the run by its lock, and one
  whose app quit is salvaged by another still open. A proposal that cannot be
  applied (a page of its name made since) leaves the run waiting, to
  accept again.
- **Briefings**: a designed report the agent writes, on demand ("brief
  me on X", a `brief` run) or as a lint run's report, in two files that
  are one run's like any other pages:
  - `briefings/YYYY-MM-DD-<topic>.html`: one self-contained document,
    CSS inline, charts as inline SVG, no scripts and no remote stylesheets,
    fonts or images (none would load: the app shows it with no JavaScript
    and no network). It cites notes as `note:Title` links or `[[Title]]`
    in its text, which open the note.
  - `briefings/YYYY-MM-DD-<topic>.md`, its companion: `type: briefing`,
    `title`, `sources` (the `"[[...]]"` notes it cites), `prompt` (what
    was asked), then a summary. Search, backlinks and Obsidian see the
    briefing through it; the index adds the HTML's plain text to the
    companion's, so a search for a word of the briefing finds it.
  A run that leaves an HTML without its companion, or a companion not
  `type: briefing`, says so in its review.
- **Provenance**: every claim on a wiki page links the `raw/` source it
  came from, as a path wikilink (`[[raw/Source]]`), and the page carries
  `checked:` and `sources:`. Lint lists wiki pages with no `raw/` link,
  and those whose `checked:` is missing or more than 90 days old.

## 10. Writes

- Every write goes to the journal (`.commonplace/journal/`), then to a
  temporary file, then an atomic rename.
- A write carries the hash of the text it started from. If the file
  changed on disk since then, there are two cases:
  - the changes don't overlap: merge them
  - they do: keep both, the other version as `Title (conflict YYYY-MM-DD
    HHMM).md`, and show the conflict
- Each editor's write carries its own starting text, so two views of one
  note (two layouts, two windows) merge with each other as with any other
  editor.
- An edit is written once typing stops, and at once when the app quits. A
  write that fails is kept and tried again, and the page says it was not
  saved until it is.
- A rename rewrites every link to the note in one journaled batch, which
  is one undo step. A note moved to another folder takes its own relative
  links with it, and a note edited while the rename runs keeps its edit.
