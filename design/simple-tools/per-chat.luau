-- Mockups for: MCP servers switched per chat in Simple, and where the button
-- for it goes. All data is made up; popovers are drawn in place, open.
local chat_box = use "chat-box"
local chat_controls = use "chat-controls"
local icon_button = use "icon-button"
local switch = use "switch"

local SERVERS = {
	{ name = "Linear", icon = "globe", on = true, detail = "23 tools" },
	{ name = "Notion", icon = "globe", on = true, sign_in = true },
	{ name = "Sentry", icon = "globe", on = false, detail = "Off here" },
	{ name = "Playwright", icon = "terminal", on = true, detail = "21 tools" },
}

local CONTROLS = {
	mode = { id = "mode", name = "Mode", send = "mode", kind = "select", current = "default", current_name = "Ask First", choices = {} },
	model = { id = "model", name = "Model", send = "setting", kind = "select", current = "opus", current_name = "Opus 5.6", choices = {} },
	settings = {},
}

local function surface(width: number, items: { any }): any
	return ui.column { class = "floating-chat", width = width, shrink = false, gap = "small", style = { padding = 12 }, table.unpack(items) }
end

local function tools(): any
	local items: { any } = { ui.text { "Tools in this chat", weight = "semibold" } }
	for _, s in SERVERS do
		table.insert(items, ui.row {
			align = "center",
			gap = "small",
			height = 30,
			ui.icon { name = s.icon, size = "small", tone = "muted" },
			ui.text { s.name, truncate = true },
			ui.spacer(),
			if s.sign_in then ui.button { "Sign In", small = true, variant = "outline" } else ui.text { s.detail, size = "small", tone = "muted" },
			switch { on = s.on, small = true },
		})
	end
	table.insert(items, ui.divider {})
	table.insert(items, ui.row { ui.button { "Manage connections…", icon = "settings", small = true, variant = "ghost" }, ui.spacer() })
	return surface(300, items)
end

local function bar(plug: boolean): any
	return ui.row {
		class = "simple-bar",
		height = 40,
		shrink = false,
		align = "center",
		icon_button { icon = "house", size = "small" },
		ui.spacer(),
		ui.text { "Plan the release", size = "small", tone = "muted", truncate = true },
		ui.spacer(),
		icon_button { icon = "star", size = "small" },
		icon_button { icon = "share", size = "small" },
		icon_button { icon = "calendar-clock", size = "small" },
		plug and icon_button { icon = "plug", size = "small", active = true },
		icon_button { icon = "square-pen", size = "small" },
	}
end

local function said(): any
	return ui.column {
		gap = "small",
		style = { padding = { 4, 14 } },
		ui.row { ui.spacer(), ui.text { "What is left for Friday's release?", style = { background = "secondary", radius = 12, padding = { 8, 12 } } } },
		ui.text { "Three issues are open in Linear. Two have a fix in review; the third has no owner yet.", wrap = true },
	}
end

local function box(extra: any): any
	return chat_box {
		field = ui.input { id = "mockup-prompt", value = "", placeholder = "Ask anything, or change this window", grow = true },
		settings = { chat_controls { controls = CONTROLS, compact = true }, extra or false },
		usage = { text = "14.1k / 200k", percent = 7 },
	}
end

local function screen(items: { any }): any
	return ui.column { height = 520, gap = "small", table.unpack(items) }
end

local function foot(items: { any }): any
	return ui.column { gap = "small", shrink = false, style = { padding = { 0, 14, 12, 14 } }, table.unpack(items) }
end

local function plug(label: string): any
	return ui.button { label, icon = "plug", small = true, variant = "ghost", class = "chat-controls-quiet", tooltip = "Tools in this chat: 3 of 4 on" }
end

local function header(): any
	return screen {
		bar(true),
		ui.row { style = { padding = { 0, 14 } }, ui.spacer(), tools() },
		ui.spacer(),
		foot { box(nil) },
	}
end

local function under(): any
	return screen {
		bar(false),
		said(),
		ui.spacer(),
		foot { ui.row { ui.spacer(), tools(), ui.spacer() }, box(plug "3") },
	}
end

local function plus(): any
	local function item(icon: string, label: string, detail: string?, on: boolean?): any
		return ui.row {
			align = "center",
			gap = "small",
			height = 30,
			style = { padding = { 0, 6 }, radius = 6, background = if on then "secondary" else nil },
			ui.icon { name = icon, size = "small", tone = "muted" },
			ui.text(label),
			ui.spacer(),
			detail and ui.text { detail, size = "small", tone = "muted" },
			on ~= nil and ui.icon { name = "chevron-right", size = "small", tone = "muted" },
		}
	end
	return screen {
		bar(false),
		said(),
		ui.spacer(),
		foot {
			ui.row { gap = "small", align = "end", surface(150, { item("paperclip", "Add files"), item("plug", "Tools", "3", true) }), tools() },
			box(nil),
		},
	}
end

local function chips(): any
	local row: { any } = {}
	for _, s in SERVERS do
		if s.on then
			table.insert(row, ui.button { s.name, icon = if s.sign_in then "triangle-alert" else s.icon, small = true, variant = "outline" })
		end
	end
	table.insert(row, icon_button { icon = "plus", size = "small", active = true })
	return screen {
		bar(false),
		said(),
		ui.spacer(),
		foot { ui.row { ui.spacer(), tools() }, ui.row { gap = "small", align = "center", table.unpack(row) }, box(nil) },
	}
end

return {
	ask = "switch MCP servers per chat, and where the button goes",
	width = 460,
	variants = {
		{ name = "Header", note = "Where it is today. Sits among buttons for the app and the window, so its scope is unclear.", body = header },
		{ name = "Under the box", note = "Beside mode and model, which are per chat too. Shows how many are on; opens upward.", body = under },
		{ name = "In the + menu", note = "No new icon. But + takes two clicks to add a file, and nothing shows what is on.", body = plus },
		{ name = "Chips", note = "Names what is on, always. Costs a line in every chat, and wraps with many servers.", body = chips },
	},
}
