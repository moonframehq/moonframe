local heat_grid = use "heat-grid"
local task_check = use "task-check"

local DAYS = { "M", "T", "W", "T", "F", "S", "S" }
local TODAY = 4
local HABITS = {
	{ id = "walk", name = "Walk", icon = "footprints", goal = "30 minutes", streak = 12, week = { 1, 1, 1, 0, 1, 1, 1 } },
	{ id = "read", name = "Read", icon = "book-open", goal = "20 pages", streak = 5, week = { 1, 1, 1, 1, 0, 1, 1 } },
	{ id = "water", name = "Drink water", icon = "droplets", goal = "8 glasses", streak = 2, week = { 0, 1, 1, 0, 1, 1, 0 } },
	{ id = "guitar", name = "Guitar", icon = "music", goal = "15 minutes", streak = 0, week = { 1, 1, 0, 0, 1, 0, 0 } },
	{ id = "sleep", name = "In bed by 11", icon = "moon", goal = "Every night", streak = 3, week = { 1, 1, 1, 0, 1, 1, 1 } },
}
local PAST = {
	{ 1, 0, 2, 1, 0, 2, 1 }, { 2, 1, 0, 2, 1, 3, 2 }, { 1, 2, 2, 0, 3, 1, 2 }, { 2, 3, 1, 2, 2, 0, 3 },
	{ 3, 2, 2, 3, 1, 2, 2 }, { 2, 3, 3, 2, 3, 1, 3 }, { 3, 1, 3, 3, 2, 3, 2 }, { 2, 3, 4, 3, 3, 2, 3 },
	{ 3, 4, 3, 2, 4, 3, 3 }, { 4, 3, 3, 4, 3, 2, 4 }, { 3, 4, 4, 3, 4, 3, 3 }, { 4, 4, 3, 4, 4, 3, 4 },
}

local function days(count) return if count == 1 then "1 day" else `{count} days` end

return mod {
	tab = { title = "Habits", icon = "list-checks", props = { app = true, chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".habit-day"] = { radius = 7 },
		[".habit-kept"] = { background = "accent", color = "accent-foreground" },
		[".habit-open"] = { background = "muted-foreground/12" },
		[".habit-list"] = { radius = 12, border = "all" },
	},
	init = function(previous)
		local state = previous or {}
		state.done = state.done or {}
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.toggle then
			state.done[msg.toggle] = not state.done[msg.toggle]
		end
	end,
	view = function(state)
		local count = 0
		local rows = { gap = "none" }
		for index, habit in HABITS do
			local done = state.done[habit.id] == true
			count += if done then 1 else 0
			local week = { gap = "small", align = "center" }
			for day, letter in DAYS do
				local kept = if day == TODAY then done else day < TODAY and (day >= TODAY - habit.streak or (day < TODAY - habit.streak - 1 and habit.week[day] == 1))
				table.insert(week, ui.column { width = 24, height = 24, align = "center", justify = "center",
					class = { "habit-day", if kept then "habit-kept" else "habit-open" },
					ui.text { letter, size = "small", tone = if kept then nil else "muted" } })
			end
			if index > 1 then
				table.insert(rows, ui.divider())
			end
			table.insert(rows, ui.row { align = "center", gap = "large", padding = "large",
				task_check { state = if done then "done" else "open", msg = { toggle = habit.id } },
				ui.icon { habit.icon, size = 20 },
				ui.column { gap = "none", grow = true,
					ui.text { habit.name, weight = "semibold" },
					ui.text { habit.goal, size = "small", tone = "muted" } },
				ui.row(week),
				ui.row { width = 60, justify = "end", ui.text { days(habit.streak + if done then 1 else 0), tone = "muted" } },
			})
		end
		local columns = table.clone(PAST)
		local current = { 4, 4, 3, 2, 3, 3, 4 }
		for day = TODAY, #DAYS do
			current[day] = if day == TODAY then math.min(count, 4) else 0
		end
		table.insert(columns, current)
		return ui.column { grow = true, scroll = true, align = "center", padding = "large",
			ui.column { width = 620, gap = "large",
				ui.row { align = "center",
					ui.text { "Today", size = "headline", weight = "semibold" },
					ui.spacer(),
					ui.text { `{count} of {#HABITS} done`, tone = "muted" } },
				ui.column { class = "habit-list", ui.column(rows) },
				ui.text { "Last 3 months", weight = "semibold" },
				heat_grid { columns = columns, rows = 7, size = 18, gap = 5, spread = true, labels = { "October", "This week" } },
			},
		}
	end,
}
