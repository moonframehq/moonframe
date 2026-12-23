local board_card = use "board-card"
local checkbox = use "checkbox"
local kanban_column = use "kanban-column"

-- 1: a board. 2: the same tasks as a list, soonest first.
local STEP = 1
-- In the app an example runs confined, and nothing is dragged out of such a
-- window: a click moves a card on. The website's build turns this on.
local DRAGS = false

local COLUMNS = {
	{ id = "todo", title = "To do", color = "#e3814f" },
	{ id = "doing", title = "Under way", color = "#5b8def" },
	{ id = "done", title = "Done", color = "#3fae6a" },
}
local TASKS = {
	{ id = "van", at = "todo", title = "Book the van", subtitle = "Weekends fill up first", date = "By Feb 14", owner = "AL", labels = { { label = "First", color = "#e3814f" } } },
	{ id = "post", at = "todo", title = "Redirect the post", date = "By Feb 28", owner = "SO" },
	{ id = "power", at = "todo", title = "Switch power and internet", subtitle = "Both homes, for one day", date = "By Mar 1", owner = "AL" },
	{ id = "bed", at = "todo", title = "A cot for the first night", date = "By Mar 12", owner = "SO" },
	{ id = "boxes", at = "doing", title = "Pack the books", subtitle = "The ones you won’t miss first", date = "By Feb 21", owner = "SO" },
	{ id = "sofa", at = "doing", title = "Sell the old sofa", subtitle = "Photos in daylight sell it", date = "By Mar 1", owner = "AL" },
	{ id = "nursery", at = "doing", title = "Tell the nursery", date = "By Feb 10", owner = "SO" },
	{ id = "lease", at = "done", title = "Sign the lease", owner = "AL" },
	{ id = "notice", at = "done", title = "Give notice here", owner = "SO" },
}
local PEOPLE = { AL = "#8b7cf6", SO = "#22a99a" }

local ORDER = { "nursery", "van", "boxes", "post", "power", "sofa", "bed", "lease", "notice" }
local NAMES = { AL = "Alex", SO = "Sofia" }

local function dated(at)
	local byid, rows = {}, {}
	for _, task in TASKS do
		byid[task.id] = task
	end
	for _, id in ORDER do
		local task = byid[id]
		local done = (at[id] or task.at) == "done"
		table.insert(rows, ui.row { align = "center", style = { gap = 16, padding = { 11, 0 }, border = "bottom", border_color = "border" },
			checkbox { checked = done, msg = { tick = id, done = not done } },
			ui.row { width = 80, ui.text { task.date or "", tone = "muted" } },
			ui.text { task.title, weight = "medium", tone = if done then "muted" else nil },
			ui.spacer(),
			ui.text { NAMES[task.owner], size = "small", tone = "muted" },
		})
	end
	return ui.column { style = { gap = 0 }, table.unpack(rows) }
end

-- Where a click takes a card: the next column, and from the last the first.
local function after(at)
	return if at == "todo" then "doing" elseif at == "doing" then "done" else "todo"
end

return mod {
	tab = { title = "The move", icon = "truck", props = { chat = "left", width = 350 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.at = state.at or {}
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.drop and msg.phase == "drop" and msg.carry then
			state.at[msg.carry.task] = msg.drop
		elseif type(msg) == "table" and msg.tick then
			state.at[msg.tick] = if msg.done then "done" else "todo"
		elseif type(msg) == "table" and msg.on then
			state.at[msg.on] = after(msg.from)
		end
	end,
	view = function(state, app)
		local columns, done = {}, 0
		for _, column in COLUMNS do
			local cards = {}
			for _, task in TASKS do
				if (state.at[task.id] or task.at) == column.id then
					table.insert(cards, board_card {
						title = task.title, subtitle = task.subtitle, date = task.date, labels = task.labels,
						owner = task.owner, owner_color = PEOPLE[task.owner],
						msg = if DRAGS then nil else { on = task.id, from = column.id }, carry = if DRAGS then { task = task.id } else nil,
					})
				end
			end
			if column.id == "done" then
				done = #cards
			end
			table.insert(columns, kanban_column {
				title = column.title, color = column.color, count = #cards, width = 244, accept = if DRAGS then { drop = column.id } else nil,
				table.unpack(cards),
			})
		end
		return ui.column { grow = true, scroll = true, style = { padding = 24, gap = 22 },
			ui.row { align = "end",
				ui.column { style = { gap = 4 },
					ui.text { "Moving on March 13", size = "headline", weight = "semibold" },
					ui.text { if STEP == 1 then (if DRAGS then "Drag a card as things get done" else "Click a card to move it on") else "Soonest first", tone = "muted" },
				},
				ui.spacer(),
				ui.text { `{done} of {#TASKS} done`, size = "large", weight = "medium" },
			},
			if STEP == 1 then ui.row { align = "start", style = { gap = 12 }, table.unpack(columns) } else dated(state.at),
		}
	end,
}
