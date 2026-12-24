-- Mockups for an activity bar in Simple: apps for the whole app, made by
-- agents or added as plugins. Draw with Simple's look (copy
-- examples/simple/style.luau into an empty folder DIR):
--   moonframe --user DIR mockup page design/simple-activity-bar/mockups.luau
local activity_bar = use "activity-bar"
local icon_button = use "icon-button"

local W, H = 1000, 560

local APPS = {
	{ id = "chat", icon = "message-circle", name = "Chats" },
	{ id = "calendar", icon = "calendar", name = "Calendar" },
	{ id = "feed", icon = "inbox", name = "News" },
	{ id = "pulls", icon = "git-pull-request", name = "PRs", count = 3 },
	{ id = "draw", icon = "pencil", name = "Draw" },
}

local function items(): { any }
	local out = {}
	for _, app in APPS do
		table.insert(out, { id = app.id, icon = app.icon, tooltip = app.name, count = app.count, msg = "x" })
	end
	return out
end
local BOTTOM = { { id = "settings", icon = "settings", tooltip = "Settings", msg = "x" } }

local function line(vertical: boolean?): any
	return ui.row { width = if vertical then 1 else nil, height = if vertical then nil else 1, shrink = false, style = { background = "border" } }
end
local function muted(text: string): any
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end

local function lights(): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.row { gap = "small", shrink = false, align = "center", dot "#ff5f57", dot "#febc2e", dot "#28c840" }
end

local function bar(left: any, title: string): any
	return ui.column {
		gap = "none", shrink = false,
		ui.row {
			height = 40, shrink = false, align = "center", gap = "small", style = { padding = { 0, 10, 0, 14 } },
			left,
			ui.spacer(), muted(title), ui.spacer(),
			icon_button { icon = "history", size = "small", msg = "x" },
			icon_button { icon = "square-pen", size = "small", msg = "x" },
		},
		line(),
	}
end

local function bubble(text: string): any
	return ui.row { shrink = false, justify = "end", ui.row { style = { background = "secondary", radius = 12, padding = { 8, 12 } }, ui.text { text, size = "small" } } }
end
local function chat(width: number?): any
	return ui.column {
		width = width, grow = width == nil, gap = "normal", style = { padding = 14 },
		ui.spacer(),
		bubble "Plan a day of Christmas lights",
		ui.text { "Three stops, mapped on the left. Parking is easiest at the last one.", size = "small", wrap = true },
		ui.row {
			shrink = false, align = "center", style = { border = "all", border_color = "border", radius = 14, padding = { 10, 12 } },
			muted "Ask anything, or change this window", ui.spacer(), ui.icon { name = "arrow-up", size = "small", tone = "muted" },
		},
	}
end
local function map(): any
	return ui.column { grow = true, align = "center", justify = "center", style = { background = "secondary" }, muted "This chat's window (map)" }
end
local function talk(): any
	return ui.row { grow = true, gap = "none", map(), line(true), chat(300) }
end

local function event(time: string, title: string, color: string): any
	return ui.row { gap = "small", align = "center", shrink = false, style = { background = color, radius = 8, padding = { 8, 10 } }, muted(time), ui.text { title, size = "small" } }
end
local function day(name: string, ...: any): any
	return ui.column { grow = true, width = 0, gap = "small", ui.text { name, size = "small", weight = "semibold" }, ... }
end
local function calendar(): any
	return ui.column {
		grow = true, style = { padding = 18 }, gap = "large",
		ui.row { align = "center", shrink = false, ui.text { "This week", weight = "semibold" }, ui.spacer(), muted "Made in “Plan my week” · today" },
		ui.row {
			gap = "normal",
			day("Wed 23", event("10:00", "Dentist", "#5b8def22"), event("18:00", "Lights tour", "#22a99a22")),
			day("Thu 24", event("19:00", "Dinner", "#d9649a22")),
			day("Fri 25", event("All day", "Family", "#febc2e33")),
		},
	}
end

local function window(body: any, width: number?): any
	return ui.row { width = width or W, height = H, gap = "none", style = { background = "background", border = "all", border_color = "border", radius = 12 }, body }
end

-- The full-height rail draws its own tiles, as wide as the window buttons.
local function tile(icon: string, on: boolean, count: number?, dot: boolean?): any
	return ui.column {
		width = 40, height = 40, shrink = false, gap = "none", align = "center",
		style = { radius = 8, background = if on then "accent/15" else nil, color = if on then "accent" else "muted-foreground" },
		ui.row { width = 40, height = 12, justify = "end",
			count ~= nil and ui.row { height = 14, align = "center", style = { background = "accent", color = "accent-foreground", radius = 999, padding = { 0, 4 } }, ui.text { tostring(count), size = "small" } },
			dot == true and ui.row { width = 8, height = 8, style = { background = "accent", radius = 999, margin = { top = 3, right = 5 } } },
		},
		ui.icon { name = icon :: any, size = "large" },
	}
end

local function rail_tiles(selected: string, new: string?): ...any
	local out: { any } = {}
	for _, app in APPS do
		table.insert(out, tile(app.icon, app.id == selected, app.count, app.id == new))
	end
	table.insert(out, ui.spacer())
	table.insert(out, tile("settings", false))
	return table.unpack(out)
