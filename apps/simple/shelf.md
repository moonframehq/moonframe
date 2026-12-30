# Desktop shelf

Use `desktop-shelf` in a growing Simple window. [Field desk](templates/shelf.luau)
is a standalone starter. All its destinations work inside a confined received
window with no desktop provider.

```luau
local shelf = use "desktop-shelf"

return mod {
    view = function()
        return shelf {
            id = "desk", title = "Field desk",
            items = {
                { id = "walk", kind = "note", label = "Dawn sound walk",
                  origin = "Notebook", text = "Meet at the south pier." },
                { id = "pier", kind = "audio", label = "Pier.wav",
                  representations = { "audio/wav" }, revision = "r3" },
            },
        }
    end,
}
```

## Hand off a card

- Choose **Collect**, then **Board** for any active card or **Reading list**
  for a note, text, link or document. **Make task** sends a reference to
  **Tasks**. The destination opens with that card selected. Mark a task
  complete, mark an article read, return with **View source** or use
  **Clear here** to unlink only that destination.
- Star a receiver to prefer it for that action, kind and representation.
  The next matching card has a direct button naming the receiver. Use the
  adjacent menu to change it or choose **Ask each time**. Setting a
  preference never sends anything.
- **Pin** sorts a card to the top. **Revoke** keeps a disabled card and
  withdraws its local handoffs. **Remove** clears the reference and its
  local handoffs. Both require confirmation and leave the original alone.
  **History** shows the last 40 events, newest first. Select an available
  entry to return to its source.

Keep the parent, shelf id and object ids stable. Local state saves pins,
revocations, removals, receiver preferences, handoff references and history.
Supply the current items on each render. A destination resolves only the
same active id and revision. Change the revision when content changes and
use a new id for a different object. Repeated deliveries of the same
revision to a destination open the existing entry.

## Files and privacy

In ordinary Simple windows, drop files onto the shelf or use **Add files**.
These create session-only cards with a basename and a type inferred from
the extension. The card and its handoffs refer to the name only. The shelf
discards paths on receipt, reads no file contents and never forwards file
grants, paths or names to a parent, provider or agent. Visible names can
be read from the window. Removing or revoking a card affects shelf links
only. The host manages the lifetime of any picker or drop grant.

Up to 64 filenames can be present at once. They and their local activity
disappear on unmount. Controlled and received windows expose no picker or
drop target. Links and supplied text always render literally. No card
launches an app, follows a URL or executes a command.

## Item format

Supply up to 256 items. Each needs a distinct `id`, a `kind` and a display
`label` of up to 160 bytes. Shelf, scope, object, kind, revision, receiver
and generation ids are strings of 1–128 ASCII letters, digits, underscores,
dots, hyphens or colons, starting with a letter, digit or underscore. Keep
ids non-secret. Optional display fields are `origin` (96 bytes), `text`
(4096 bytes) and `pinned` (boolean). Never put credentials, paths, file
contents or grants in props.

Local cards default to `state = "active"` and `revision = "1"`. Other states
are `offline`, `expired` and `revoked`. Supply `representations` as a list of
1–8 MIME types without parameters. For local cards the first representation
determines preferences. Omitted local types default to plain text for notes
and text, URI list for links, WAV for audio, PNG for images, PDF for documents,
MP4 for video or binary data for other kinds.

## Trusted parent

For a connected shelf, replace top-level `items` with `backend` and use a
separate component id. The parent owns discovery and access checks. Mount
the shelf in a trusted, guarded parent with `saved = false`. Supply a fresh
snapshot when a source, receiver or permission changes.

```luau
-- In the trusted parent's view. All values come from its current directory.
return shelf {
    id = "studio",
    backend = {
        scope = "studio-session", online = true,
        actions = { invoke = true, revoke = true, remove = true },
        items = {
            { id = "take7", kind = "audio", label = "Pier.wav",
              revision = "r3", state = "active", representations = { "audio/wav" } },
        },
        offers = {
            { action = "play", kind = "audio", representation = "audio/wav",
              receivers = {
                  { id = "monitor", title = "Studio Monitor", generation = "7", enabled = true },
              } },
        },
    },
}
```

The parent must provide `scope`, `items`, explicit item states, revisions and
representations. Each of up to 32 offers names one unique combination of
action, kind and MIME type. Actions are `collect`, `task`, `preview`, `play`
or `edit`. Use up to 12 distinct receiver ids per offer, with display titles
up to 96 bytes. Only enabled receivers matching the selected, active item
appear. Change generation when replacing a receiver. Changing scope clears
the session. Connected preferences and request history stay in memory.
Only a mode marker is saved.

Controls require `online = true` and the corresponding boolean permission in
`actions`. Only a click on a receiver or a named preferred destination requests
an invocation. The component sends one new message to `parent` of this form.

```luau
{ shelf = {
    workspace = "studio", scope = "studio-session", kind = "invoke",
    item = "take7", revision = "r3", action = "play", representation = "audio/wav",
    receiver = "monitor", generation = "7",
} }
```

The other event kinds are `pin` (with `pinned` boolean), `revoke` and `remove`.
They include only workspace, scope, kind, item and revision plus the pin
value when applicable. Requests never imply completion. Reflect results
in the next snapshot and use optional `backend.status` for progress or errors.

Validate the complete request again against the current owner, scope,
revision, permissions, offer and receiver generation. Deduplicate requests
and construct a fresh, allowlisted operation. For the
[desktop shelf host](../../examples/desktop-shelf/README.md), the approved
parent can project enabled players into a WAV play offer and map each
receiver id back to its registered app and instance. Only that parent can
issue the host's fixed `pick_player` operation for `audio.play-object`.
Keep authority in the host as in the
[desktop provider](../../examples/desktop-provider/src/lib.rs).
Simple supplies no implicit desktop connection.
