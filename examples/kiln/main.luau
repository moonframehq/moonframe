-- Kiln's shell: one dark window in two halves, the sandboxes the agents run
-- in on the left and the issues they work through on the right.

local MENUS: { { title: string, items: { any } } } = {
	{ title = "Sandboxes", items = {
		{ label = "Pause or Go On", msg = "pause", to = "provider:fleet", shortcut = "secondary-p" },
		{ label = "Back 5 Seconds", msg = "back", to = "provider:fleet", shortcut = "secondary-[" },
		{ label = "Forward 5 Seconds", msg = "forward", to = "provider:fleet", shortcut = "secondary-]" },
		"-",
		{ label = "Last Minute", msg = { range = 60 }, to = "provider:fleet", shortcut = "secondary-1" },
		{ label = "Last 5 Minutes", msg = { range = 300 }, to = "provider:fleet", shortcut = "secondary-2" },
		{ label = "Last 15 Minutes", msg = { range = 900 }, to = "provider:fleet", shortcut = "secondary-3" },
	} },
	{ title = "Issues", items = {
		{ label = "All Issues", msg = { tab = "all" }, to = "board", shortcut = "secondary-alt-1" },
		{ label = "Active", msg = { tab = "active" }, to = "board", shortcut = "secondary-alt-2" },
		{ label = "Backlog", msg = { tab = "backlog" }, to = "board", shortcut = "secondary-alt-3" },
		"-",
		{ label = "New Issue", msg = { add = "todo" }, to = "provider:issues", shortcut = "secondary-shift-n" },
	} },
	{ title = "Window", items = {
		{ label = "Minimize", command = "minimize", shortcut = "secondary-m" },
		{ label = "Zoom", command = "maximize" },
	} },
}

-- The least a half is laid out in, as the two mods know too.
local HALF = 660

return mod {
	window = { titlebar = "hidden", traffic_lights = { x = 18, y = 14 }, size = { width = 1720, height = 1040 }, min_size = { width = 960, height = 600 } },

	about = {
		version = "0.1",
		description = "Sandboxes for coding agents, live, beside the issues they work through. Shows simulated sample data.",
		website = "https://github.com/moonframehq/moonframe",
		copyright = "MIT licensed",
	},

	menus = MENUS,

	view = function(_, app)
		local whole = app.window.width or 1720
		local half = math.max(HALF, whole // 2)
		return ui.row {
			grow = true,
			gap = "none",
			class = "window",
			-- In a small or zoomed window the board is reached by scrolling.
			ui.row {
				grow = true,
				gap = "none",
				scroll = "x",
				scrollbar = false,
				ui.column { width = half, shrink = false, gap = "none", ui.mount "sandboxes" },
				ui.column { width = math.max(HALF, whole - half), shrink = false, gap = "none", class = "board-half", ui.mount "board" },
			},
			-- Send feedback (the built-in mods/feedback): ask an agent to change this app.
			ui.row { class = "feedback-corner", float = { at = "bottom-right", inset = 20 }, ui.mount "feedback" },
		}
	end,
}
