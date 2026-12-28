-- Worktrees' page in Settings. The `worktrees` mod keeps the look and says it
-- on a topic; this shows it, and tells that mod what to change.

local choice_cards = use "choice-cards"
local settings_row = use "settings-row"
local switch = use "switch"
local worktree_mark = use "worktree-mark"

type Look = { set: string, still: boolean, rail: boolean, counts: boolean, pulls: boolean }
type State = { look: Look }

local SETS = {
	{ id = "dots", title = "Dots" },
	{ id = "solid", title = "Solid" },
	{ id = "outline", title = "Outline" },
	{ id = "tiles", title = "Tiles" },
}

local SWITCHES = {
	{ key = "still", title = "Stop animations", description = "Hold working marks still, with a shape of their own. They also hold still when your computer reduces motion." },
	{ key = "rail", title = "Edge rail", description = "A colored bar at the edge of rows that are working, finished or need you." },
	{ key = "counts", title = "Line counts", description = "Lines added and removed since the last commit." },
	{ key = "pulls", title = "Pull requests", description = "The one a worktree's chat worked on, beside its branch." },
}

local function preview(set: string, still: boolean): Element
	local marks: { Element } = {}
	for _, status in { "working", "blocked", "done", "idle" } do
		table.insert(marks, worktree_mark { set = set, status = status, still = still })
	end
	return ui.row { height = 40, align = "center", justify = "center", gap = "normal", table.unpack(marks) }
end

return mod<<State>> {
	region = "settings",
	title = "Worktrees",
	subscribe = { "worktrees/look" },
	styles = { [".worktrees-settings"] = { padding = { 12, 24 }, gap = 0 } },

	init = function(previous: any)
		return previous or { look = { set = "dots", still = false, rail = false, counts = true, pulls = true } }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "worktrees/look" and msg.value then
			state.look = msg.value
		elseif msg.set then
			return state, { { to = "worktrees", msg = { look = { set = msg.set } } } }
		elseif msg.flip then
			return state, { { to = "worktrees", msg = { look = { [msg.flip] = not (state.look :: any)[msg.flip] } } } }
		end
	end,

	view = function(state)
		local cards: { any } = {}
		for _, set in SETS do
			table.insert(cards, { id = set.id, title = set.title, preview = preview(set.id, state.look.still) })
		end
		local page: { [any]: any } = {
			class = "worktrees-settings",
			grow = true,
			scroll = true,
			settings_row {
				title = "Indicators",
				description = "How a worktree's state is drawn: working, needs you, finished, quiet.",
				stacked = true,
				choice_cards { event = "set", selected = state.look.set, width = 138, options = cards },
			},
		}
		for index, one in SWITCHES do
			table.insert(page, settings_row { title = one.title, description = one.description, border = index < #SWITCHES, switch { on = (state.look :: any)[one.key], msg = { flip = one.key } } })
		end
		return ui.column(page)
	end,
}
