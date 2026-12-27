-- Mockups for Simple's other windows with the main window's top bar.
-- Draw with Simple's look (copy apps/simple/style.luau and components into
-- an empty folder DIR):
--   moonframe --user DIR mockup page design/simple-window-headers/mockups.luau
local icon_button = use "icon-button"
local settings_row = use "settings-row"
local switch = use "switch"

local W, H = 860, 560

local PAGES = {
	{ "General", "settings" }, { "Accounts", "key-round" }, { "Environment", "variable" }, { "Tools", "plug" },
	{ "Chats", "history" }, { "Connections", "link" }, { "Plugins", "layout-dashboard" },
}

local function lights(): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.row { shrink = false, align = "center", style = { gap = 8 }, dot "#ff5f57", dot "#febc2e", dot "#28c840" }
end

local function title(text: string): any
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end

-- A main window's bar: 40 high, its buttons at 14, a quiet title in the middle.
local function bar(props: any): any
	return ui.row {
		height = 40, shrink = false, align = "center", gap = "small",
		style = { padding = { 0, 10, 0, 14 }, border = props.line and "bottom" or nil, border_color = "border" },
		-- As wide as the right side, so the title is in the middle.
		ui.row { width = props.side or 120, shrink = false, align = "center", not props.bare and lights() },
		ui.spacer(), title(props.title), ui.spacer(),
		ui.row { width = props.side or 120, shrink = false, align = "center", justify = "end", gap = "small", table.unpack(props.actions or {}) },
	}
end

local function window(width: number, height: number, ...: any): any
	return ui.column {
		width = width, height = height, shrink = false, gap = "none",
		style = { background = "background", border = "all", border_color = "border", radius = 14, shadow = "0 12px 36px #00000033", clip = true },
		...,
	}
end

local function desk(...: any): any
	return ui.column { grow = true, gap = "none", align = "center", justify = "center", style = { background = "muted-foreground/30" }, ... }
end

local function nav(shown: string): any
	local rows: { any } = {}
	for _, page in PAGES do
		table.insert(rows, ui.row {
			height = 32, shrink = false, align = "center",
			style = { padding = { 0, 10 }, gap = 8, radius = 8, background = if page[1] == shown then "secondary" else nil },
			ui.icon { name = page[2], size = 15, tone = "muted" }, ui.text { page[1] },
		})
	end
	return ui.column { shrink = false, style = { gap = 4 }, table.unpack(rows) }
end

local function general(): any
	return ui.column {
		grow = true, gap = "none", style = { padding = { 12, 24 } },
		settings_row {
			title = "Show in menu bar", description = "Open a new chat window from any app.",
			switch { on = false, msg = "x" },
		},
		settings_row {
			title = "New chat shortcut", description = "Opens a new chat window from any app, while Simple is open.", border = false,
			ui.row {
				width = 180, height = 30, shrink = false, align = "center",
				style = { border = "all", border_color = "border", radius = 8, padding = { 0, 10 } }, ui.text { "Not set", tone = "muted" },
			},
		},
	}
end

local function same(width: number, height: number): any
	return window(width, height,
		bar { title = "Settings", line = true },
		ui.row {
			grow = true, gap = "none", align = "stretch",
			ui.column { width = 180, shrink = false, style = { padding = 12, border = "right", border_color = "border" }, nav "General" },
			general(),
		}
	)
end

local function tall(width: number, height: number): any
	return window(width, height, ui.row {
		grow = true, gap = "none", align = "stretch",
		ui.column {
			width = 190, shrink = false, gap = "none",
			style = { background = "secondary/50", border = "right", border_color = "border" },
			ui.row { height = 40, shrink = false, align = "center", style = { padding = { 0, 14 } }, lights() },
			ui.column { style = { padding = { 4, 12 } }, nav "General" },
		},
		ui.column { grow = true, gap = "none", bar { title = "General", bare = true, side = 30 }, general() },
	})
end

local function pills(width: number, height: number): any
	local row: { any } = {}
	for _, page in PAGES do
		if page[1] == "General" then
			table.insert(row, ui.row { class = "favorite", shrink = false, align = "center", gap = "small", ui.icon { name = page[2], size = "small", tone = "accent" }, ui.text { page[1], size = "small" } })
		else
			table.insert(row, icon_button { icon = page[2], size = "small", tooltip = page[1], msg = "x" })
		end
	end
	return window(width, height,
		ui.row {
			height = 40, shrink = false, align = "center", gap = "small", style = { padding = { 0, 10, 0, 14 } },
			ui.row { width = 76, shrink = false, lights() },
			ui.row { shrink = false, align = "center", style = { gap = 8 }, table.unpack(row) },
			ui.spacer(), title "Settings",
		},
		general()
	)
