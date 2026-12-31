-- Mockups for back and forward in Simple's title bar, with what a long press
-- opens. Draw with Simple's look (copy apps/simple/style.luau into an empty
-- folder DIR):
--   moonframe --user DIR mockup render design/simple-back-forward/mockups.luau
local icon_button = use "icon-button"
local kbd = use "kbd"
local nav_buttons = use "nav-buttons"

local W, H = 860, 470

type Stop = { icon: string, title: string, from: string }

-- Newest first, as a long press lists them. `from` is who sent the stop.
local BACK: { Stop } = {
	{ icon = "star", title = "Favorites", from = "Earlier Chats" },
	{ icon = "message-circle", title = "Three days in Lisbon", from = "Chat" },
	{ icon = "book-open", title = "Groceries", from = "Commonplace" },
	{ icon = "book-open", title = "Week 52", from = "Commonplace" },
	{ icon = "calendar-clock", title = "Morning brief", from = "Schedules" },
	{ icon = "message-circle", title = "Fix the login form", from = "Chat" },
	{ icon = "house", title = "Home", from = "Simple" },
}
local FORWARD: { Stop } = {
	{ icon = "layout-template", title = "App ideas", from = "Earlier Chats" },
	{ icon = "message-circle", title = "Run a factory of agents", from = "Example" },
}
local HERE: Stop = { icon = "sparkles", title = "Examples", from = "Earlier Chats" }

local function lights(): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.row { gap = "small", shrink = false, align = "center", style = { padding = { 0, 14, 0, 0 } }, dot "#ff5f57", dot "#febc2e", dot "#28c840" }
end

local function button(icon: string, tooltip: string, active: boolean?): any
	return icon_button { icon = icon, size = "small", tooltip = tooltip, active = active, msg = "x" }
end

local function line(stop: Stop, here: boolean?): any
	return ui.row {
		class = "menu-item", align = "center",
		style = if here then { background = "accent/12" } else nil,
		ui.icon { name = stop.icon :: any, class = "menu-icon", tone = if here then "accent" else nil },
		ui.text { stop.title, truncate = true, tone = if here then "accent" else nil },
		ui.spacer(),
		ui.text { if here then "Here" else stop.from, size = "small", tone = if here then "accent" else "muted" },
	}
end

local function heading(words: string, keys: string?): any
	return ui.row { class = "menu-heading", align = "center", ui.text(words), ui.spacer(), keys and kbd { keys = keys } }
end

local function hairline(): any
	return ui.column { class = "menu-separator", ui.divider() }
end

-- One way only, as a browser's.
local function one_way(): any
	local list: { [any]: any } = { gap = "none", heading("Back", "cmd-[") }
	for _, stop in BACK do
		table.insert(list, line(stop))
	end
	return ui.column(list)
end

-- Both ways in one list, with where the user is between them.
local function trail(): any
	local list: { [any]: any } = { gap = "none", heading("Forward", "cmd-]") }
	for at = #FORWARD, 1, -1 do
		table.insert(list, line(FORWARD[at]))
	end
	table.insert(list, line(HERE, true))
	table.insert(list, heading("Back", "cmd-["))
	for _, stop in BACK do
		table.insert(list, line(stop))
	end
	return ui.column(list)
end

local function held(anchor: any, content: any): any
	return ui.popover { open = true, side = "bottom", align = "start", gap = 6, width = 320, content = content, anchor }
end

local function place(icon: string, label: string, picked: boolean?): any
	return ui.row {
		align = "center", gap = "small", height = 30, style = { padding = { 0, 10 }, radius = 8, background = if picked then "secondary" else nil },
		ui.icon { name = icon :: any, size = "small", tone = if picked then "accent" else "muted" }, ui.text { label },
	}
end

local function card(title: string, color: string): any
	return ui.column {
		grow = true, gap = "none", style = { clip = true, border = "all", border_color = "border", radius = 10 },
		ui.row { height = 92, style = { background = color } },
		ui.row { style = { padding = { 9, 11 } }, ui.text { title, size = "small", truncate = true } },
	}
end

local function frame(left: any): any
	return ui.column {
		class = "simple-frame", width = W, height = H, gap = "none",
		ui.row {
			class = "simple-bar", height = 40, shrink = false, align = "center", gap = "small",
			lights(), left,
			ui.spacer(), ui.text { "Earlier Chats", size = "small", tone = "muted" }, ui.spacer(),
			button("layout-grid", "Plugins"), button("calendar-clock", "Schedules"), button("history", "Earlier Chats", true), button("square-pen", "New chat"),
		},
		ui.row {
			grow = true, gap = "none",
			ui.column { width = 48, shrink = false, align = "center", gap = "small", button("message-circle", "Chats", true), button("calendar-clock", "Schedules") },
			ui.row {
				class = "simple-card", grow = true, gap = "none", style = { clip = true },
				ui.column {
					width = 176, shrink = false, gap = "small", style = { padding = 8, border = "right", border_color = "border" },
					place("clock", "Recent"), place("star", "Favorites"), place("bookmark", "Saved UIs"), ui.spacer(), place("sparkles", "Examples", true),
				},
				ui.column {
					grow = true, gap = "normal", style = { padding = 18 },
					ui.text { "Examples", weight = "semibold" },
					ui.row { gap = "normal", card("Plan a weekend in Big Sur", "#d9efe0"), card("Run a factory of agents", "#ece9fb") },
					ui.row { gap = "normal", card("Run an app with agents", "#e4ecfa"), card("Find any chat you had", "#f4ead9") },
				},
			},
		},
	}
end

local function chevrons(menu: any): any
	return ui.row { gap = "none", align = "center", shrink = false, held(button("chevron-left", "Back", true), menu), button("chevron-right", "Forward") }
end

return {
	ask = "back and forward in Simple's title bar, with a long press for the last ten",
	width = W,
	height = H,
	variants = {
		{
			name = "Chevrons", note = "Two quiet icons like the others in the bar. Holding one lists that way only, as Safari does.",
			body = frame(ui.row { gap = "small", align = "center", shrink = false, chevrons(one_way()), button("house", "Home") }),
		},
		{
			name = "Trail", note = "The same icons. Holding either shows one list, both ways, with where you are in it.",
			body = frame(ui.row { gap = "small", align = "center", shrink = false, chevrons(trail()), button("house", "Home") }),
		},
		{
			name = "Capsule", note = "The nav-buttons component: reads as one control, but is the only outlined thing in the bar.",
			body = frame(ui.row { gap = "small", align = "center", shrink = false, held(nav_buttons { small = true }, trail()), button("house", "Home") }),
		},
		{
			name = "Named", note = "Says where Back goes. Takes up to 150 px, and moves Home as the name changes.",
			body = frame(ui.row {
				gap = "small", align = "center", shrink = false,
				held(ui.button { "Favorites", icon = "chevron-left", small = true, variant = "ghost", msg = "x" }, one_way()),
				button("chevron-right", "Forward"), button("house", "Home"),
			}),
		},
	},
}
