# Simple: long history, folders, search and examples

Status (2026-12-23): built; not yet tried with a live agent. The look was
picked on mockups: `design/simple-examples/mockups.luau` (I to M, with F, the
launcher, and G, an opened example). This file is the contract between the
parts: change it here first, and tell the orchestrator, before changing what
another part relies on.

## Decisions

| Question | Decision |
| --- | --- |
| The list | A rail on the left (Recent, Favorites, folders, Examples), the chats by date on the right. Recent holds every chat, whatever its folder, shown as a tag. |
| Folders | One level. A chat is in one or none. Deleting a folder keeps its chats. |
| How long chats stay | Forever by default. The user may pick 30, 90 or 365 days, counted from the last message. Favorites and chats in folders stay, unless the user turns that off. |
| Before a limit deletes | It says how many chats would go, and deletes only once the user confirms. |
| What Simple keeps | Its own copy of what was said, so a chat can be read after the agent deleted its session. |
| Search | SQLite full text (FTS5), built in, newest first. No qmd: its fast mode is the same thing, its others download large models. |
| Unread | A chat whose agent finished while the user was not looking at it. Opening it reads it. |
| The badge | The number of the user's own unread chats. With none, a dot while examples are unread. |
| Examples | Ship with the app, run confined as received copies do, and use no agent until the user starts a chat of their own. |

## The chat provider

Every request may carry `id`; the answer is `{ reply = id, action, ok, error? }`
with the fields below. All database work is on the provider's own thread or
another, never the window's.

`app.chat.chats` stays what is loaded: running chats and the newest. The rest
is asked for in pages, as one publish holds only `MAX_ENTRIES` values.

`app.chat.history`: `{ revision, total, unread, folders = { { id, name, count,
unread } }, keep = { days, favorites, filed } }`. `days` is 0 for forever;
`revision` changes whenever a page asked for earlier may be out of date.

A **row** is `{ chat, cwd, title, reply?, folder?, favorite, unread, working,
updated, day, time }`. `updated` is Unix ms. Luau has no clock, so the provider
gives `day`, the heading ("Today", "Yesterday", "November", "2025"), and `time`
("14:20", "Nov 28", "Jan 2025"), in local time.

| Message | Answer |
| --- | --- |
| `{ history = "recent" \| "favorites" \| <folder id>, after?, limit? }` | `rows`, newest first, and `next`, the `after` of the next page |
| `{ search = text, folder?, limit?, seq? }` | `hits`: rows with `before`, `found`, `after` (the words around the match), `seq` as asked, `more` |
| `{ open_past = chat }` | loads it into `app.chat.chats` with what was said, then as `focus` |
| `{ viewing = chat \| false }` | what this window shows: that chat is read, and stays so |
| `{ read = chat \| true, on? }` | reads one (`on = false`: unread again), or all, the examples too |
| `{ move = chat, folder = id \| false }` | |
| `{ about_chat = chat }` | `title`, `named` (the user gave it), `folder?` |
| `{ rename_chat = chat, name }` | `title`, `named`; an empty `name` gives back the agent's title |
| `{ new_folder = name }`, `{ rename_folder = id, name }`, `{ delete_folder = id }` | `folder`, the id |
| `{ keep_chats = { days, favorites, filed }, confirm? }` | without `confirm`, `would_delete`, a count, and nothing is changed; with it, set and done |

`close` deletes a chat's words too, and `favorite` works on any chat.

What the messages leave open, as the provider does it:

- Folder ids and `after` are strings, to pass back as given. `limit` is 50
  unless given, at most 500. `days` is 0, 30, 90 or 365.
- Confirmed, `keep_chats` answers `deleted`, a count. No running chat goes, nor
  one a window shows; nor any while the clock is over 32 days past all it knows,
  until the next look, a day later.
- A chat that loses what kept it (its folder is deleted, it is moved out, it is
  no favorite any more) counts as old from that moment, so it has the whole time
  again. Its `updated` and place in the list stay. `keep_chats` that no longer
  keeps favorites or filed chats doesn't: its count, once confirmed, has them.
- A chat the app runs for itself is in no list, count or search: one in the
  user's folder over the app but outside `[settings] cwd`, such as `user:ideas`.
- A window that closes shows no chat any more; the shell need not say so.
- A hit whose title alone matched has no `before`, `found` and `after`. A search
  replaced by a newer one of the same sender is not answered.
- `open_past` takes `wake`, as `focus` does. A chat that can't go on answers
  `resume` with why, and is `failed` with its words still in `view`.
- With no database, `app.chat.history` has `error`, and its messages fail.
- With a history, favorites are not all loaded, and any number may be marked.

`app.chat.examples`: `{ hidden, unread, list = { { id, title, kind, icon, reply,
unread, following, picture, next = { label, prompt, placeholder }, messages? }
} }`, with `messages` as in `app.chat.copies`, for the one shown last.
`following` is the id of the next one, and `picture` what `example-gallery`
draws. Its window is the mod `received:example-<id>`, there once
`show_example` was sent (also after a relaunch), so none loads at launch. Messages:
`{ show_example = id }` (which reads it), `{ read_examples = true }` (reads them
all, and no chat) and `{ hide_examples = bool }`.

## Components

The launcher's "See 6 examples" sends the shell `"examples"`: Earlier Chats
opens on the Examples.

The shell sends the messages above itself: only it is a starter. Components
send these to the mod that drew them.

| Component | Props | Sends |
| --- | --- | --- |
| `example-gallery` | `examples` (the list) | `{ example = id }`, `{ hide_examples = true }`, `"read-examples"` |
| `example-chat` | `example`, `link` | `{ start_from = prompt }`, `{ example = id }` for the next one |
| `chat-history` | its own state; the rail, list, search, menus | `{ open = row }`, `{ example = id }` and the requests to pass on |

## Who owns what

| Part | Files |
| --- | --- |
| **History** | `crates/moonframe-chat/` but `examples.rs`, `examples/`; its crate's `Cargo.toml`, `Cargo.lock` |
| **List** | `apps/simple/main.luau`, `style.luau`, `chat-history` and the components it is made of, settings, `examples/simple-threads`, `crates/moonframe-core/src/tests/simple*.rs` |
| **Examples** | `apps/simple/examples/`, `example-*.luau`, `simple-chat.luau`, `crates/moonframe-chat/src/examples.rs` and `examples/`, `tests/simple_examples.rs` |

README, `types/` and the skills are changed last, by the orchestrator.
