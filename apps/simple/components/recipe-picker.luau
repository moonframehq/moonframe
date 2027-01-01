-- The same catalogue the agent searches on Send. Selecting a suggestion
-- only fills the composer, so the person can change it before sending.
local recipe_preview = use "recipe-preview"
local search = use "search-field"
local segmented = use "segmented"

-- Load ideas in batches as the list scrolls so per-keystroke work stays bounded.
local BATCH = 12
type State = { query: string, focus: boolean, shown: number, seq: number }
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
		recipe_preview { id = item.id },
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
		[".recipe-row"] = { padding = { 10, 14, 10, 10 }, radius = 10, background = "card", border = "all", border_color = "border" },
		[".recipe-row:hover"] = { background = "list-hover", border_color = "accent" },
	},
	example = { id = "ideas" },

	init = function(): State
		return { query = "", focus = true, shown = BATCH, seq = 0 }
	end,

	update = function(state: State, msg: any)
		if msg == "back" then
			return state, { { to = "parent", msg = msg } }
		elseif msg == "find" or msg == "blur" then
			state.focus = msg == "find"
		elseif msg == "clear" then
			state.query, state.shown, state.seq = "", BATCH, state.seq + 1
		elseif msg == "more" then
			local total = #recipes(state.query)
			if state.shown >= total then
				return nil, nil
			end
			state.shown = math.min(total, state.shown + BATCH)
		elseif type(msg) == "table" and msg.msg == "query" then
			state.query, state.shown, state.seq = msg.value or "", BATCH, state.seq + 1
		elseif type(msg) == "table" and msg.go then
			return state, { { to = "parent", msg = msg } }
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
		local count = math.min(#matches, state.shown)
		return ui.column {
			class = "recipe-picker",
			grow = true,
			ui.row {
				align = "center", shrink = false, gap = "small",
				ui.button { "Apps", icon = "arrow-left", variant = "ghost", msg = "back" },
				search {
					id = "recipe-search", icon = true, grow = true, placeholder = "Find an app or describe a task",
					value = state.query, focus = state.focus, change = "query", blur = "blur",
					submit = if matches[1] then { pick = matches[1].id } else nil,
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
			if count > 0 then ui.list {
				id = "ideas-list",
				grow = true,
				gap = "small",
				count = count,
				row_height = { estimate = 92 },
				reach_end = if count < #matches then "more" else nil,
				scroll_to = if state.seq > 0 then { row = 1, seq = state.seq } else nil,
				row = function(index: number)
					return row(matches[index])
				end,
			} else ui.text { "No matching ideas. Try a different search.", tone = "muted", wrap = true },
		}
	end,
}
