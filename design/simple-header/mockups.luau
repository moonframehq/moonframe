-- Mockups for plugins' icons in Simple's header, and what holds those that
-- don't fit. Draw with Simple's look (copy apps/simple/style.luau into an
-- empty folder DIR):
--   moonframe --user DIR mockup render design/simple-header/mockups.luau
local icon_button = use "icon-button"
local menu = use "menu"

local W, H = 760, 400

type Plugin = { id: string, icon: string, name: string, detail: string?, dot: boolean? }

-- Memories and Schedules ship with Simple; the others are made up.
local PLUGINS: { Plugin } = {
	{ id = "memories", icon = "brain", name = "Memories", detail = "2 to review", dot = true },
	{ id = "schedules", icon = "calendar-clock", name = "Schedules", detail = "Next at 9:00" },
	{ id = "usage", icon = "gauge", name = "Usage", detail = "62%" },
	{ id = "translate", icon = "globe", name = "Translate" },
	{ id = "snippets", icon = "code", name = "Snippets", detail = "1 new", dot = true },
}

local function some(first: number, last: number): { Plugin }
	return table.move(PLUGINS, first, last, 1, {})
end

local function button(icon: string, tooltip: string, dot: boolean?, active: boolean?): any
	return ui.row {
		gap = "none", shrink = false,
		icon_button { icon = icon, size = "small", tooltip = tooltip, active = active, msg = "x" },
		dot and ui.row { float = { top = 3, right = 3 }, width = 7, height = 7, style = { background = "accent", radius = 999 } },
	}
end

local function icons(plugins: { Plugin }): any
	local row: { [any]: any } = { gap = "small", align = "center", shrink = false }
	for _, plugin in plugins do
		table.insert(row, button(plugin.icon, plugin.name, plugin.dot))
	end
	return ui.row(row)
end

local function hairline(): any
	return ui.row { width = 1, height = 16, shrink = false, style = { background = "border" } }
end

local function lights(): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.row { gap = "small", shrink = false, align = "center", style = { padding = { 0, 8, 0, 0 } }, dot "#ff5f57", dot "#febc2e", dot "#28c840" }
end

-- What stays Simple's own: this chat's buttons, then the app's.
local function chat_buttons(): any
	return ui.row { gap = "small", align = "center", shrink = false, button("bookmark", "Save this UI"), button("star", "Favorite"), button("share", "Share") }
end
local function app_buttons(): any
	return ui.row { gap = "small", align = "center", shrink = false, button("plug", "Tools"), button("history", "Earlier Chats"), button("square-pen", "New chat"), button("panel-right", "Show the panel") }
end

local function opened(anchor: any, width: number, align: string, content: any): any
	return ui.popover { open = true, side = "bottom", align = align :: any, gap = 6, width = width, content = content, anchor }
end

local function rows(plugins: { Plugin }, heading: string): any
	local items: { any } = { { heading = heading } }
	for _, plugin in plugins do
		table.insert(items, { id = plugin.id, icon = plugin.icon, label = plugin.name, detail = plugin.detail })
	end
	table.insert(items, "separator")
	table.insert(items, { id = "arrange", icon = "settings-2", label = "Choose What Shows…" })
	table.insert(items, { id = "manage", icon = "settings", label = "Manage Plugins…" })
	return menu { items = items }
end

-- Every plugin, each with a pin that says whether it is in the header.
local function pinned(shown: { [string]: boolean }): any
	local list: { [any]: any } = { gap = "none", style = { padding = 4 }, ui.row { class = "menu-heading", ui.text "Plugins" } }
	for _, plugin in PLUGINS do
		table.insert(list, ui.row {
			class = "menu-item", align = "center",
			ui.icon { name = plugin.icon :: any, class = "menu-icon" },
			ui.text { plugin.name },
			ui.spacer(),
			plugin.detail and ui.text { plugin.detail, size = "small", tone = if plugin.dot then "accent" else "muted" },
			icon_button { icon = "pin", size = "small", tooltip = "Keep in the header", active = shown[plugin.id] == true, msg = "x" },
		})
	end
	table.insert(list, ui.column { class = "menu-separator", ui.divider() })
	table.insert(list, ui.row { class = "menu-item", align = "center", ui.icon { name = "settings", class = "menu-icon" }, ui.text "Manage Plugins…" })
	return ui.column(list)
end

local function frame(left: any, right: any): any
	return ui.column {
		width = W, height = H, gap = "none", style = { background = "background" },
		ui.row {
			class = "simple-bar", state = "joined", height = 40, shrink = false, align = "center", gap = "small",
			lights(), button("house", "Home"), left,
			ui.spacer(), ui.text { "Three days in Lisbon", size = "small", tone = "muted", truncate = true }, ui.spacer(),
			right,
		},
		ui.column {
			grow = true, gap = "normal", style = { padding = 18 },
			ui.row { ui.row { style = { background = "secondary", radius = 12, padding = { 8, 12 } }, ui.text { "Plan three days in Lisbon", size = "small" } } },
			ui.column { width = 340, ui.text { "Start in Alfama while it is quiet, then take tram 28 up to Graça for the view.", size = "small", wrap = true } },
			ui.spacer(),
			ui.row {
				shrink = false, align = "center", style = { border = "all", border_color = "border", radius = 14, padding = { 10, 12 } },
				ui.text { "Ask anything", size = "small", tone = "muted" }, ui.spacer(), ui.icon { name = "arrow-up", size = "small", tone = "muted" },
			},
		},
	}
end

return {
	ask = "plugins' icons in Simple's header, with an overflow menu",
	width = W,
	height = H,
	variants = {
		{
			name = "Now",
			note = "Today's header: the brain and the clock are built in, among Simple's own buttons.",
			body = frame(nil, ui.row { gap = "small", align = "center", shrink = false, chat_buttons(), button("brain", "Memories", true), button("calendar-clock", "Schedules"), app_buttons() }),
		},
		{
			name = "In line",
			note = "Up to three plugins between two hairlines, then a menu with the rest. Nearest to today; the fullest header.",
			body = frame(nil, ui.row {
				gap = "small", align = "center", shrink = false,
				chat_buttons(), hairline(), icons(some(1, 3)),
				opened(button("ellipsis", "More plugins", true, true), 240, "end", rows(some(4, 5), "More plugins")),
				hairline(), app_buttons(),
			}),
		},
		{
			name = "One button",
			note = "One plugins button with everything in it; only what is pinned gets an icon. Calmest; the others are a click further.",
			body = frame(nil, ui.row {
				gap = "small", align = "center", shrink = false,
				chat_buttons(), icons(some(1, 1)),
				opened(button("layout-grid", "Plugins", true, true), 290, "end", pinned { memories = true }),
				app_buttons(),
			}),
		},
		{
			name = "On the left",
			note = "Plugins beside Home, Simple's buttons on the right. The clearest split; takes the title's room in a narrow window.",
			body = frame(
				ui.row {
					gap = "small", align = "center", shrink = false,
					hairline(), icons(some(1, 3)),
					opened(button("chevron-down", "More plugins", true, true), 240, "start", rows(some(4, 5), "More plugins")),
				},
				ui.row { gap = "small", align = "center", shrink = false, chat_buttons(), app_buttons() }
			),
		},
	},
}
