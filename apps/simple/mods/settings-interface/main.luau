-- Settings, Interface: which navigation shows on the left (Sidebar), and how
-- the open chats show together (Open chats, the layout). The `chat` provider keeps them, for every window of the
-- app, and takes them from this page (`keepers`), so it is `guarded`. An agent
-- points at one, or asks for it with the shell's `set_navigation` or
-- `set_layout`, which ask the user, as a click of its here does.

local choice_cards = use "choice-cards"
local simple_layout = use "simple-layout"
local simple_navigation = use "simple-navigation"

local function bars(...: number): Element
	local column: { [any]: any } = { class = "interface-bars" }
	for _, width in { ... } do
		table.insert(column, ui.row { class = "interface-bar", width = width, height = 4, shrink = false })
	end
	return ui.column(column)
end

-- The app's window, small, with `side` on its left.
local function preview(side: Element?): Element
	return ui.row { class = "interface-preview", height = 76, gap = "none", align = "stretch", side or ui.row { width = 0 }, ui.row { class = "interface-chat", grow = true } }
end

-- The app's window, small, with a chat for each of `widths`, the last one as
-- wide as is left.
local function chats(...: number): Element
	local row: { [any]: any } = { class = "interface-preview", height = 76, gap = "none", align = "stretch" }
	for _, width in { ... } do
		table.insert(row, ui.row { class = "interface-sheet", width = width, shrink = false })
	end
	table.insert(row, ui.row { class = "interface-chat", grow = true })
	return ui.row(row)
end

type State = { problem: string? }

return mod<<State>> {
	title = "Interface",
	region = "settings",
	order = 1,
	guarded = true,
	agents = { view = "ask" },
	tab = { title = "Interface", icon = "panel-left" },
	styles = {
		[".settings-body"] = { padding = { 20, 24 } },
		[".interface-next"] = { padding = { 14, 0, 0, 0 } },
		[".interface-preview"] = { background = "secondary", border = "all", border_color = "border", radius = 6, clip = true },
		[".interface-chat"] = { background = "background" },
		[".interface-sheet"] = { background = "background", border = "right", border_color = "border" },
		[".interface-bars"] = { padding = 7, gap = 6 },
		[".interface-bar"] = { background = "muted-foreground/50", radius = 2 },
	},

	init = function()
		return { problem = nil }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return state, nil
		elseif msg.navigation or msg.layout then
			state.problem = nil
			return state, { { to = "provider:chat", msg = { interface = { navigation = msg.navigation, layout = msg.layout }, id = "interface" } } }
		elseif msg.reply == "interface" and not msg.ok then
			state.problem = msg.error or "The setting could not be changed."
		end
		return state, nil
	end,

	view = function(state, app)
		local navigation: any = simple_navigation { app = app }
		local options: { any } = {}
		for _, style in navigation.styles do
			local side = if style.id == "none" then nil elseif style.id == "icons" then bars(8, 8, 8, 8) else bars(44, 36, 50, 28, 46)
			table.insert(options, { id = style.id, title = style.title, description = style.about, preview = preview(side), disabled = app.chat == nil })
		end
		local layout: any = simple_layout { app = app }
		local layouts: { any } = {}
		for _, style in layout.styles do
			local drawn = if style.id == "single" then chats() elseif style.id == "stacked" then chats(14, 14, 50, 14) else chats(62, 62)
			table.insert(layouts, { id = style.id, title = style.title, description = style.about, preview = drawn, disabled = app.chat == nil })
		end
		-- One is no choice.
		local several = #layouts > 1
		return ui.column {
			class = "settings-body",
			grow = true,
			scroll = true,
			gap = "normal",
			ui.text { "Sidebar", weight = "semibold" },
			ui.text { "What the left edge of the window shows. A chat may bring its own while it shows; the button at the top left goes back to yours. Plugins add more.", size = "small", tone = "muted", wrap = true },
			choice_cards { options = options, selected = navigation.usual, event = "navigation", width = 190 },
			ui.text { "Open chats", class = "interface-next", weight = "semibold" },
			ui.text {
				if several
					then "How many of your open chats the rest of the window shows. A chat may ask for its own while it is the current one; the button at the top right changes it for that chat."
					else "The rest of the window shows one chat at a time. The plugins Stacked and Beside, in Plugins, show several at once.",
				size = "small",
				tone = "muted",
				wrap = true,
			},
			several and choice_cards { options = layouts, selected = layout.usual, event = "layout", width = 190 },
			state.problem and ui.text { state.problem, size = "small", tone = "warning", wrap = true },
		}
	end,
}
