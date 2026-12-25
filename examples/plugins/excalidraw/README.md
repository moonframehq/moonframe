# Excalidraw

[Excalidraw](https://github.com/excalidraw/excalidraw) as a tab in the panel on
the right, and as something your agent can draw in with you. For the starter app
and [Simple](../../../apps/simple), on macOS.

From a checkout of this repository:

```sh
moonframe mod link examples/plugins/excalidraw
moonframe --profile simple mod link examples/plugins/excalidraw
```

- In [Simple](../../../apps/simple), each chat has a drawing of its own; in the starter
  app, each project has one. They are kept on this machine as you draw.
- Ask Simple's agent for a sketch, a whiteboard or a wireframe and it opens one
  in a window. What you move, rename, draw or delete stays as the agent goes on,
  and it sees the drawing as you left it.
- The editor's menu opens and exports `.excalidraw`, PNG and SVG files.

It reaches nothing: the page has no network, and loads all it needs from the
[`web`](web) folder.

## In your own mods

```lua
local excalidraw = use "excalidraw"
excalidraw {
	id = "plan",
	elements = {
		{ id = "cart", type = "rectangle", x = 0, y = 0, width = 170, height = 80, label = "Cart" },
		{ id = "till", type = "ellipse", x = 320, y = 0, width = 170, height = 80, label = "Till" },
		{ id = "pays", type = "arrow", from = "cart", to = "till" },
	},
}
```

Only what changed in `elements` since the last time is written, so what the user
did stays until you change that same field. On Linux and Windows the elements
are drawn on a `diagram-board` instead.

## The page

`web/` is Excalidraw 0.18.1 and the page around it, built from [`page`](page)
by `just excalidraw`: see [UPSTREAM.md](page/UPSTREAM.md). Its licenses are in
[`web/LICENSES.txt`](web/LICENSES.txt).
