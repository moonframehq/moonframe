# Documents for Simple

Turn on **Documents** in Simple’s **Plugins…** menu, then choose **Documents**
in the activity bar. The plugin is bundled and off by default. It uses the
same native Markdown library and writing controls as [Folio](../../../apps/folio).
The starter build includes the `documents` feature.

## Write and organize

- Choose **New document** and type a heading after the initial `# `. The first
  nonempty line becomes the title. The filename stays the same as you edit.
- Search titles and excerpts within **All**, **Favorites** or **Trash**.
  Escape clears the search. Click a document to open it.
- Use the star to toggle a favorite or the bin to move the open file to Trash.
  Trashed files open read-only. Choose **Restore** to put one back or **Delete
  forever**, then **Delete**, to remove it permanently.
- Toggle the library to give the page more room. In a narrow window this
  button returns to the list. Click the length in the footer to cycle through
  words, characters, sentences and reading time.

The toolbar provides these controls. The shortcuts apply while writing.

| Action | macOS | Linux and Windows |
| --- | --- | --- |
| Cycle sentence focus, paragraph focus and off | ⌘D | Ctrl+D |
| Turn focus off | Esc | Esc |
| Keep the current line centered | ⌘T | Ctrl+T |
| Preview Markdown | ⌘R | Ctrl+R |
| Switch fonts | ⇧⌘F | Ctrl+Shift+F |

Use **Write** in the preview to return to the editor.

## Files and recovery

Simple starts with an empty folder at
`$XDG_DATA_HOME/moonframe/simple/documents` (by default
`~/.local/share/moonframe/simple/documents`). Folio keeps its own folder
under `moonframe/folio`. Copy Markdown files into Simple’s folder to import
them. Use a flat folder and filenames such as `Trip notes.md`. The provider
lists the newest 500 documents including Trash, opens up to 256 KiB per file,
and checks the list for external changes every 30 seconds. Reopen a document
to reload changes made elsewhere.

The provider journals each edit under `.journals` and writes the Markdown file
after 600 ms of quiet or when switching documents. After a crash, open
Documents again to replay pending edits. If the file changed meanwhile, look
for a separate `(recovered)` copy. Favorites live in `.favorites` and trashed
files in `.trash`.

## Access and development

The guarded activity starts `provider:library` on demand with
`{ watch = true }`. The [provider manifest](providers/library/provider.toml)
limits both `readers` and `writers` to `documents` and `documents#shown`.
Private snapshots arrive as `{ library = ... }` in the requesting window.
Generated windows see only availability in `app.library`. Document contents
and search terms stay out of saved mod state. Folio omits both lists and
continues to use the shared snapshot.

For local development from the repository root, use a build with the updated
native provider.

```sh
moonframe --profile simple mod link examples/plugins/documents
moonframe --profile simple
moonframe --profile simple mod remove documents
```