end

local function rail(selected: string, new: string?): any
	local column: { any } = {
		width = 76, shrink = false, gap = "small", align = "center", style = { background = "sidebar", padding = { 0, 0, 10, 0 } },
		ui.row { height = 40, shrink = false, align = "center", lights() },
	}
	for _, child in { rail_tiles(selected, new) } do
		table.insert(column, child)
	end
	return ui.column(column)
end

local function full(selected: string, new: string?, title: string, body: any): any
	return window(ui.row {
		grow = true, gap = "none",
		rail(selected, new),
		line(true),
		ui.column { grow = true, gap = "none", bar(nil, title), body },
	})
end

local function under(): any
	return window(ui.column {
		grow = true, gap = "none",
		bar(lights(), "Christmas lights"),
		ui.row { grow = true, gap = "none", activity_bar { items = items(), bottom = BOTTOM, selected = "chat", height = H - 41 }, talk() },
	})
end

local function labelled(): any
	local column: { any } = {
		width = 76, shrink = false, align = "center", gap = "small", style = { background = "sidebar", padding = { 8, 6 } },
		ui.row { height = 30, shrink = false, align = "center", lights() },
	}
	local function tile(icon: string, name: string, on: boolean?): any
		return ui.column {
			width = 64, shrink = false, align = "center", gap = "none",
			style = { radius = 10, padding = { 7, 0 }, background = if on then "accent/15" else nil, color = if on then "accent" else "muted-foreground" },
			ui.icon { name = icon :: any }, ui.text { name, size = "small" },
		}
	end
	for _, app in APPS do
		table.insert(column, tile(app.icon, if app.count then `{app.name} · {app.count}` else app.name, app.id == "chat"))
	end
	table.insert(column, ui.spacer())
	table.insert(column, tile("settings", "Settings"))
	return window(ui.row { grow = true, gap = "none", ui.column(column), line(true), ui.column { grow = true, gap = "none", bar(nil, "Christmas lights"), talk() } })
end

local function in_bar(): any
	local row: { any } = { gap = "none", align = "center", shrink = false, lights(), ui.row { width = 8 } }
	for _, app in APPS do
		table.insert(row, icon_button { icon = app.icon, size = "small", active = app.id == "chat", msg = "x" })
	end
	return window(ui.column { grow = true, gap = "none", bar(ui.row(row), "Christmas lights"), talk() })
end

local function arrived(): any
	local function entry(icon: string, text: string): any
		return ui.row { gap = "small", align = "center", shrink = false, style = { padding = { 5, 8 } }, ui.icon { name = icon :: any, size = "small", tone = "muted" }, ui.text { text, size = "small" } }
	end
	local menu = ui.column {
		width = 270, shrink = false, gap = "none", style = { background = "card", border = "all", border_color = "border", radius = 12, padding = 8, shadow = "0 8px 30px #00000033" },
		ui.column { gap = "none", style = { padding = { 4, 8 } }, ui.text { "Calendar", weight = "semibold", size = "small" }, muted "Added just now by “Plan my week”" },
		line(),
		entry("arrow-left", "Undo"),
		entry("history", "Earlier versions"),
		entry("message-circle", "Open the chat that made it"),
		entry("eye-off", "Hide"),
		entry("trash", "Remove"),
	}
	local shown = ui.column { grow = true, style = { background = "secondary", padding = { 36, 0, 0, 6 } }, menu }
	return full("chat", "calendar", "Plan my week", ui.row { grow = true, gap = "none", shown, line(true), chat(300) })
end

-- A 48px rail under the window buttons, one colour with the top bar, so
-- the buttons sit in the frame both make and not across an edge. The bar is
-- the open app's: its title, and its own buttons.
local function framed(selected: string, title: string, chats: boolean, body: any): any
	local chrome = "sidebar"
	return window(ui.column {
		grow = true, gap = "none", style = { background = chrome, radius = 12 },
		ui.row {
			height = 40, shrink = false, align = "center", gap = "small", style = { padding = { 0, 10, 0, 14 } },
			lights(),
			ui.spacer(), muted(title), ui.spacer(),
			chats and icon_button { icon = "history", size = "small", msg = "x" },
			chats and icon_button { icon = "square-pen", size = "small", msg = "x" },
			not chats and icon_button { icon = "ellipsis", size = "small", msg = "x" },
		},
		ui.row {
			grow = true, gap = "none",
			ui.column {
				width = 48, shrink = false, gap = "small", align = "center", style = { padding = { 0, 0, 10, 0 } },
				rail_tiles(selected),
			},
			ui.column { grow = true, gap = "none", style = { background = "background", radius = 10, border = "all", border_color = "border" }, body },
		},
	})
end