end

local function plugin(icon: string, name: string, about: string, on: boolean): any
	return ui.row {
		shrink = false, align = "center", style = { gap = 12, padding = { 8, 0 } },
		ui.row { width = 34, height = 34, shrink = false, align = "center", justify = "center", style = { background = "secondary", radius = 9 }, ui.icon { name = icon, size = 17, tone = "accent" } },
		ui.column { grow = true, style = { gap = 2 }, ui.text { name, weight = "medium" }, title(about) },
		if on then switch { on = true, msg = "x" } else ui.button { "Install", small = true, variant = "outline", msg = "x" },
	}
end

local function stop(n: string, name: string, about: string): any
	return ui.row {
		shrink = false, align = "center", style = { gap = 10, padding = 10, background = "secondary/60", radius = 10 },
		ui.text { n, weight = "semibold", tone = "accent" }, ui.column { grow = true, style = { gap = 2 }, ui.text { name, weight = "medium" }, title(about) },
	}
end

local function swatch(name: string, a: string, b: string, on: boolean): any
	return ui.row {
		shrink = false, align = "center", style = { gap = 10, padding = { 7, 10 }, radius = 8, background = if on then "secondary" else nil },
		ui.row { width = 30, height = 18, shrink = false, style = { background = a, radius = 5, border = "all", border_color = "border" } },
		ui.row { width = 18, height = 18, shrink = false, style = { background = b, radius = 5 } },
		ui.text { name }, ui.spacer(), on and ui.icon { name = "check", size = "small", tone = "accent" },
	}
end

local function together(): any
	return ui.column {
		shrink = false, style = { gap = 28 },
		ui.row {
			shrink = false, align = "start", style = { gap = 28 },
			tall(680, 330),
			window(400, 330,
				bar { title = "Themes", line = true, side = 60 },
				ui.column {
					grow = true, style = { gap = 4, padding = 12 },
					swatch("Simple", "#ffffff", "#4f46e5", true), swatch("Paper", "#f7f1e3", "#b4552d", false), swatch("Harbor", "#e6eef5", "#1f6f9f", false),
					swatch("Moss", "#e9f0e4", "#4d7c3a", false), swatch("Midnight", "#14161f", "#8b7bff", false),
				}
			),
		},
		ui.row {
			shrink = false, align = "start", style = { gap = 28 },
			window(540, 330,
				bar { title = "Map the best Christmas lights", line = true, side = 60, actions = { icon_button { icon = "message-circle", size = "small", tooltip = "Back to its chat", msg = "x" } } },
				ui.column { grow = true, style = { gap = 8, padding = 14 }, stop("1", "Harbor Street", "Opens at 5 pm, park on 3rd"), stop("2", "The Old Mill", "Music every half hour"), stop("3", "Garden Lane", "Easiest parking, best after 8 pm") }
			),
			window(540, 330,
				bar { title = "Plugins", line = true, side = 60, actions = { icon_button { icon = "plus", size = "small", tooltip = "Add from a repository", msg = "x" } } },
				ui.column {
					grow = true, style = { gap = 4, padding = { 10, 18 } },
					plugin("cloud-sun", "Weather", "The forecast in the status line", true), plugin("timer", "Focus timer", "Work in short sprints", true),
					plugin("notebook", "Commonplace", "Your notes, linked", false), plugin("chart-line", "Usage", "What your agents cost", false),
				}
			),
		},
	}
end

return {
	ask = "Settings and every other window with the main window's top bar",
	width = W + 80,
	height = H + 80,
	variants = {
		{ name = "Same bar", note = "The main window's bar as it is, across the whole window; the pages start under it.", body = desk(same(W, H)) },
		{ name = "Tall sidebar", note = "The sidebar runs to the top under the window's buttons; the bar names the open page.", body = desk(tall(W, H)) },
		{ name = "Pages in the bar", note = "No sidebar: the pages sit where favorites do. Most room, but icons to learn.", body = desk(pills(W, H)) },
		{ name = "Every window", note = "B for Settings, A's bar for windows without a sidebar.", width = 1190, height = 768, body = desk(together()) },
	},
}
