local bar_chart = use "bar-chart"
local checkbox = use "checkbox"

local VIEW = "weeks"
local GOAL = 10
local WEEKS = 8
local UNIT = "km"
local RACE_LIST = false
local DAY = { easy = 2, quick = 4, long = 7 }

local DAYS = { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" }
local KINDS = {
	easy = { name = "Easy run", note = "Slow enough to talk", color = "success" },
	quick = { name = "Quicker run", note = "The middle third faster", color = "warning" },
	long = { name = "Long run", note = "Easy, and a little further each week", color = "accent" },
	race = { name = "Race day", note = "What it was all for", color = "danger" },
}
local RACE = { "Bib and pins", "Shoes you have run in", "Breakfast 3 hours before", "Water, then a warm-up", "Start slower than you want" }

-- The long run grows from 5 km to just under the race, then the last week rests.
local function runs(week)
	local last = week == WEEKS
	-- Race day is a Sunday, so a run that is on Sundays takes a free day.
	local free = 1
	while free == DAY.easy or free == DAY.quick do
		free += 1
	end
	local part = (week - 1) / math.max(1, WEEKS - 2)
	local function grow(from, to)
		return math.floor(from + (to - from) * part + 0.5)
	end
	return {
		{ day = if last and DAY.easy == 7 then free else DAY.easy, kind = "easy", km = if last then 3 else grow(4, GOAL * 0.55) },
		{ day = if last and DAY.quick == 7 then free else DAY.quick, kind = "quick", km = if last then 3 else grow(3, GOAL * 0.5) },
		{ day = if last then 7 else DAY.long, kind = if last then "race" else "long", km = if last then GOAL else grow(5, GOAL * 0.9) },
	}
end

local function far(km)
	return if UNIT == "km" then km else math.floor(km * 0.6214 * 2 + 0.5) / 2
end

local function weekly(state)
	local buckets = {}
	local top = 0
	for week = 1, WEEKS do
		local values, sum = {}, 0
		for index, run in runs(week) do
			values[index] = far(run.km)
			sum += values[index]
		end
		top = math.max(top, sum)
		buckets[week] = { label = `W{week}`, values = values, msg = { week = week }, dim = week ~= state.week }
	end
	local rows = {}
	for _, run in runs(state.week) do
		local kind, key = KINDS[run.kind], `{state.week}-{run.kind}`
		table.insert(rows, ui.row { align = "center", style = { gap = 16, padding = { 14, 0 }, border = "bottom", border_color = "border" },
			checkbox { checked = state.done[key] == true, msg = { tick = key } },
			ui.row { width = 40, ui.text { DAYS[run.day], tone = "muted" } },
			ui.column { style = { gap = 2 }, ui.text { kind.name, weight = "medium" }, ui.text { kind.note, size = "small", tone = "muted" } },
			ui.spacer(),
			ui.text { `{far(run.km)} {UNIT}`, size = "large", weight = "semibold" },
		})
	end
	return ui.column { grow = true, scroll = true, style = { padding = 36, gap = 32 },
		ui.column { gap = "small",
			ui.text { `{far(5)} {UNIT} to {far(GOAL)} {UNIT}`, size = "headline", weight = "semibold" },
			ui.text { `Three runs a week for {WEEKS} weeks`, tone = "muted" },
		},
		ui.row { bar_chart { height = 190, bar = 34, grow = true, ticks = 5, max = math.ceil(top / 5) * 5, buckets = buckets, series = {
			{ name = "Easy", tone = "success" }, { name = "Quicker", tone = "warning" }, { name = "Long", tone = "accent" },
		} } },
		ui.column { style = { gap = 6 },
			ui.text { `Week {state.week}`, size = "title", weight = "semibold" },
			table.unpack(rows),
		},
	}
end

local function calendar(state)
	local low = RACE_LIST
	local head = { ui.row { width = 28 } }
	for _, day in DAYS do
		table.insert(head, ui.row { grow = true, justify = "center", ui.text { day, size = "small", tone = "muted" } })
	end
	local lines = {}
	for week = 1, WEEKS do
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
				if done then ui.icon "check" else ui.text { if run then tostring(far(run.km)) else "", weight = "medium" },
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
		ui.row { align = "center", ui.text { if UNIT == "km" then "Kilometers a day" else "Miles a day", size = "title", weight = "semibold" }, ui.spacer(), ui.row { style = { gap = 16 }, table.unpack(keys) } },
		ui.column { style = { gap = 8 }, ui.row { style = { gap = 8 }, table.unpack(head) }, table.unpack(lines) },
	}
end

return mod {
	tab = { title = "10k plan", icon = "footprints", props = { chat = "right", width = 380 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.week = math.min(state.week or 1, WEEKS)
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
		local plan = if VIEW == "weeks" then weekly(state) else calendar(state)
		if not RACE_LIST then
			return plan
		end
		local list = {}
		for _, item in RACE do
			table.insert(list, checkbox { label = item, checked = state.done[item] == true, msg = { tick = item } })
		end
		return ui.row { grow = true,
			ui.column { grow = true, plan },
			ui.column { width = 290, style = { padding = 24, gap = 16, border = "left", border_color = "border" },
				ui.text { "Race day", size = "title", weight = "semibold" },
				table.unpack(list),
			},
		}
	end,
}