-- G with everything Simple can show at once: a plugin's sidebar, the chat's
-- window, the chat, the right panel, and the status line, which stays with
-- the frame under every app.
local function everything(rail_of: any, over: any): any
	local function row(text: string, on: boolean?): any
		return ui.row { shrink = false, style = { radius = 6, padding = { 5, 8 }, background = if on then "secondary" else nil }, ui.text { text, size = "small", truncate = true } }
	end
	local side = ui.column {
		width = 160, shrink = false, gap = "none", style = { padding = 8 },
		muted "Threads", row("Christmas lights", true), row "Plan my week", row "Fix the relay",
	}
	local panel = ui.column {
		width = 190, shrink = false, gap = "small", style = { padding = 10 },
		ui.row { shrink = false, gap = "small", ui.row { style = { radius = 6, padding = { 3, 8 }, background = "accent/15" }, ui.text { "Stops", size = "small" } }, muted "Parking" },
		ui.text { "Christmas in the Park", size = "small" },
		ui.text { "Ernie's Trains", size = "small" },
		ui.text { "Christmas Tree Lane", size = "small" },
	}
	return window(ui.column {
		grow = true, gap = "none", style = { background = "sidebar", radius = 12 },
		ui.row {
			height = 40, shrink = false, align = "center", gap = "small", style = { padding = { 0, 10, 0, 14 } },
			lights(), icon_button { icon = "panel-left", size = "small", msg = "x" },
			ui.spacer(), muted "Christmas lights", ui.spacer(),
			icon_button { icon = "history", size = "small", msg = "x" },
			icon_button { icon = "square-pen", size = "small", msg = "x" },
			icon_button { icon = "panel-right", size = "small", active = true, msg = "x" },
		},
		ui.row {
			grow = true, gap = "none",
			rail_of,
			ui.row {
				grow = true, gap = "none", style = { background = "background", radius = 10, border = "all", border_color = "border" },
				side, line(true), over or map(), line(true), chat(260), line(true), panel,
			},
		},
		ui.row {
			height = 28, shrink = false, align = "center", gap = "large", style = { padding = { 0, 14 } },
			muted "Tea 3:12", muted "12 days to New Year", ui.spacer(), muted "Claude · 42% of the week",
		},
	}, 1180)
end
local function plain_rail(): any
	return ui.column { width = 48, shrink = false, gap = "small", align = "center", rail_tiles("chat") }
end

-- The Dock's way: what you keep above the line, what agents just made below.
local function dock(): any
	local function sep(): any
		return ui.row { width = 24, height = 1, shrink = false, style = { background = "muted-foreground/40" } }
	end
	local rail = ui.column {
		width = 48, shrink = false, gap = "small", align = "center",
		tile("message-circle", true), tile("calendar", false), tile("inbox", false), tile("git-pull-request", false, 3),
		sep(),
		tile("map", false), tile("list-checks", false, nil, true),
		ui.spacer(), tile("settings", false),
	}
	local function entry(icon: string, text: string): any
		return ui.row { gap = "small", align = "center", shrink = false, style = { padding = { 5, 8 } }, ui.icon { name = icon :: any, size = "small", tone = "muted" }, ui.text { text, size = "small" } }
	end
	local menu = ui.column {
		width = 250, shrink = false, gap = "none", style = { background = "card", border = "all", border_color = "border", radius = 12, padding = 8, shadow = "0 8px 30px #00000033" },
		ui.column { gap = "none", style = { padding = { 4, 8 } }, ui.text { "Packing list", weight = "semibold", size = "small" }, muted "Made by “Ski weekend”" },
		line(),
		entry("pin", "Keep in Activity Bar"),
		entry("message-circle", "Open its chat"),
		entry("x", "Close"),
	}
	return everything(rail, ui.column { grow = true, style = { background = "secondary", padding = { 230, 0, 0, 0 } }, menu })
end

return {
	ask = "an activity bar in Simple",
	width = W,
	height = H,
	variants = {
		{ name = "Full-height rail", note = "Like Sheprd. Apps read as the top level, above any chat. Costs 76px, the width of the window buttons.", body = full("chat", nil, "Christmas lights", talk()) },
		{ name = "Under the top bar", note = "Narrower (48px) and matches the right panel. Reads as part of the chat more than above it.", body = under() },
		{ name = "Rail with names", note = "No guessing what an agent's icon means. Heavier, and fits fewer apps.", body = labelled() },
		{ name = "In the top bar", note = "No width lost. Crowds the bar past about six apps, and names need a hover.", body = in_bar() },
		{ name = "A new app arrives", note = "State of A: a dot, no switch of view; its menu says who made it and undoes it.", body = arrived() },
		{ name = "An app open", note = "State of A: the app takes the whole window, without a chat.", body = full("calendar", nil, "Calendar", calendar()) },
		{ name = "Narrow, one frame", note = "48px rail under the window buttons, one colour with the top bar.", body = framed("chat", "Christmas lights", true, talk()) },
		{ name = "Narrow, app open", note = "The top bar follows the app: no chat buttons over a calendar.", body = framed("calendar", "Calendar", false, calendar()) },
		{ name = "G, all shown", note = "Plugin sidebar, window, chat, right panel and status line at once.", width = 1180, body = everything(plain_rail(), nil) },
		{ name = "Like the Dock", note = "Kept above the line, just made below it; Keep in Activity Bar pins one.", width = 1180, body = dock() },
	},
}
