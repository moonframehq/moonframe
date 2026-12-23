local bar_chart = use "bar-chart"
local checkbox = use "checkbox"

-- 1: the plan by week. 2: as a calendar, long runs on Saturday. 3: the chat
-- underneath, with race day's list beside the calendar.
local STEP = {step}

local DAYS = { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" }
local LONG = if STEP == 1 then 7 else 6
local WEEKS = {
	{ easy = 4, quick = 3, long = 5 }, { easy = 4, quick = 4, long = 6 },
	{ easy = 5, quick = 4, long = 6 }, { easy = 5, quick = 4, long = 7 },
	{ easy = 5, quick = 5, long = 8 }, { easy = 6, quick = 5, long = 8 },
	{ easy = 5, quick = 5, long = 9 }, { easy = 3, quick = 3, long = 10 },
}
local KINDS = {
	easy = { name = "Easy run", note = "Slow enough to talk", color = "success" },
	quick = { name = "Quicker run", note = "The middle third faster", color = "warning" },
	long = { name = "Long run", note = "Easy, and a little further each week", color = "accent" },
	race = { name = "Race day", note = "10 km", color = "danger" },
}
local RACE = { "Bib and pins", "Shoes you have run in", "Breakfast 3 hours before", "Water, then a warm-up", "Start slower than you want" }

local function runs(week)
	local plan = WEEKS[week]
	local last = week == #WEEKS
	return {
		{ day = 2, kind = "easy", km = plan.easy },
		{ day = 4, kind = "quick", km = plan.quick },
		{ day = if last then 7 else LONG, kind = if last then "race" else "long", km = plan.long },
	}
end

local function weekly(state)
	local buckets = {}
	for week, plan in WEEKS do
		buckets[week] = { label = `W{week}`, values = { plan.easy, plan.quick, plan.long }, msg = { week = week }, dim = week ~= state.week }
	end
	local rows = {}
	for _, run in runs(state.week) do
		local kind, key = KINDS[run.kind], `{state.week}-{run.kind}`
		table.insert(rows, ui.row { align = "center", style = { gap = 16, padding = { 14, 0 }, border = "bottom", border_color = "border" },
			checkbox { checked = state.done[key] == true, msg = { tick = key } },
			ui.row { width = 40, ui.text { DAYS[run.day], tone = "muted" } },
			ui.column { style = { gap = 2 }, ui.text { kind.name, weight = "medium" }, ui.text { kind.note, size = "small", tone = "muted" } },
			ui.spacer(),
			ui.text { `{run.km} km`, size = "large", weight = "semibold" },
		})
	end
	return ui.column { grow = true, scroll = true, style = { padding = 36, gap = 32 },
		ui.column { gap = "small",
			ui.text { "5 km to 10 km", size = "headline", weight = "semibold" },
			ui.text { "Three runs a week for eight weeks", tone = "muted" },
		},
		ui.row { bar_chart { height = 190, bar = 34, grow = true, ticks = 5, max = 20, buckets = buckets, series = {
			{ name = "Easy", tone = "success" }, { name = "Quicker", tone = "warning" }, { name = "Long", tone = "accent" },
		} } },
		ui.column { style = { gap = 6 },
			ui.text { `Week {state.week}`, size = "title", weight = "semibold" },
			table.unpack(rows),
		},
	}
end

local function calendar(state)
	local low = STEP == 3
	local head = { ui.row { width = 28 } }
	for _, day in DAYS do
		table.insert(head, ui.row { grow = true, justify = "center", ui.text { day, size = "small", tone = "muted" } })
	end
	local lines = {}
	for week = 1, #WEEKS do
		local cells = {}
		for _, run in runs(week) do
			cells[run.day] = run
		end
		local line = { ui.row { width = 28, ui.text { tostring(week), size = "small", tone = "muted" } } }
		for day = 1, 7 do
			local run = cells[day]
			local color = run and KINDS[run.kind].color
			local key = run and `{week}-{run.kind}`
			local done = key and state.done[key]
			table.insert(line, ui.row {
				grow = true, height = if low then 34 else 56, align = "center", justify = "center",
				msg = key and { tick = key },
				style = { radius = 10, gap = 6, background = if run then `{color}/{if done or run.kind == "race" then 45 else 16}` else "secondary/50" },
				if done then ui.icon "check" else ui.text { if run then tostring(run.km) else "", weight = "medium" },
			})
		end
		table.insert(lines, ui.row { align = "center", style = { gap = 8 }, table.unpack(line) })
	end
	local keys = {}
	for _, name in { "easy", "quick", "long", "race" } do
		table.insert(keys, ui.row { align = "center", style = { gap = 6 },
			ui.row { width = 9, height = 9, style = { radius = 5, background = KINDS[name].color } },
			ui.text { KINDS[name].name, size = "small", tone = "muted" },
		})
	end
	return ui.column { grow = true, scroll = true, style = { padding = if low then 24 else 32, gap = if low then 14 else 22 },
		ui.row { align = "center", ui.text { "Kilometers a day", size = "title", weight = "semibold" }, ui.spacer(), ui.row { style = { gap = 16 }, table.unpack(keys) } },
		ui.column { style = { gap = 8 }, ui.row { style = { gap = 8 }, table.unpack(head) }, table.unpack(lines) },
	}
end

return mod {
	tab = { title = "10k plan", icon = "footprints", props = if STEP == 3 then { chat = "bottom", height = 250 } else { chat = "right", width = 380 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.week = state.week or 1
		state.done = state.done or {}
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.week then
			state.week = msg.week
		elseif msg.tick then
			state.done[msg.tick] = not state.done[msg.tick] or nil
		end
	end,
	view = function(state, app)
		if STEP == 1 then
			return weekly(state)
		elseif STEP == 2 then
			return calendar(state)
		end
		local list = {}
		for _, item in RACE do
			table.insert(list, checkbox { label = item, checked = state.done[item] == true, msg = { tick = item } })
		end
		return ui.row { grow = true,
			ui.column { grow = true, calendar(state) },
			ui.column { width = 290, style = { padding = 24, gap = 16, border = "left", border_color = "border" },
				ui.text { "Race day", size = "title", weight = "semibold" },
				table.unpack(list),
			},
		}
	end,
}
