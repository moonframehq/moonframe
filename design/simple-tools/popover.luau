-- Mockups for: the plug button's popover in Simple, once adding a server
-- lives in Settings, Connections. All data is made up.
local icon_button = use "icon-button"
local switch = use "switch"

local SERVERS = {
	{ name = "Linear", target = "https://mcp.linear.app", icon = "globe", on = true, detail = "23 tools", tone = "success" },
	{ name = "Notion", target = "https://mcp.notion.com", icon = "globe", on = true, sign_in = true },
	{ name = "Sentry", target = "https://mcp.sentry.dev", icon = "globe", on = true, detail = "16 tools", tone = "success" },
	{ name = "Playwright", target = "npx @playwright/mcp", icon = "terminal", on = false, detail = "Off", tone = "muted" },
}

-- The popover's own surface, under the button that opens it.
local function panel(items: { any }): any
	return ui.column {
		gap = "small",
		ui.row { ui.spacer(), icon_button { icon = "plug", size = "small", active = true } },
		ui.column { class = "floating-chat", style = { padding = 14 }, gap = "small", table.unpack(items) },
	}
end

local function small(text: string): any
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function sign_in(): any
	return ui.button { "Sign In", small = true, variant = "outline" }
end

local function manage(): any
	return ui.row { ui.button { "Manage connections…", icon = "settings", small = true, variant = "ghost" }, ui.spacer() }
end

local function row(items: { any }): any
	return ui.row { align = "center", gap = "small", style = { padding = { 6, 4 } }, table.unpack(items) }
end

local function now(): any
	local rows: { any } = {}
	for _, s in SERVERS do
		table.insert(rows, row {
			ui.icon { name = s.icon, size = "small", tone = "muted" },
			ui.column { grow = true, gap = "none", ui.text { s.name, truncate = true }, ui.text { s.target, size = "small", tone = "muted", truncate = true } },
			if s.sign_in then sign_in() else ui.text { s.detail, size = "small", tone = s.tone },
			switch { on = s.on, small = true },
			icon_button { icon = "trash-2", size = "small" },
		})
	end
	return panel {
		ui.text { "Tools", weight = "semibold" },
		small "MCP servers every chat can use, here and in Sheprd. A chat already running may need starting again to see a new one.",
		ui.column { gap = "none", table.unpack(rows) },
		ui.text { "Add a server", size = "small", weight = "medium", tone = "muted" },
		ui.row { gap = "small", ui.button { "Browser MCP", small = true, variant = "outline" } },
		ui.row {
			gap = "small",
			align = "center",
			ui.input { id = "mockup-target", grow = true, value = "", placeholder = "https://… or a command" },
			ui.button { "Add", small = true, variant = "primary", disabled = true },
		},
	}
end

local function switches(): any
	local rows: { any } = {}
	for _, s in SERVERS do
		table.insert(rows, row {
			ui.icon { name = s.icon, size = "small", tone = "muted" },
			ui.text { s.name, truncate = true },
			ui.spacer(),
			if s.sign_in then sign_in() else ui.text { s.detail, size = "small", tone = "muted" },
			switch { on = s.on, small = true },
		})
	end
	return panel {
		ui.row { align = "center", ui.text { "Tools", weight = "semibold" }, ui.spacer(), small "For all chats" },
		ui.column { gap = "none", table.unpack(rows) },
		ui.divider {},
		manage(),
	}
end

local function grouped(): any
	local function group(title: string, on: boolean): any
		local rows: { any } = {}
		for _, s in SERVERS do
			if s.on == on then
				table.insert(rows, row {
					ui.column {
						grow = true,
						gap = "none",
						ui.text { s.name, truncate = true },
						s.sign_in and ui.text { "Needs sign-in", size = "small", tone = "warning" },
						on and not s.sign_in and small(s.detail),
					},
					s.sign_in and sign_in(),
					switch { on = s.on, small = true },
				})
			end
		end
		return ui.column { gap = "none", ui.text { title, size = "small", weight = "medium", tone = "muted" }, table.unpack(rows) }
	end
	return panel {
		group("On for all chats", true),
		ui.divider {},
		group("Off", false),
		ui.divider {},
		manage(),
	}
end

local function this_chat(): any
	local rows: { any } = {}
	for i, s in SERVERS do
		local off_here = i == 3
		table.insert(rows, row {
			ui.icon { name = s.icon, size = "small", tone = "muted" },
			ui.text { s.name, truncate = true },
			ui.spacer(),
			if s.sign_in then sign_in() elseif off_here then small "Off here" elseif not s.on then small "Off everywhere" else small(s.detail),
			switch { on = s.on and not off_here, small = true, disabled = not s.on },
		})
	end
	return panel {
		ui.text { "Tools in this chat", weight = "semibold" },
		ui.column { gap = "none", table.unpack(rows) },
		small "Other chats keep their own. New chats start with everything on in Settings.",
		ui.divider {},
		manage(),
	}
end

return {
	ask = "Simple's plug popover, with adding moved to Settings",
	width = 380,
	variants = {
		{ name = "Now", note = "Today's popover, for comparison: list, remove and add in one.", body = now },
		{ name = "Switches", note = "One line per server. Shortest; addresses and Remove are only in Settings.", body = switches },
		{ name = "On first", note = "What is on, then what is off. Answers 'what is enabled' fastest; rows move when switched.", body = grouped },
		{ name = "This chat", note = "Switches for this chat only. The clearest meaning in a chat's header, but needs per-chat support built.", body = this_chat },
	},
}
