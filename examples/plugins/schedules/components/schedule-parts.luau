-- What the parts of the Schedules page share: a schedule in words, its times,
-- and its mark. Plain functions, as a component with no look:
-- `local parts: any = schedule_parts {}`. The times come from the scheduler's
-- worker, already in the user's own time zone.

export type Moment = { day: string, date: string, weekday: string, time: string, half: string }

local COLORS = { "#4685eb", "#26a178", "#d97b29", "#9469e6", "#d6527f", "#2a9db3" }

local DAYS: { [string]: string } = {
	mon = "Mondays", tue = "Tuesdays", wed = "Wednesdays", thu = "Thursdays", fri = "Fridays", sat = "Saturdays", sun = "Sundays",
}
local ORDER = { "mon", "tue", "wed", "thu", "fri", "sat", "sun" }

local UNITS: { any } = { { 86400, "day" }, { 3600, "hour" }, { 60, "minute" }, { 1, "second" } }
local TERMS: { [string]: string } = { m = "minute", h = "hour", d = "day" }

-- A color for each id: the one it had in `before`, else the least used.
local function colors(ids: { string }, before: { [string]: string }): { [string]: string }
	local out: { [string]: string } = {}
	local used: { [string]: number } = {}
	for _, id in ids do
		local had = before[id]
		if had then
			out[id] = had
			used[had] = (used[had] or 0) + 1
		end
	end
	for _, id in ids do
		if out[id] then continue end
		local pick = COLORS[1]
		for _, color in COLORS do
			if (used[color] or 0) < (used[pick] or 0) then pick = color end
		end
		out[id] = pick
		used[pick] = (used[pick] or 0) + 1
	end
	return out
end

local function icon(plan: any): any
	if plan.action.id ~= "reminder" then return "newspaper" end
	return if plan.delivery.kind == "wake_conversation" then "sparkles" else "bell"
end

local function tile(plan: any, color: string?, size: number, quiet: boolean?): Element
	local ink = color or COLORS[1]
	return ui.row {
		width = size, height = size, shrink = false, align = "center", justify = "center",
		style = { background = if quiet then "secondary" else ink .. "22", radius = size / 3.6 },
		ui.icon { name = icon(plan), size = size / 2, style = { color = if quiet then "muted-foreground" else ink } },
	}
end

local function count(n: number, unit: string): string
	return if n == 1 then `1 {unit}` else `{n} {unit}s`
end

-- "30d" as "30 days".
local function term(text: string): string
	return count(tonumber(string.sub(text, 1, -2)) or 0, TERMS[string.sub(text, -1)] or "day")
end

local function hour(m: Moment): string
	return `{m.time} {m.half}`
end

-- "17:05" as "5:05 PM".
local function clock(time: string): string
	local h = tonumber(string.sub(time, 1, 2)) or 0
	return `{(h + 11) % 12 + 1}:{string.sub(time, 4, 5)} {if h < 12 then "AM" else "PM"}`
end

local function which(days: any): string
	if type(days) ~= "table" or #days == 7 then return "Every day" end
	local has: { [string]: boolean } = {}
	for _, day in days do has[day] = true end
	local weekend = has.sat and has.sun
	if #days == 2 and weekend then return "Weekends" end
	if #days == 5 and not has.sat and not has.sun then return "Weekdays" end
	local names: { string } = {}
	for _, day in ORDER do
		if has[day] then table.insert(names, DAYS[day]) end
	end
	local last = names[#names] or ""
	names[#names] = nil
	return if #names == 0 then last else `{table.concat(names, ", ")} and {last}`
end

-- When a plan runs. `zone` is the user's: another one is named. `next` is
-- its next run, for a plan that runs once.
local function rule(plan: any, zone: string?, next: Moment?): string
	local t = plan.trigger
	if t.kind == "calendar" then
		local at = `{which(t.days)} at {clock(t.time)}`
		return if t.zone == zone then at else `{at}, {(string.gsub(t.zone, "_", " "))} time`
	elseif t.kind == "every" then
		for _, unit in UNITS do
			if t.seconds % unit[1] == 0 then
				local n = t.seconds / unit[1]
				return if n == 1 then `Every {unit[2]}` else `Every {count(n, unit[2])}`
			end
		end
	elseif t.kind == "at" then
		return if next then `Once, on {next.date} at {hour(next)}` else "Once"
	end
	return "Only when you run it"
end

-- The day of a moment, as seen from today: `days` is this week's.
local function day(m: Moment, days: { any }): string
	if days[1] and m.day == days[1].id then return "Today" end
	if days[2] and m.day == days[2].id then return "Tomorrow" end
	return `{m.weekday}, {m.date}`
end

local function stamp(m: Moment, days: { any }): string
	return `{day(m, days)} at {hour(m)}`
end

local function note(text: string, tone: any?): Element
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end

local function quote(text: string): Element
	return ui.row { class = "schedule-quote", shrink = false, ui.text { text, wrap = true } }
end

-- A label and its value; `extra` stands after the value.
local function fact(name: any, label: string, value: string, extra: any?): Element
	return ui.row {
		align = "center", shrink = false, style = { gap = 10 },
		ui.icon { name = name, size = 15, tone = "muted" },
		ui.row { width = 84, shrink = false, note(label) },
		ui.row { grow = true, align = "center", style = { gap = 8 }, ui.text { value, size = "small", weight = "medium", wrap = true }, extra },
	}
end

-- The stream of a plugin's events a check reads (`weather/reading`), if any.
local function stream(plan: any): string?
	local from = plan.action.input.source
	return if type(from) == "string" then string.match(from, "^event:(.+)$") else nil
end

local function source(plan: any): string
	local events = stream(plan)
	if events then return `the events {events} of the plugin {string.match(events, "^[^/]+")}` end
	local from = plan.action.input.source
	return if from == "simple-feeds" then "your feeds" else from or "its source"
end

-- What an agent or the user is told, and what the reminder says when that is
-- something else.
local function said(plan: any): { string }
	local message, instruction = plan.action.input.message, plan.delivery.instruction
	local out = {}
	if message then table.insert(out, message) end
	if instruction and instruction ~= message then table.insert(out, instruction) end
	return out
end

local all = {
	clock = clock, colors = colors, day = day, fact = fact, hour = hour, note = note, quote = quote, rule = rule,
	said = said, source = source, stamp = stamp, stream = stream, term = term, tile = tile,
}

return component {
	title = "Schedule Parts",
	category = "Simple",
	icon = "calendar-clock",
	description = "How the Schedules page puts a schedule in words, and the small pieces its parts share.",
	when = "Inside Simple's Schedules page only.",
	props = {},
	styles = {
		[".schedule-quote"] = { background = "secondary/60", radius = 9, padding = { 9, 12 } },
	},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then note "Every day at 9:00 AM" else all
	end,
}
