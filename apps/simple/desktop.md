# A desktop inside a Simple window

Copy [the release desk](templates/desktop.luau) as a window's `main.luau` to
try it. All three panes run inside that window. The artwork uses shapes and
type. The recordings are sample log entries. The window requests no provider,
file, device, playback, microphone or operating system window access.

1. Choose **Mist** and edit the release title. Type a draft in **Notes**.
2. Choose **Gulls** in **Recordings** and annotate the take. **Use on cover**
   puts its name and duration on the current proof. Browse another take to
   compare it without changing the cover.
3. **Add to notes** appends the selected take's time, duration, description
   and annotation. **Send proof to notes** appends the current sleeve title,
   colorway and paired take. Both reveal Notes even if hidden.
4. Switch colorways. Each keeps its own draft and pairing. Annotations belong
   to takes. The release title is shared across proofs. Close and reopen the
   same saved window to resume.

## Arrange the views

Click a title bar to focus a pane. The top strip lists every pane, including
hidden ones. **Split** keeps the first open pane beside the selected partner.
Switch partners from the strip. **Tile** shows every open pane, with up to
two rows per column. Drag a divider or click it and use the arrow keys.
Maximize a pane to work on it alone. Switch while maximized to stay in that
mode. Restore returns to the previous layout. The minus button hides a pane.
The last open pane stays available.

Hold **⌘ Option** on macOS or **Ctrl Alt** elsewhere while pressing these keys.

| Key | Action |
| --- | --- |
| 1–6 | Focus or reopen in declaration order |
| J / K | Next / previous open pane |
| Enter | Maximize or restore |
| U | Hide the active pane |
| S / T | Split / tile |

The workspace measures its own space, including when a chat is beside it.
Below 540 points wide it shows the focused pane. A two-row layout needs
390 points of height and a three-column layout needs 810 points of width.
When room returns, the chosen layout returns. On a renderer without scroll
measurements, use the maximize control for a single view.

## Build a desktop

Keep one layout table per desktop in the owning mod. Use a unique desktop id
and one to six stable pane ids. Use 1–32 lowercase letters, digits, hyphens
or underscores for each. Give inputs and stateful children stable, distinct
ids across the whole mod. Keep documents, counters and drafts in the owning
mod so hiding or moving a view cannot discard them.

```luau
local desktop = use "desktop-workspace"
local model: any = use "desktop-workspace-model" {}

local function props(s: any)
    return {
        id = "review", state = s.layout,
        panes = {
            { id = "count", title = "Tally", view = function()
                return ui.button { `Count {s.n}`, msg = "add" }
            end },
            { id = "draft", title = "Draft", view = function(ctx: any)
                return ui.input {
                    id = "review-text", value = s.text, change = { edit = true },
                    keys = ctx.keys, focus = ctx.focused,
                }
            end },
        },
    }
end

return mod<<any>> {
    init = function(previous)
        return previous or { layout = {}, n = 0, text = "" }
    end,
    update = function(s, msg)
        local p = props(s)
        if msg == "add" and model.focus(p, "count") then
            s.n += 1
        elseif type(msg) == "table" and msg.edit and model.focus(p, "draft") then
            s.text = msg.value
        else
            model.update(p, msg)
        end
    end,
    view = function(s, app)
        local p: any = props(s)
        p.mac = app.window and app.window.platform == "macos"
        return desktop(p)
    end,
}
```

A pane's `view` can be an element or a function. Supply `render(ctx)` on
the desktop to build panes without a `view`. Only visible builders run.
They can return arbitrary elements, including components or lists with
row functions. Their controls send ordinary messages to the window.
`model.focus(props, id)` claims focus only if the pane is visible. Pass
`ctx.keys` to inputs to keep the shortcuts while typing. `ctx.id`,
`ctx.focused` and `ctx.compact` describe the current pane.

Pass the same current props to `model.update` and `desktop`. The reducer
recognizes messages with `desktop` equal to the desktop id. Keep its layout
table across launches. It stores focus, hidden ids, mode, split partner,
maximize state and the last divider sizes per mode and slot. Sizes apply
only to the same ordered pane ids. The template clears the transient
`narrow`, `medium` and `short` flags at startup for a fresh measurement.

## Share a selection

Declare objects and actions on the same props table in both update and view.

```luau
p.objects = { take = { revision = s.version, value = selectedTake } }
p.actions = { cite = { from = "takes", object = "take", target = "notes" } }
```

Give a pane `read = { "take" }` to expose `ctx.objects.take` to its builder.
Only the sending pane gets `ctx.actions.cite`. Use that as a button's `msg`.
Change the revision whenever the selection, its content or the meaning of
an action changes. On delivery, the reducer checks the visible source,
current route, revision and sequence. It ignores stale or repeated actions.
It resolves the value from current props and focuses the declared target.
The window decides how to apply the returned event.

```luau
local event = model.update(p, msg)
if event and event.name == "cite" then
    s.text ..= "\n" .. event.value.name
end
```

Keep values and builders out of the layout. Treat shared values as read-only.
Builders are trusted code in one Luau VM. The read lists and action routes
organize data flow within it and provide no isolation between scripts.
The starter allows agent access to visible controls like other Simple
templates. Drafts are ordinary local window state. Avoid secrets, provider
credentials or grants in either messages or saved state.
