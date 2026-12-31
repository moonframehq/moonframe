-- The same catalogue the agent searches on Send. Selecting a suggestion
-- only fills the composer, so the person can change it before sending.
local search = use "search-field"
local pagination = use "pagination"
local segmented = use "segmented"

-- Keep the work per keystroke bounded as more apps are added.
local PAGE = 8
type State = { query: string, focus: boolean, page: number }
type Props = { id: string }

-- Only the picker instance needs an index. Its parent loads this file
-- too, just to mount it. Each state caches the result of `use`.
local function recipes(query: string): { any }
	local catalogue: any = use "app-recipes"
	return catalogue { query = query }
end

local function row(item: any): Element
	return ui.row {
		key = item.id,
		class = "recipe-row",
		align = "center",
		shrink = false,
		gap = "normal",
		msg = { pick = item.id },
		accessibility_label = `Use {item.title} prompt`,
		ui.column {
			grow = true,
			gap = "small",
			ui.text { item.title, weight = "semibold" },
			ui.text { item.prompt, tone = "muted", wrap = true, size = "small" },
		},
		ui.icon { name = "arrow-up-right", tone = "muted" },
	}
end

return component {
	title = "App Ideas",
	category = "Simple",
	icon = "layout-template",
	description = "Searchable starting prompts for apps, ready to edit in a chat.",
	when = "On Simple's Apps page, for a new chat based on a Moonframe app: it hears `back`, `{ go = \"improve\" }` and `{ recipe = prompt }`.",
	props = {
		["id"] = "an id for the search",
	},
	styles = {
		[".recipe-picker"] = { padding = { 6, 16, 12, 16 }, gap = 12 },
		[".recipe-row"] = { padding = { 12, 14 }, radius = 10, background = "card", border = "all", border_color = "border" },
		[".recipe-row:hover"] = { background = "list-hover", border_color = "accent" },
	},
	example = { id = "ideas" },

	init = function(): State
		return { query = "", focus = true, page = 1 }
	end,

	update = function(state: State, msg: any)
		if msg == "back" then
			return state, { { to = "parent", msg = msg } }
		elseif msg == "find" or msg == "blur" then
			state.focus = msg == "find"
		elseif msg == "clear" then
			state.query, state.page = "", 1
		elseif type(msg) == "table" and msg.msg == "query" then
			state.query, state.page = msg.value or "", 1
		elseif type(msg) == "table" and msg.go then
			return state, { { to = "parent", msg = msg } }
		elseif type(msg) == "table" and msg.page then
			state.page = msg.page
		elseif type(msg) == "table" and msg.pick then
			for _, item in recipes(state.query) do
				if item.id == msg.pick then
					return state, { { to = "parent", msg = { recipe = item.prompt } } }
				end
			end
		end
		return state
	end,

	build = function(props: Props, state: State)
		local matches = recipes(state.query)
		local rows: { Element } = {}
		local page = math.clamp(state.page, 1, math.max(1, math.ceil(#matches / PAGE)))
		local first = (page - 1) * PAGE + 1
		for index = first, math.min(page * PAGE, #matches) do
			table.insert(rows, row(matches[index]))
		end
		return ui.column {
			class = "recipe-picker",
			grow = true,
			ui.row {
				align = "center", shrink = false, gap = "small",
				ui.button { "Apps", icon = "arrow-left", variant = "ghost", msg = "back" },
				search {
					id = "recipe-search", icon = true, grow = true, placeholder = "Find an app or describe a task",
					value = state.query, focus = state.focus, change = "query", blur = "blur",
					submit = if matches[first] then { pick = matches[first].id } else nil,
					cancel = if state.query == "" then "back" else "clear",
				},
			},
			ui.row {
				align = "center", shrink = false, gap = "small",
				ui.column {
					grow = true, gap = "small",
					ui.text { "App ideas", size = "large", weight = "semibold" },
					ui.text { "Pick a prompt to edit in a new chat. You decide when to send it.", tone = "muted", size = "small", wrap = true },
				},
				segmented { selected = "new", event = "go", options = { { id = "new", label = "New app" }, { id = "improve", label = "Improve an app" } } },
			},
			if #rows > 0 then ui.column { key = matches[first].id, grow = true, scroll = true, gap = "small", table.unpack(rows) }
				else ui.text { "No matching ideas. Try a different search.", tone = "muted", wrap = true },
			-- Pagination grows to fill a row: straight in this column it would
			-- take half the height from the list.
			#matches > PAGE and ui.row {
				shrink = false,
				pagination { page = page, per_page = PAGE, total = #matches, summary = false, window = 4, ellipsis = false },
			},
		}
	end,
}
