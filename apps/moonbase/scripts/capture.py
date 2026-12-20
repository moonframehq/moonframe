"""Capture Moonbase's actual GPUI frame against a self-contained demo vault.

The vault, index cache, and app state all live in a temporary directory, so
your real vault is never read or touched. Build with `--features capture`
before running.
"""

import argparse
from datetime import date, timedelta
import os
from pathlib import Path
import subprocess
import tempfile

VIEWS = ("library", "journal", "workspace", "chat", "dark")


def patch(source: str, old: str, new: str) -> str:
    if source.count(old) != 1:
        raise RuntimeError(f"Update the capture harness: {old!r} not found once")
    return source.replace(old, new, 1)


def write_file(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def build_demo_vault(vault: Path) -> None:
    today = date.today()
    d0 = today.isoformat()
    d1 = (today - timedelta(days=1)).isoformat()
    d2 = (today - timedelta(days=2)).isoformat()

    write_file(
        vault / "AGENTS.md",
        """# Vault schema

- `raw/` holds clipped and imported sources. Never edit existing files there.
- `wiki/` holds LLM-maintained synthesis pages. Update `index.md` and append a line to `log.md` on each run.
- `notes/`, `journal/`, and `inbox.md` are human-owned: propose changes instead of overwriting them.
""",
    )

    write_file(
        vault / "inbox.md",
        """- read: [[Make It Stick]] ch. 4 on interleaving and varied practice
- watch: Karpathy on LLM knowledge bases and wiki linting
- Compare SQLite FTS5 BM25 weights against sqlite-vec hybrid ranking
- Ask whether [[Spaced repetition]] intervals work differently for design heuristics
- listen: Andy Matuschak on [[Evergreen notes]] and mnemonic mediums
- Check JSON Canvas spec for future spatial views
""",
    )

    write_file(
        vault / "index.md",
        """# Wiki Index

## Learning & Memory
- [[Memory systems]]: how spaced repetition, retrieval practice, and evergreen notes reinforce one another.
- [[Retrieval practice]]: active recall mechanisms and why testing beats re-reading.

## Knowledge Systems
- [[Personal knowledge graphs]]: local-first markdown vaults paired with derived SQLite indexes.
""",
    )

    write_file(
        vault / "log.md",
        f"""# Vault Log

## [{d2}] query | How spaced repetition connects to evergreen notes
Synthesized links between [[Spaced repetition]], [[Evergreen notes]], and [[Memory systems]].

## [{d1}] lint | Weekly vault health check
Found dangling links to [[Interleaving]] and [[Desirable difficulty]]; flagged an unlinked wiki draft.

## [{d0}] ingest | Karpathy — LLM Knowledge Bases
Summarized `raw/Karpathy — LLM Knowledge Bases.md` into [[Personal knowledge graphs]] and updated `index.md`.
""",
    )

    write_file(
        vault / f"journal/{d0}.md",
        f"""---
created: {d0}
---
- Reviewed [[Spaced repetition]] notes before morning reading
  - Want to fold [[Forgetting curve]] examples into [[Memory systems]]
  - Compare FSRS stability curve with simple expanding intervals
- [x] Import reading highlights from [[Make It Stick]]
- [ ] Run weekly wiki lint over `raw/` sources
- Met with Alex about [[Local-first software]] sync conflicts
  - Three-way merge handles non-overlapping edits cleanly
  - Keep conflict copies explicit rather than silently picking a winner
""",
    )

    write_file(
        vault / f"journal/{d1}.md",
        f"""---
created: {d1}
---
- Skimmed [[LLM knowledge bases]] and wired up `log.md` entries
  - Keeping the index derived from plain markdown avoids two-way sync drift
- [x] Reorganize `#learning` notes under atomic concepts
- Finished chapter 3 of [[Make It Stick]] — retrieval beats re-reading
""",
    )

    write_file(
        vault / f"journal/{d2}.md",
        f"""---
created: {d2}
---
- Started migrating evergreen concepts from [[Zettelkasten]] experiments
- [x] Audit broken wikilinks across `wiki/`
""",
    )

    write_file(
        vault / "notes/Spaced repetition.md",
        f"""---
type: concept
tags:
  - learning
  - memory
aliases:
  - SRS
created: {d2}
---
Reviewing an idea right before you forget it multiplies retention with far less total study time. The scheduling curve tracks the [[Forgetting curve]] instead of fixed calendar intervals.

## Why it pairs with a vault

Flashcards work well for isolated facts, while [[Evergreen notes]] hold dense, evolving concepts. Linking both turns a vault into a mnemonic medium rather than a write-only archive:

- Keep each note atomic so a single prompt tests one clear distinction.
- Revisit notes through [[Retrieval practice]] instead of passive re-reading.
- File good agent answers back into [[Memory systems]] so insights compound.

## Takeaways from [[Make It Stick]]

> Retrieval practice that requires effort produces stronger memory traces than fluent review.

Pair spaced schedules with [[Interleaving]] across related topics so recall transfers to unfamiliar problems.
""",
    )

    write_file(
        vault / "notes/Evergreen notes.md",
        f"""---
type: concept
tags:
  - pkm
  - writing
created: {d2}
---
Evergreen notes should be atomic, concept-oriented, and densely linked across contexts.

Unlike daily scratchpads in `journal/`, an evergreen note accumulates understanding over months. Combining evergreen synthesis with [[Spaced repetition]] keeps key ideas active without manual bookkeeping.

See also [[Zettelkasten]] and [[Personal knowledge graphs]].
""",
    )

    write_file(
        vault / "notes/Forgetting curve.md",
        f"""---
type: concept
tags:
  - memory
  - learning
created: {d2}
---
Ebbinghaus showed that recall decays exponentially after first exposure unless interrupted by active retrieval.

Each successful recall flattens the decay slope, which is the empirical basis behind [[Spaced repetition]] schedules and [[Retrieval practice]].
""",
    )

    write_file(
        vault / "notes/Make It Stick.md",
        f"""---
type: book
tags:
  - reading
  - learning
created: {d1}
---
Brown, Roediger, and McDaniel on the science of durable learning.

- Fluency during re-reading creates an illusion of mastery.
- [[Spaced repetition]] and [[Desirable difficulty]] feel slower in the moment but yield durable recall.
- Spaced repetition works best when paired with self-testing and generation.
""",
    )

    write_file(
        vault / "notes/LLM knowledge bases.md",
        f"""---
type: architecture
tags:
  - pkm
  - systems
created: {d1}
---
A plain-markdown vault divided into immutable `raw/` sources, human `notes/`, and an LLM-maintained `wiki/` with `index.md` and `log.md`.

Human judgment goes to curating sources and asking sharp questions; the agent handles cross-referencing, summaries, and health checks in [[Personal knowledge graphs]].
""",
    )

    write_file(
        vault / "notes/Local-first software.md",
        f"""---
type: concept
tags:
  - systems
created: {d0}
---
Plain local files stay readable forever, work offline, and compose with git, grep, and Obsidian.

Derived indexes belong in a throwaway cache folder so sync tools never fight over SQLite state. Pairs naturally with [[Personal knowledge graphs]].
""",
    )

    write_file(
        vault / "notes/Zettelkasten.md",
        f"""---
type: concept
tags:
  - pkm
  - writing
created: {d2}
---
Slip-box note taking built around small linked cards rather than rigid folder hierarchies.

Modern [[Evergreen notes]] inherit the link-first structure while adding fast full-text search and backlinks.
""",
    )

    write_file(
        vault / "wiki/Memory systems.md",
        f"""---
type: synthesis
owner: llm
tags:
  - learning
  - memory
updated: {d0}
---
A synthesis of how personal notes and active recall work together across the vault.

## Core loop

1. Capture raw fragments in `inbox.md` without worrying about structure.
2. Distill durable ideas into [[Evergreen notes]] and link them to [[Spaced repetition]].
3. Strengthen recall through [[Retrieval practice]] and [[Interleaving]].

## Open questions

- How should spaced repetition prompts adapt as a note is refactored?
- Where does [[Desirable difficulty]] help vs. slow down creative synthesis?
""",
    )

    write_file(
        vault / "wiki/Retrieval practice.md",
        f"""---
type: synthesis
owner: llm
tags:
  - learning
  - memory
updated: {d1}
---
Actively pulling information from memory strengthens retrieval pathways far more than re-reading highlights.

Grounded in [[Make It Stick]] and the [[Forgetting curve]]; feeds directly into [[Memory systems]].
""",
    )

    write_file(
        vault / "wiki/Personal knowledge graphs.md",
        f"""---
type: synthesis
owner: llm
tags:
  - pkm
  - systems
updated: {d0}
---
Local markdown files act as the single source of truth while a derived SQLite FTS5 index serves backlinks, tags, and search in milliseconds.

Draws on [[Local-first software]], [[LLM knowledge bases]], and [[Evergreen notes]].
""",
    )

    write_file(
        vault / "wiki/Anki scheduling.md",
        f"""---
type: reference
owner: llm
tags:
  - memory
updated: {d2}
---
Notes comparing SM-2 ease factors with FSRS memory stability and retrievability curves.
""",
    )

    write_file(
        vault / "raw/Karpathy — LLM Knowledge Bases.md",
        f"""---
type: source
source: https://gist.github.com/karpathy/442a6bf555914893e9891c11519de94f
created: {d0}
---
Three layers: immutable `raw/` sources, an LLM-maintained `wiki/`, and a shared schema (`AGENTS.md`) with `index.md` and `log.md`.

Bookkeeping is why humans abandon wikis; letting an agent maintain cross-links turns curation into a compounding loop.
""",
    )

    write_file(
        vault / "raw/Matuschak — Evergreen notes should be densely linked.md",
        f"""---
type: source
source: https://notes.andymatuschak.org
created: {d1}
---
Dense associative links surface unexpected relationships across domains and resist premature folder taxonomies.
""",
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("view", choices=VIEWS, default="library", nargs="?")
    parser.add_argument("--appearance", choices=("light", "dark"), help="default: light (or dark for the dark view)")
    args = parser.parse_args()

    repo = Path(__file__).resolve().parent.parent
    binary = repo.parent.parent / "target/debug/moonbase"
    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)

    appearance = args.appearance or ("dark" if args.view == "dark" else "light")
    layout = "library"
    chat_open = "false"
    if args.view == "journal":
        layout = "journal"
    elif args.view == "workspace":
        layout = "workspace"
    elif args.view == "chat":
        layout = "workspace"
        chat_open = "true"

    with tempfile.TemporaryDirectory(prefix="moonbase-capture-") as directory:
        root = Path(directory)
        vault = root / "Moonbase"
        build_demo_vault(vault)

        overlay = root / "overlay"
        overlay.mkdir()

        # Point the notes provider at the temporary demo vault.
        write_file(
            overlay / "providers/notes/provider.toml",
            f'''interval = 0.25
kind     = "native"
start    = "always"

[settings]
vault   = "{vault}"
writers = ["journal", "library", "shell", "workspace"]
''',
        )

        # Configure initial layout, chat sidebar, and appearance.
        main_src = (repo / "crates/moonbase-app/app/main.luau").read_text(encoding="utf-8")
        if args.view == "chat":
            main_src = patch(main_src, "size = { width = 1320, height = 820 }", "size = { width = 1520, height = 820 }")
        main_src = patch(
            main_src,
            'return { layout = "library", chat = false }',
            f'return {{ layout = "{layout}", chat = {chat_open} }}, {{ {{ to = "app:appearance", msg = "{appearance}" }} }}',
        )
        write_file(overlay / "main.luau", main_src)

        # Open a rich hero note in Library (and notify chat so it shows "Sees ...").
        if layout == "library":
            lib_src = (repo / "crates/moonbase-app/app/mods/library/main.luau").read_text(encoding="utf-8")
            lib_src = patch(
                lib_src,
                'local state: State = previous or { section = "notes", query = "", tab = "links", offset = 0, views = {} }',
                'local state: State = previous or { section = "notes", query = "", open = "notes/Spaced repetition.md", tab = "links", offset = 0, views = {} }',
            )
            lib_src = patch(
                lib_src,
                "return state, watches(state, true)",
                'local sends = watches(state, true); table.insert(sends, { to = "topic:moonbase/open", msg = { path = "notes/Spaced repetition.md" } }); return state, sends',
            )
            write_file(overlay / "mods/library/main.luau", lib_src)

        # Open multiple tabs in Workspace so tabs, editor, tree, and wiki panel all show.
        if layout == "workspace":
            ws_src = (repo / "crates/moonbase-app/app/mods/workspace/main.luau").read_text(encoding="utf-8")
            ws_src = patch(
                ws_src,
                'local state: State = previous or { query = "", tabs = {}, folded = {}, pages = 1, offset = 0, views = {} }',
                'local state: State = previous or { query = "", tabs = { "notes/Spaced repetition.md", "wiki/Memory systems.md", "notes/Evergreen notes.md" }, open = "wiki/Memory systems.md", folded = {}, pages = 1, offset = 0, views = {} }',
            )
            ws_src = patch(
                ws_src,
                "return state, watches(state, true)",
                'local sends = watches(state, true); table.insert(sends, { to = "topic:moonbase/open", msg = { path = "wiki/Memory systems.md" } }); return state, sends',
            )
            write_file(overlay / "mods/workspace/main.luau", ws_src)

        env = dict(
            os.environ,
            XDG_CONFIG_HOME=str(root / "config"),
            XDG_STATE_HOME=str(root / "state"),
            XDG_CACHE_HOME=str(root / "cache"),
            XDG_DATA_HOME=str(root / "data"),
            MOONFRAME_CAPTURE=str(output),
        )
        env.setdefault("MOONFRAME_CAPTURE_DELAY", "3000")

        subprocess.run([str(binary), "--user", str(overlay)], env=env, check=True, timeout=90)

    if not output.is_file():
        raise RuntimeError("No capture produced; build with --features capture")
    print(f"GPUI capture: {output}")


if __name__ == "__main__":
    main()
