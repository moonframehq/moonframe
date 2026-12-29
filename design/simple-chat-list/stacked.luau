-- Mockup of stacked chats (Pistackio's) as a layout plugin.
-- From: a left pane in Simple with the apps at the top and past chats
-- under them, as ChatGPT's. Demo data. Draw with Simple's look (link
-- apps/simple into a throwaway user folder DIR):
--   moonframe --user DIR --profile simple mockup render design/simple-chat-list/mockups.luau
local icon_button = use "icon-button"
local status_dot = use "status-dot"

local W, H = 1080, 700

local APPS = {
	{ icon = "calendar", name = "Calendar" },
	{ icon = "bot", name = "Agents" },
	{ icon = "monitor", name = "VMs", count = "2" },
	{ icon = "git-pull-request", name = "Pull requests", count = "3" },
}

local function muted(text: string): any
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end
local function line(): any
	return ui.row { width = 1, shrink = false, style = { background = "border" } }
end
local function lights(): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.row { gap = "small", shrink = false, align = "center", dot "#ff5f57", dot "#febc2e", dot "#28c840" }
end
local function button(icon: string, active: boolean?): any
	return icon_button { icon = icon, size = "small", active = active, msg = "x" }
end

-- A row of the list: 30 high, an icon or the room of one, a name, its end.
local function row(item: any): any
	return ui.row {
		height = 30, shrink = false, align = "center",
		style = { gap = 9, padding = { 0, 8 }, radius = 7, background = if item.on then "accent/15" else nil },
		ui.row { width = 16, shrink = false, justify = "center", item.icon and ui.icon { name = item.icon, size = "small", tone = if item.on then "accent" else "muted" } },
		ui.row { grow = true, ui.text { item.name, truncate = true, tone = if item.quiet then "muted" else nil, weight = if item.unread then "medium" else nil } },
		item.count and muted(item.count),
		item.word and ui.row { shrink = false, ui.text { item.word, size = "small", style = { color = "danger" } } },
		item.working and status_dot { status = "working", size = "small", spin = true },
		item.unread and ui.row { width = 7, height = 7, shrink = false, style = { background = "accent", radius = 999 } },
	}
end
local function heading(title: string, action: string?): any
	return ui.row { height = 34, shrink = false, align = "center", style = { padding = { 8, 2, 0, 8 } }, muted(title), ui.spacer(), action and button(action) }
end
local function chats(): any
	return ui.column {
		grow = true, style = { gap = 1, clip = true },
		heading "Favorites",
		row { icon = "map", name = "Three days in Lisbon", on = true },
		row { icon = "chart-line", name = "Weekly training plan" },
		heading("Folders", "folder-plus"),
		row { icon = "folder-open", name = "Home" },
		row { name = "Solar panel quotes", unread = true },
		row { name = "Garden watering schedule" },
		row { icon = "folder", name = "Work", count = "6" },
		heading "Recent",
		row { icon = "message-square", name = "Rename the invoices", word = "Permission" },
		row { icon = "message-square", name = "Compare two leases", working = true },
		row { icon = "message-square", name = "Birthday dinner ideas" },
		row { icon = "message-square", name = "Why the Wi-Fi drops" },
		row { icon = "history", name = "All chats…", quiet = true },
	}
end

local function tile(icon: string, on: boolean?): any
	return ui.row { width = 36, height = 36, shrink = false, align = "center", justify = "center", style = { radius = 8, background = if on then "accent/15" else nil }, ui.icon { name = icon :: any, tone = if on then "accent" else "muted" } }
end
local function rail(): any
	local column: { [any]: any } = { width = 48, shrink = false, align = "center", style = { gap = 6, padding = { 0, 6, 8, 6 } }, tile("message-circle", true) }
	for _, app in APPS do
		table.insert(column, tile(app.icon))
	end
	return ui.column(column)
end

-- The chat, the same in every variant.
local function chat(): any
	return ui.column {
		grow = true, gap = "none", style = { background = "background" },
		ui.column {
			grow = true, style = { gap = 16, padding = { 26, 56 } },
			ui.row { shrink = false, justify = "end", ui.row { style = { background = "secondary", radius = 14, padding = { 9, 14 } }, ui.text "Plan three days in Lisbon, mostly on foot" } },
			ui.text { "Your hotel is in Alfama, so day one stays on foot: the castle first, then down to the river before lunch.", wrap = true },
			ui.text { "Day two takes the train to Sintra. Go early, as the palace fills by eleven.", wrap = true },
		},
		ui.column {
			shrink = false, style = { padding = { 0, 40, 20, 40 } },
			ui.row { height = 46, shrink = false, align = "center", style = { background = "card", border = "all", border_color = "border", radius = 14, padding = { 0, 14 } }, muted "Reply…", ui.spacer(), ui.icon { name = "arrow-up", size = "small", tone = "muted" } },
		},
	}
end
local function top(left: any, right: any): any
	return ui.row { height = 40, shrink = false, align = "center", gap = "small", style = { padding = { 0, 10, 0, 14 } }, left, ui.spacer(), muted "Three days in Lisbon", ui.spacer(), right }
end
local function todays_buttons(): any
	return ui.row { shrink = false, gap = "small", button "share", button "history", button "square-pen", button "panel-right" }
end

-- Today's frame: one bar over everything, the icons, then a card.
local function framed(side: any?): any
	return ui.column {
		width = W, height = H, gap = "none", style = { background = "secondary", border = "all", border_color = "border", radius = 12, clip = true },
		top(ui.row { shrink = false, gap = "normal", align = "center", lights(), side and button "panel-left", button "house" }, todays_buttons()),
		ui.row {
			grow = true, gap = "none", align = "stretch",
			rail(),
			ui.row { grow = true, gap = "none", align = "stretch", style = { background = "background", border = "all", border_color = "border", radius = 10, clip = true }, side, side and line(), chat() },
		},
	}
end

-- One pane, in place of the icons, up to the top of the window.
local function paned(head: any, body: any?): any
	return ui.row {
		width = W, height = H, gap = "none", align = "stretch", style = { background = "background", border = "all", border_color = "border", radius = 12, clip = true },
		ui.column {
			width = 256, shrink = false, gap = "none", style = { background = "secondary/50" },
			ui.row { height = 40, shrink = false, align = "center", style = { gap = 2, padding = { 0, 8, 0, 14 } }, lights(), ui.spacer(), button "search", button "panel-left" },
			ui.column { grow = true, gap = "none", style = { padding = { 4, 8, 0, 8 } }, head, body or chats() },
			ui.row { height = 42, shrink = false, align = "center", style = { padding = { 0, 8 }, border = "top", border_color = "border" }, ui.row { grow = true, row { icon = "settings", name = "Settings" } } },
		},
		line(),
		ui.column { grow = true, gap = "none", top(ui.row {}, ui.row { shrink = false, gap = "small", button "share", button "panel-right" }), chat() },
	}
end

local function named(on: string?): any
	local column: { [any]: any } = { shrink = false, style = { gap = 1 }, row { icon = "square-pen", name = "New chat" }, row { icon = "house", name = "Home" } }
	for _, app in APPS do
		table.insert(column, row { icon = app.icon, name = app.name, count = app.count, on = app.name == on })
	end
	return ui.column(column)
end
local function strip(): any
	local tiles: { [any]: any } = { shrink = false, align = "center", style = { gap = 4 }, tile "house" }
	for _, app in APPS do
		table.insert(tiles, tile(app.icon))
	end
	return ui.column { shrink = false, style = { gap = 6 }, ui.row(tiles), row { icon = "square-pen", name = "New chat" } }
end

-- A section's heading once there are several: it folds, and drags to reorder.
local function section(title: string, open: boolean, count: string?, action: string?): any
	return ui.row {
		height = 34, shrink = false, align = "center", style = { gap = 6, padding = { 8, 2, 0, 8 } },
		ui.icon { name = if open then "chevron-down" else "chevron-right", size = "small", tone = "muted" },
		ui.text { title, size = "small", weight = "semibold" }, count and muted(count), ui.spacer(), action and button(action),
	}
end
local function stacked(): any
	return ui.column {
		grow = true, style = { gap = 1, clip = true },
		section("Chats", true, nil, "search"),
		row { icon = "map", name = "Three days in Lisbon", on = true },
		row { icon = "message-square", name = "Rename the invoices", word = "Permission" },
		row { icon = "message-square", name = "Compare two leases", working = true },
		row { icon = "folder", name = "Home", count = "2" },
		row { icon = "history", name = "All chats…", quiet = true },
		section("Worktrees", true, nil, "plus"),
		row { icon = "git-branch", name = "Memory Usage plugin", count = "#845" },
		row { icon = "git-branch", name = "Links lose underscores", working = true },
		section("Notes", false, "4"),
	}
end
local function calendars(): any
	return ui.column {
		grow = true, style = { gap = 1, clip = true },
		heading("Calendars", "plus"),
		row { icon = "square-check", name = "Personal" },
		row { icon = "square-check", name = "Work" },
		row { icon = "square", name = "Holidays", quiet = true },
		heading "Next",
		row { icon = "clock", name = "Dentist", count = "14:30" },
		row { icon = "clock", name = "Dinner with Ana", count = "19:00" },
	}
end

-- A navigation plugin draws the whole left side: this one is as Sheprd's.
local function tree(depth: number, item: any): any
	return ui.row {
		height = 25, shrink = false, align = "center",
		style = { gap = 7, padding = { 0, 8, 0, 8 + depth * 16 }, radius = 6, background = if item.on then "accent/15" else nil },
		item.open ~= nil and ui.icon { name = if item.open then "chevron-down" else "chevron-right", size = "small", tone = "muted" },
		item.status and ui.row { width = 12, shrink = false, justify = "center", status_dot { status = item.status, size = "small", spin = item.status == "working" } },
		item.icon and ui.icon { name = item.icon, size = "small", tone = "muted" },
		ui.row { grow = true, ui.text { item.name, size = "small", truncate = true, weight = if item.open ~= nil or item.on then "semibold" else nil } },
		item.note and muted(item.note),
	}
end
local function agent(status: string, name: string, place: string, word: string, on: boolean?): any
	return ui.row {
		shrink = false, align = "center", style = { gap = 8, padding = { 5, 8 }, radius = 6, background = if on then "accent/15" else nil },
		ui.row { width = 12, shrink = false, justify = "center", status_dot { status = status, size = "small", spin = status == "working" } },
		ui.column { grow = true, style = { gap = 1 }, ui.text { name, size = "small", weight = "medium", truncate = true }, muted(`{place} · {word}`) },
	}
end
local function workspaces(): any
	return ui.row {
		width = W, height = H, gap = "none", align = "stretch", style = { background = "background", border = "all", border_color = "border", radius = 12, clip = true },
		ui.column {
			width = 330, shrink = false, gap = "none", style = { background = "secondary/50" },
			ui.row { height = 40, shrink = false, align = "center", style = { gap = 2, padding = { 0, 8, 0, 14 } }, lights(), ui.spacer(), button "plus", button "panel-left" },
			ui.row {
				grow = true, gap = "none", align = "stretch", rail(), line(),
				ui.column {
					grow = true, gap = "none",
					ui.column {
						grow = true, style = { gap = 1, padding = { 4, 6 }, clip = true },
						heading "Workspaces",
						tree(0, { name = "studio", open = true, icon = "monitor", note = "37%" }),
						tree(1, { name = "sheprd", open = true, icon = "folder" }),
						tree(2, { name = "Links lose underscores", status = "working" }),
						tree(2, { name = "Unsent messages on iOS", status = "done", note = "#2210" }),
						tree(1, { name = "moonframe", open = true, icon = "folder" }),
						tree(2, { name = "Brainstorm a left pane", status = "idle", on = true }),
						tree(2, { name = "Disk space per plugin", status = "blocked" }),
						tree(0, { name = "laptop", open = false, icon = "laptop", note = "7%" }),
					},
					ui.row { height = 1, shrink = false, style = { background = "border" } },
					ui.column {
						shrink = false, style = { gap = 1, padding = { 0, 6, 8, 6 } },
						heading "Agents",
						agent("blocked", "Disk space per plugin", "moonframe", "Permission"),
						agent("working", "Links lose underscores", "sheprd", "Working"),
						agent("done", "Unsent messages on iOS", "sheprd", "Done"),
						agent("idle", "Brainstorm a left pane", "moonframe", "Idle", true),
					},
				},
			},
		},
		line(),
		ui.column { grow = true, gap = "none", top(ui.row {}, ui.row { shrink = false, gap = "small", button "share", button "panel-right" }), chat() },
	}
end

-- Settings: which plugin draws the left side.
local function bars(...: number): any
	local column: { [any]: any } = { grow = true, style = { gap = 6, padding = 8 } }
	for _, width in { ... } do
		table.insert(column, ui.row { width = width, height = 5, shrink = false, style = { background = "muted-foreground/50", radius = 3 } })
	end
	return ui.column(column)
end
local function choice(name: string, note: string, by: string, picture: any, on: boolean?): any
	return ui.column {
		width = 232, shrink = false, style = { gap = 8, padding = 12, radius = 12, background = "card", border = "all", border_color = if on then "accent" else "border" },
		ui.row { height = 108, gap = "none", align = "stretch", style = { background = "background", border = "all", border_color = "border", radius = 8, clip = true }, picture, line(), ui.row { grow = true } },
		ui.row { align = "center", ui.text { name, weight = "semibold" }, ui.spacer(), on and ui.icon { name = "circle-check", size = "small", tone = "accent" } },
		ui.text { note, size = "small", tone = "muted", wrap = true },
		muted(by),
	}
end
local function picker(): any
	local function side(width: number, inside: any): any
		return ui.row { width = width, shrink = false, gap = "none", align = "stretch", style = { background = "secondary" }, inside }
	end
	return ui.column {
		style = { gap = 14, padding = 24, background = "background", border = "all", border_color = "border", radius = 12 },
		ui.text { "Navigation", size = "large", weight = "semibold" },
		ui.text { "What shows on the left of the window. One at a time; switching loses nothing.", tone = "muted", size = "small" },
		ui.row {
			gap = "normal", align = "stretch",
			choice("Icons", "Your apps as icons.", "Comes with Simple", side(24, bars(8, 8, 8, 8))),
			choice("List", "Named apps, chats, sections.", "Comes with Simple", side(84, bars(50, 42, 56, 30, 60, 48, 54)), true),
			choice("Workspaces", "Machines, repositories and agents.", "Plugin", side(112, ui.row { grow = true, gap = "none", ui.row { width = 24, bars(8, 8, 8, 8) }, line(), bars(56, 44, 62, 40, 58, 50) })),
		},
	}
end


-- No titles on them: Moonframe has no turned text yet.
local function spine(_: string, on: boolean?): any
	return ui.column {
		width = 38, shrink = false, align = "center", style = { gap = 10, padding = { 14, 0 }, background = if on then "secondary" else "card", border = "left", border_color = "border" },
		ui.icon { name = "message-square", size = "small", tone = if on then "accent" else "muted" },
	}
end
local function box(): any
	return ui.row { height = 44, shrink = false, align = "center", style = { background = "card", border = "all", border_color = "border", radius = 12, padding = { 0, 12 } }, muted "Reply…", ui.spacer(), ui.icon { name = "arrow-up", size = "small", tone = "muted" } }
end
local function said(text: string): any
	return ui.row { shrink = false, justify = "end", ui.row { style = { background = "secondary", radius = 12, padding = { 8, 12 } }, ui.text { text, size = "small" } } }
end
local function column(width: number?, title: string, ...: any): any
	return ui.column {
		width = width, grow = width == nil, shrink = width == nil, gap = "none", style = { background = "background", clip = true },
		ui.row { height = 42, shrink = false, align = "center", style = { gap = 8, padding = { 0, 14 }, border = "bottom", border_color = "border" }, ui.text { title, weight = "semibold", truncate = true } },
		ui.column { grow = true, style = { gap = 14, padding = 16 }, ... },
		ui.column { shrink = false, style = { padding = { 0, 12, 14, 12 } }, box() },
	}
end
local function tab(title: string, on: boolean?): any
	return ui.row { height = 28, shrink = false, align = "center", style = { gap = 6, padding = { 0, 10 }, radius = 7, background = if on then "secondary" else nil }, ui.text { title, size = "small", tone = if on then nil else "muted" }, on and ui.icon { name = "x", size = "small", tone = "muted" } }
end
local function side(): any
	return ui.column {
		width = 230, shrink = false, gap = "none", style = { background = "secondary/50" },
		ui.row { height = 40, shrink = false, align = "center", style = { padding = { 0, 8, 0, 14 } }, lights(), ui.spacer(), button "panel-left" },
		ui.column { grow = true, style = { gap = 1, padding = { 4, 8 } },
			row { icon = "square-pen", name = "New chat" }, row { icon = "house", name = "Home" }, row { icon = "calendar", name = "Calendar" },
			section("Chats", true, nil, "search"),
			row { icon = "message-square", name = "Why the Moon shows one face", on = true }, row { icon = "map", name = "Three days in Lisbon" }, row { icon = "message-square", name = "Retry with backoff", working = true }, row { icon = "message-square", name = "Fresh pasta for four" },
			section("Worktrees", true, nil, "plus"),
			row { icon = "git-branch", name = "Memory Usage plugin", count = "#845" },
		},
		ui.row { height = 42, shrink = false, align = "center", style = { padding = { 0, 8 }, border = "top", border_color = "border" }, ui.row { grow = true, row { icon = "settings", name = "Settings" } } },
	}
end

return {
	ask = "several chats side by side, as stacked tabs",
	width = W, height = H,
	variants = {
		{ name = "Stacked chats", note = "The List navigation with a layout plugin: open chats slide over each other.", body = ui.row {
			width = W, height = H, gap = "none", align = "stretch", style = { background = "background", border = "all", border_color = "border", radius = 12, clip = true },
			side(), line(),
			ui.column { grow = true, gap = "none",
				ui.row { height = 40, shrink = false, align = "center", style = { gap = 4, padding = { 0, 10 }, border = "bottom", border_color = "border" }, tab "Fresh pasta for four", tab "Retry with backoff", tab "Three days in Lisbon", tab("Why the Moon shows…", true), button "plus", ui.spacer(), button("columns-2", true) },
				ui.row { grow = true, gap = "none", align = "stretch",
					spine "pasta", spine "retry", spine "lisbon",
					column(300, "Three days in Lisbon", said "Three days, mostly on foot", ui.text { "Your hotel is in Alfama, so day one stays on foot: the castle first, then down to the river before lunch.", wrap = true }, ui.text { "Day two takes the train to Sintra.", wrap = true }),
					spine("moon", true),
					column(nil, "Why the Moon shows one face", said "Why do we only see one side?", ui.text { "The Moon is tidally locked: it turns once for every orbit, so the same side always faces us.", wrap = true }, ui.text { "We still see 59% of it over time, as it wobbles a little.", wrap = true }),
				},
			},
		} },
	},
}
