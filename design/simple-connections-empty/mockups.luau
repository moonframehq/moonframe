-- Mockups for: Simple's Settings, Connections, while nothing is connected.
-- The example rows are made up; the services offered in D are real ones.
local pill = use "pill"
local switch = use "switch"

local WIDTH, HEIGHT = 860, 560
local LINE = { border = "top", border_color = "border" }

local function nav(icon: string, label: string, selected: boolean?): any
	return ui.row {
		align = "center",
		height = 32,
		shrink = false,
		style = { gap = 10, padding = { 0, 10 }, radius = 7, background = if selected then "secondary" else nil },
		ui.icon { name = icon :: any, size = "small", tone = "muted" },
		ui.text { label, weight = "medium" },
	}
end

local function dot(color: string): any
	return ui.row { width = 13, height = 13, shrink = false, style = { background = color, radius = 999 } }
end

-- The Settings window around a page.
local function window(page: any): any
	return ui.row {
		width = WIDTH,
		height = HEIGHT,
		gap = "none",
		style = { background = "background", border = "all", border_color = "border", radius = 12 },
		ui.column {
			width = 180,
			shrink = false,
			style = { gap = 4, padding = { 14, 10 }, background = "secondary/30", border = "right", border_color = "border" },
			ui.row { height = 28, shrink = false, style = { gap = 9, padding = { 0, 6 } }, dot "#ff5f57", dot "#febc2e", dot "#28c840" },
			nav("settings", "General"),
			nav("variable", "Environment"),
			nav("history", "Chats"),
			nav("link", "Connections", true),
			nav("layout-grid", "Plugins"),
		},
		ui.column {
			grow = true,
			gap = "none",
			ui.row { height = 40, shrink = false, align = "center", justify = "center", ui.text { "Connections", size = "small", weight = "medium", tone = "muted" } },
			page,
		},
	}
end

local function tile(icon: string, color: string, side: number): any
	return ui.row {
		width = side,
		height = side,
		shrink = false,
		align = "center",
		justify = "center",
		style = { radius = 10, background = `{color}/16` },
		ui.icon { name = icon :: any, style = { color = color } },
	}
end

local EXAMPLES = {
	{ name = "Fastmail", icon = "mail", color = "#3b82f6", about = "Reads your mail, sends once you approve", short = "2 windows", who = { label = "Asks each chat", icon = "message-square" }, opacity = 0.55 },
	{ name = "This Mac's calendars", icon = "calendar-days", color = "#ef4444", about = "Shows your events, can't change them", short = "The agents", who = { label = "The agents", icon = "sparkles" }, opacity = 0.38 },
	{ name = "Linear", icon = "globe", color = "#8b5cf6", about = "Tools for your issues and projects", short = "Every chat", who = { label = "Every chat", icon = "globe" }, opacity = 0.22 },
}

local function named(name: string, about: string): any
	return ui.column {
		grow = true,
		gap = "none",
		ui.text { name, weight = "semibold", truncate = true },
		ui.text { about, size = "small", tone = "muted", truncate = true },
	}
end

-- Today's two columns.
local function split(list: any, side: any): any
	return ui.row {
		grow = true,
		gap = "none",
		ui.column { width = 264, shrink = false, style = { gap = 4, padding = { 12, 8 }, border = "right", border_color = "border" }, list },
		ui.column { grow = true, gap = "none", style = { padding = 20 }, side },
	}
end

local function now(): any
	return window(split(
		ui.row { ui.spacer(), ui.button { "Add", small = true, variant = "outline" } },
		ui.text { "Press Add to connect mail, calendars, tools and more.", size = "small", tone = "muted" }
	))
end

local INTRO = "Mail, calendars and tools your chats can use. A new connection asks you before each chat uses it, unless you give it to all of them."

