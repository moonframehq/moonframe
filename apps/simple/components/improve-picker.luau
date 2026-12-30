-- Ideas for an app the user already made: pick the app, then a change. It goes
-- in the box of the app's own chat, or of a new one beside a saved UI, to edit
-- and send.

local app_card = use "app-card"
local app_improvements: any = use "app-improvements"
local search = use "search-field"
local segmented = use "segmented"

type App = { id: string, title: string, icon: string?, sketch: any?, chat: any?, saved: string? }
type State = { app: string?, query: string, focus: boolean }
type Props = { apps: { App }, width: number }

local CARD, GAP = 142, 10

local function picked(props: Props, state: State): App?
	for _, app in props.apps do
		if app.id == state.app then
			return app
		end
	end
	return props.apps[1]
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
		return { query = "", focus = true }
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
		for _, one in props.apps do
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
					ui.text { "Pick an app, then a change to edit in its chat. You decide when to send it.", tone = "muted", size = "small", wrap = true },
				},
				segmented { selected = "improve", event = "go", options = { { id = "new", label = "New app" }, { id = "improve", label = "Improve an app" } } },
			},
			-- One line however many there are, so the ideas keep their room.
			#cards > 0 and ui.row { class = "improve-apps", scroll = "x", shrink = false, table.unpack(cards) },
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
