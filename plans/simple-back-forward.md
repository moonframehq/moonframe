# Back and forward in Simple

A plugin, `back-forward`, on by default, draws two buttons at the left of the
title bar. Any screen, of Simple or of a plugin, can be a stop on the way.
Mockups: `design/simple-back-forward/mockups.luau`. Picked 30 December 2026: A, two
chevrons, each with a list of its own. Step 1 is built.

## Who does what

- **The shell keeps the trail** (a component of its own, `simple-trail`, as
  `main.luau` is at its line limit). It knows what shows, what was deleted, and
  how to go back to a place (`plugin-show` already does so for one step).
- **The plugin draws it**: buttons, menu, ⌘[ and ⌘]. It fills a new region,
  `header-start`. With nothing in that region the shell records nothing.
- **Any plugin adds stops** inside its own screen.

## For a plugin with screens

Say where the user is, each time they go somewhere:

```lua
return state, { { to = "app:stop", msg = {
	data = { note = "groceries" }, -- yours: comes back as it is, 4 KB at most
	title = "Groceries",
	icon = "book-open",          -- optional: else the plugin's own
} } }
```

Go there when asked:

```lua
subscribe = { "app/return" },
update = function(state, msg)
	if msg.topic == "app/return" then
		state.note = msg.value.data.note
	end
end
```

- The app adds who sent it. `app/return` reaches only that mod, and only
  the app can send it.
- `data` is never shown to other plugins, nor to `back-forward`.
- The same `data` as the current stop only updates its title and icon.
- `data` is nil on the way back to the plugin's first screen, before any stop.
- A stop that nothing the user did set off replaces the current one, so a timer
  can't fill the trail. One from a mod that is not on screen is ignored.
- It needs no permission, and does nothing in an app without a trail.

## For a plugin that draws the trail

The shell mounts it with `props.trail`, `{ back, forward }`, stops of
`{ n, title, icon, of }`, nearest first, ten each way. Not a topic: any plugin
hears those, and the titles are of chats, notes and mail. It sends
`{ to = "app:go", msg = { by = -1 } }`, or `{ n = 12 }` for a line of the menu.
So another plugin can replace the buttons with something else.

## Stops of Simple itself

Home, a chat, a new chat, an app, a saved UI, a copy, an example, and Earlier
Chats with its place (Recent, Favorites, a folder, Examples, App ideas).
Not: panels, sidebars, menus, dialogs, searches being typed, scrolling.
What an agent opens is a stop too, so the user can go back from it.

## Rules

- Going somewhere new after going back drops what was forward.
- A deleted chat or a plugin turned off takes its stops with it.
- 50 stops for each window, in memory: a new launch starts empty.
- "← Hub", the one-step way back of `app-go`, goes away while this is on.

## Why not the events of PR 841

Those are for what must not be missed: written to disk, acknowledged, kept 30
days, and any plugin may follow them. A trail is the opposite: of one window,
gone at quit, and private. This does not wait for that PR.

## Needed in the host

1. `app:stop`, `app:go` and `app/return`, in `workspace/trail.rs`.
2. `hold = msg` on rows: sent once after a press of 400 ms, and then the
   release is no click. A right-click
   (`context`) opens the same menu.
3. The region `header-start`, for the app's own mods and the user's. A package
   needs the permission `trail.show`: the titles say where the user has been.

## Order

1. The host's part, the trail, the plugin, Simple's own stops, docs and types.
2. Stops in the plugins with screens: Commonplace, Linear, Downloads, Folder
   Browser (which has its own back, forward and ⌘[ today).
3. The mouse's back and forward buttons, and a swipe.
