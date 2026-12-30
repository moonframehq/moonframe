# Inspect a Simple window

`ui-inspector` draws a public model supplied by the window. The same nodes
drive the working preview, the Layers tree and the property editor. The
inspector uses no providers, source evaluation or native inspection. It
cannot discover other windows, arbitrary Luau elements or private state.

## Try the workshop

Open [the standalone starter](templates/inspector.luau). At 280 pt, **Venue**
is missing from the card. Select **360** to see it, then return to **280**.

1. In **Layers**, select **Venue**. Set **Minimum width** to **240**.
   The actual card now shows the entrance. Compare **Before** and **After**
   at the same width. **Changes** lists the original and edited values.
2. In **Pick** mode, click the title in the preview and change its size.
   Click a stack's padding to select the stack, or pick it in the tree.
3. Switch to **Use**, type a note, include a tripod and add a seat.
   In **Layers**, turn off visibility for **Preferences**. Select **Note**
   to see which ancestor hides it. **Undo** restores the populated controls.
4. Add another seat. **Redo** hides the controls and keeps both seats.
   Click a change to revisit its layer, or the arrow beside it to revert
   just that property. Reverting is itself undoable.

## Supply a custom UI

This complete window owns its counter. Its changed label is visible in both
versions of the layout. Omit `events` for a pick-only model.

```luau
local inspector = use "ui-inspector"

return mod<<any>> {
    init = function(previous)
        return { count = if previous then previous.count or 0 else 0 }
    end,
    update = function(state, msg)
        if type(msg) ~= "table" or msg.inspector ~= "cart" then return end
        if msg.kind == "button" and msg.action == "add" then
            state.count += 1
        end
    end,
    view = function(state)
        return inspector {
            id = "cart", title = "Order", selected = "detail", events = true,
            root = {
                id = "card", kind = "stack", padding = 16, children = {
                    { id = "item", kind = "text", label = "Print", weight = "bold" },
                    { id = "detail", kind = "text", label = "A4 · Matte", minimum = 320 },
                    { id = "add", kind = "button", label = "Add one" },
                    { id = "count", kind = "text", label = `Quantity {state.count}` },
                },
            },
        }
    end,
}
```

Mount one inspector per stable instance `id` in a growing container. Optional
`selected` starts on a node id. Optional `width` starts at 220, 280 (default),
360 or 440 pt. These are simulated viewport widths. The preview takes the
chosen width and scrolls horizontally if needed. The explanation describes
the declared rules, without measuring clipping or occlusion.

### Model

Use up to 64 nodes in eight levels including the root. Every node has a
unique `id` of 1–32 lowercase ASCII letters, digits, hyphens or underscores.
An optional nonblank `name` (up to 64 bytes) overrides the id in Layers.
Leaves require a plain string `label` up to 512 bytes.

| Kind | Content and editable properties |
| --- | --- |
| `stack` | Ordered `children`. `flow` is `column` (default) or wrapping `row`. `gap` and `padding` take 0, 4, 8, 12 or 16 pt, defaulting to 8 and 0. `fill` is `plain` (default), `muted` or `tint`. |
| `text` | `size` is `small`, `normal`, `large` or `title`. `weight` is `normal`, `medium` or `bold`. `tone` is `normal`, `muted` or `accent`. All default to `normal`. |
| `button` | `variant` is `primary` (default), `outline` or `ghost`. |
| `input` | Single-line field. Its label is the placeholder. |
| `toggle` | Checkbox with the supplied label. |

Every node has `visible` (default true) and `minimum` (0, 240, 320 or 400 pt,
default 0). Both the node and every ancestor must be on and meet the
preview width rule. Hidden nodes remain selectable in Layers.

### Events and history

With `events = true`, **Use** sends only the parent a table with
`inspector` (instance id), `action` (node id) and `kind`. An input adds its
new string as `value`. A toggle adds its new boolean. The parent handles
those updates and passes the latest values back on each draw with
`values = { note = state.note, kit = state.kit }`, as in the starter.
Button events have no value. Keep handlers local for a confined window.

The component stores layout overrides and up to 64 undo steps separately
from these values. A new edit clears redo. Label, name and value updates
preserve history. Changes to node ids, hierarchy, kinds, order or baseline
properties invalidate the previous layout. Keep the same parent and
component id for the same design. Edits affect this instance only. To
make them defaults, copy the chosen properties into the model declaration.

Only supply public preview data. Hidden layers and input values are part
of the window's model. Do not put secrets in them. The component ignores
extra fields, including executable source, targets and custom messages.