local function table_page(): any
	local rows: { any } = {
		ui.row {
			gap = "normal",
			style = { padding = { 0, 8, 6, 8 } },
			ui.row { grow = true, ui.text { "Connection", size = "small", tone = "muted" } },
			ui.row { width = 150, shrink = false, ui.text { "Who can use it", size = "small", tone = "muted" } },
		},
	}
	for _, one in EXAMPLES do
		table.insert(rows, ui.row {
			align = "center",
			gap = "normal",
			shrink = false,
			style = { padding = { 10, 8 }, border = LINE.border, border_color = LINE.border_color, opacity = one.opacity },
			tile(one.icon, one.color, 34),
			named(one.name, one.about),
			ui.row { width = 150, shrink = false, pill(one.who) },
		})
	end
	return window(ui.column {
		grow = true,
		style = { gap = 18, padding = { 12, 24 } },
		ui.text { INTRO, size = "small", tone = "muted", wrap = true },
		ui.column { gap = "none", shrink = false, table.unpack(rows) },
		ui.row {
			justify = "center",
			gap = "small",
			ui.button { "Add connection", icon = "plus", small = true, variant = "primary" },
			ui.button { "Import from other apps", icon = "download", small = true, variant = "outline" },
		},
	})
end

local function in_place(): any
	local list: { any } = { ui.row { height = 26, shrink = false } }
	for index, one in EXAMPLES do
		table.insert(list, ui.row {
			align = "center",
			shrink = false,
			style = { gap = 12, padding = 10, radius = 10, opacity = one.opacity, background = if index == 1 then "secondary" else nil },
			tile(one.icon, one.color, 36),
			named(one.name, one.short),
		})
	end
	local function reader(icon: string, title: string, detail: string, on: boolean): any
		return ui.row { style = { gap = 12 }, align = "center", shrink = false, ui.icon { name = icon :: any, size = "small", tone = "muted" }, named(title, detail), switch { on = on, small = true } }
	end
	return window(split(
		ui.column { style = { gap = 4 }, table.unpack(list) },
		ui.column {
			grow = true,
			style = { gap = 18 },
			ui.column {
				shrink = false,
				style = { gap = 16, opacity = 0.35 },
				ui.row { style = { gap = 12 }, align = "center", tile("mail", "#3b82f6", 44), named("Fastmail", "you@fastmail.com") },
				ui.text { "Can use it", size = "small", weight = "semibold", tone = "muted" },
				reader("message-square", "Plan the week", "Chat", true),
				reader("layout-grid", "Inbox", "A window of this app", true),
			},
			ui.column {
				align = "center",
				gap = "small",
				style = { padding = { 26, 10 } },
				ui.text { "Connect mail, calendars and tools", weight = "semibold" },
				ui.text { "They show here, with who can use each.", size = "small", tone = "muted" },
				ui.row { height = 4 },
				ui.button { "Add connection", icon = "plus", small = true, variant = "primary" },
			},
		}
	))
end

local function starters(): any
	local function offer(icon: string, color: string, name: string, about: string): any
		return ui.row {
			align = "center",
			shrink = false,
			style = { gap = 12, padding = { 10, 12 }, border = LINE.border, border_color = LINE.border_color },
			tile(icon, color, 34),
			named(name, about),
			ui.button { "Connect", small = true, variant = "outline" },
		}
	end
	return window(ui.column {
		grow = true,
		style = { gap = 14, padding = { 12, 24 } },
		ui.column {
			style = { gap = 4 },
			shrink = false,
			ui.text { "Connect your first one", weight = "semibold", size = "title" },
			ui.text { INTRO, size = "small", tone = "muted", wrap = true },
		},
		ui.column {
			gap = "none",
			shrink = false,
			offer("mail", "#3b82f6", "Fastmail", "Read your mail, and send once you approve"),
			offer("brand-github", "#8b949e", "GitHub", "Pull requests and issues, and merge once you approve"),
			offer("calendar-days", "#ef4444", "This Mac's calendars", "Show your events. It can't change them"),
			offer("brand-anthropic", "#d97757", "Anthropic", "Let windows ask Claude on your own API key"),
		},
		ui.row {
			justify = "center",
			ui.button { "Browse all connections", icon = "search", small = true, variant = "ghost" },
		},
	})
end

return {
	ask = "a better empty state for Settings, Connections",
	width = WIDTH,
	height = HEIGHT,
	variants = {
		{ name = "Now", note = "Today's page, for comparison.", body = now },
		{ name = "Faded table", note = "As on Environment: full width, faded examples, two buttons under them.", body = table_page },
		{ name = "Faded in place", note = "Keeps the list and details, both faded; one button.", body = in_place },
		{ name = "Real first picks", note = "Real services to connect at once, and the rest behind Browse all.", body = starters },
	},
}
