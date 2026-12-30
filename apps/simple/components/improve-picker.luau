-- Ideas for an app the user already made: pick the app, then a change. It goes
-- in the box of the app's own chat, or of a new one beside a saved UI, to edit
-- and send.

local app_card = use "app-card"
local app_improvements: any = use "app-improvements"
local icon_button = use "icon-button"
local search = use "search-field"
local segmented = use "segmented"

type App = { id: string, title: string, icon: string?, sketch: any?, chat: any?, saved: string? }
-- `page`: which of the lines of apps shows, from 0.
type State = { app: string?, query: string, focus: boolean, page: number }
type Props = { apps: { App }, width: number }

local CARD, GAP = 142, 10
-- What is beside a line of apps: the padding, and the buttons to the others.
local EDGES = 2 * 16 + 2 * 38

local function picked(props: Props, state: State): App?
	for _, app in props.apps do
		if app.id == state.app then
			return app
		end
	end
	return props.apps[1]
end

-- How many apps are on a line, and the last of the lines.
local function lines_of(props: Props): (number, number)
	local across = math.max(1, math.floor((props.width - EDGES + GAP) / (CARD + GAP)))
	return across, math.max(0, math.ceil(#props.apps / across) - 1)
end

local function ask(app: App, text: string): any
	return { to = "parent", msg = { improve = { text = text, chat = app.chat, saved = app.saved } } }
end

return component {
	title = "Improve Picker",
	category = "Simple",
	icon = "wand-sparkles",
	description = "The user's own apps, and ideas for changing the one picked.",
	when = "Simple's `apps-page` only: it hears `back`, `{ go = \"new\" }` and `{ improve = { text, chat?, saved? } }`.",
	props = {
		["apps"] = "the apps to pick from, each with the `chat` that made it or the `saved` UI's id",
		["width"] = "what it has to fill",
	},
	styles = {
		[".improve-picker"] = { padding = { 6, 16, 12, 16 }, gap = 12 },
		[".improve-apps"] = { gap = GAP },
	},
	example = { width = 640, apps = { { id = "saved-1", title = "Lisbon trip", icon = "map", saved = "saved-1" } } },

	init = function(): State
		return { query = "", focus = true, page = 0 }
	end,

	update = function(state: State, msg: any, props: Props)
		local kind = if type(msg) == "table" then msg.msg else msg
		if msg == "back" then
			return state, { { to = "parent", msg = msg } }
		elseif msg == "find" or msg == "blur" then
			state.focus = msg == "find"
		elseif msg == "clear" then
			state.query = ""
		elseif type(msg) ~= "table" then
			return state
		elseif kind == "query" then
			state.query = msg.value or ""
		elseif msg.go then
			return state, { { to = "parent", msg = msg } }
		elseif msg.app then
			state.app = msg.app
		elseif msg.turn then
			local _, last = lines_of(props)
			state.page = math.clamp(math.min(state.page, last) + msg.turn, 0, last)
		elseif msg.idea or msg.own then
			local app = picked(props, state)
			if not app then
				return state
			elseif msg.own then
				return state, { ask(app, state.query) }
			end
			for _, idea in app_improvements { name = app.title, query = state.query } do
				if idea.id == msg.idea then
					return state, { ask(app, idea.prompt) }
				end
			end
		end
		return state
	end,

	build = function(props: Props, state: State)
		local app = picked(props, state)
		local ideas: { any } = if app then app_improvements { name = app.title, query = state.query } else {}
		local rows: { Element } = {}
		for _, idea in ideas do
			table.insert(rows, ui.row {
				key = idea.id,
				class = "recipe-row",
				align = "center",
				shrink = false,
				gap = "normal",
				msg = { idea = idea.id },
				accessibility_label = `Use {idea.title} prompt`,
				ui.icon { name = idea.icon :: any, tone = "muted" },
				ui.column {
					grow = true,
					gap = "small",
					ui.text { idea.title, weight = "semibold" },
					ui.text { idea.prompt, tone = "muted", wrap = true, size = "small" },
				},
				ui.icon { name = "arrow-up-right", tone = "muted" },
			})
		end
		-- What was typed is a change of its own.
		local own = app ~= nil and string.find(state.query, "%S") ~= nil
		if own then
			table.insert(rows, ui.row {
				key = "own",
				class = "recipe-row",
				align = "center",
				shrink = false,
				gap = "normal",
				msg = { own = true },
				ui.icon { name = "pencil", tone = "accent" },
				ui.text { `Ask for “{state.query}”`, weight = "semibold", truncate = true },
				ui.spacer(),
				ui.icon { name = "arrow-up-right", tone = "muted" },
			})
		end
		local cards: { Element } = {}
		-- Only the line that shows: each card has a picture, and this draws again
		-- with each letter typed.
		local across, last = lines_of(props)
		local page = math.min(state.page, last)
		for at = page * across + 1, math.min((page + 1) * across, #props.apps) do
			local one = props.apps[at]
			table.insert(cards, app_card { id = one.id, title = one.title, icon = one.icon, sketch = one.sketch, width = CARD, selected = app ~= nil and one.id == app.id, msg = { app = one.id } })
		end
		return ui.column {
			class = "improve-picker",
			grow = true,
			ui.row {
				align = "center",
				shrink = false,
				gap = "small",
				ui.button { "Apps", icon = "arrow-left", variant = "ghost", msg = "back" },
				search {
					id = "improve-search", icon = true, grow = true, placeholder = "Find an idea or describe a change",
					value = state.query, focus = state.focus, change = "query", blur = "blur",
					submit = if ideas[1] then { idea = ideas[1].id } elseif own then { own = true } else nil,
					cancel = if state.query == "" then "back" else "clear",
				},
			},
			ui.row {
				align = "center",
				shrink = false,
				gap = "small",
				ui.column {
					grow = true,
					gap = "small",
					ui.text { "App ideas", size = "large", weight = "semibold" },
					-- Named here too: its card may be on another line.
					ui.text {
						if app then `Changing “{app.title}”. Pick a change to edit in its chat. You decide when to send it.` else "Changes to an app you made are edited in its chat. You decide when to send them.",
						tone = "muted", size = "small", wrap = true,
					},
				},
				segmented { selected = "improve", event = "go", options = { { id = "new", label = "New app" }, { id = "improve", label = "Improve an app" } } },
			},
			-- One line however many there are, so the ideas keep their room.
			#cards > 0 and ui.row {
				shrink = false,
				align = "center",
				gap = "small",
				last > 0 and icon_button { icon = "chevron-left", tooltip = "Previous apps", disabled = page == 0, msg = { turn = -1 } },
				ui.row { class = "improve-apps", grow = true, shrink = false, table.unpack(cards) },
				last > 0 and icon_button { icon = "chevron-right", tooltip = "More apps", disabled = page == last, msg = { turn = 1 } },
			},
			if #rows > 0
				then ui.column { key = `ideas-{if app then app.id else ""}`, grow = true, scroll = true, gap = "small", table.unpack(rows) }
				else ui.column {
					grow = true,
					align = "center",
					gap = "small",
					style = { padding = { 40, 40 } },
					ui.text { "No app to improve yet", tone = "muted" },
					ui.text { "Start one, or save a chat's window with its bookmark. It will be here.", size = "small", tone = "muted", wrap = true },
					ui.button { "Start a new app", icon = "layout-template", small = true, msg = { go = "new" } },
				},
		}
	end,
}
