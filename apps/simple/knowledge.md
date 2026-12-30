# Linked notes in a Simple window

Mount `knowledge-base` in a window. Keep its parent and `id` stable to reopen the notebook. An id alone starts an empty vault named Notebook. Optional `title` names the first vault and `notes` seeds it once. Changing the seed leaves a saved notebook alone.

```luau
local knowledge = use "knowledge-base"

return mod {
    view = function()
        return knowledge {
            id = "field",
            title = "Field notes",
            notes = {
                { title = "Walk", body = "Look for [[Swifts]] by the bridge. #birds\n\n- [ ] Pack binoculars" },
                { title = "Swifts", body = "Watch the skyline before sunset. #birds" },
            },
        }
    end,
}
```

## Working with notes

- Open the vault name to switch vaults or add one. Use **Library** to show the list in a narrow window. The pencil in the library creates a note. The pencil beside a note title renames it.
- Write Markdown directly. Valid edits save as you type. **Preview** renders the current text. Follow `[[Swifts]]` or `[[Swifts|the flock]]` in the preview or the Links row. A missing target opens a prefilled creation form. Renaming updates references in the same vault and keeps link labels. Deleting a note requires confirmation and leaves incoming links available for recreation.
- Add `#tags` or `#nested/tags` in the body. **Views** lists tags, saved searches and built-in filters. Search combines terms, literal title or body substrings and exact tags. Try `#birds bridge is:open`. Use the bookmark to save a search. Its results track subsequent edits. The other filters are `is:journal`, `is:starred`, `is:missing` and `is:unlinked`.
- **Today** uses the local date from `app.clock`. It opens one journal note per vault per day, initially titled YYYY-MM-DD. A matching ordinary note becomes that day's journal. Renaming a journal entry preserves its date.
- **Briefing** computes open tasks, missing notes, most referenced notes and recent edits from the active vault. Click a task's square to mark its Markdown checkbox complete, or its title to open the source note.

## Storage and limits

The component uses Simple's local workspace state. It keeps notes, saved views and navigation in its own guarded instance. It sends no requests or content to the parent, providers or agents. Unbookmarked searches and the derived index stay in memory. Preview leaves external URLs inert and disables image loading. Visible text can still be read through the window. This storage has no separate encryption or file sync. Use the [Commonplace plugin](../../examples/plugins/commonplace/README.md) for a private file-backed vault.

A notebook holds up to 8 vaults, 400 notes and 512 KiB of Markdown across those vaults. Each body can use 32 KiB. An over-limit edit stays unsaved until shortened or reverted. The last accepted text survives reopening. Each vault can save 16 queries of up to 256 bytes.

Titles are unique within a vault after trimming and ASCII case folding. Use 1–120 bytes without square brackets, pipes, backticks or control characters. Tags can use up to 64 bytes after the hash. Search and links use ASCII case folding. The index recognizes title links, optional aliases, inline tags and unordered Markdown tasks. It skips simple backtick spans and fenced code blocks. It does not interpret YAML, embeds, heading references or paths as a file vault would.
