-- What the console pieces share, and a console of your own can use: times and
-- spans in words, the mark of each state, and the things a log is about.
-- `console_format {}` gives the functions.
--
-- A line is { id, at, source, state, title, thing, text, times, url }, as the
-- `events` provider in Simple tells them so; `at` is in unix seconds.

local MINUTE, HOUR, DAY = 60, 3600, 86400
local WEEKDAYS = { "Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat" }
local MONTHS = { "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec" }

-- The word and the tone of each state.
local MARK: { [string]: { string } } = {
	fail = { "FAIL", "danger" },
	fire = { "FIRE", "danger" },
	ok = { "ok", "success" },
	run = { "run", "accent" },
	info = { "--", "muted" },
}

local function mark(state: string?): (string, string)
	local found = MARK[state or "info"] or MARK.info
	return found[1], found[2]
end

local function bad(state: string?): boolean
	return state == "fail" or state == "fire"
end

-- `zone` is `app.clock.zone`, the seconds the user's clock is ahead of UTC.
local function day(at: number, zone: number?): number
	return (at + (zone or 0)) // DAY
end

local function clock(at: number?, zone: number?): string
	if not at then
		return ""
	end
	local seconds = (at + (zone or 0)) % DAY
	return string.format("%02d:%02d", seconds // HOUR, seconds % HOUR // MINUTE)
end

-- "Wed 23 Dec", of a count of days from 1970-01-01.
local function date(days: number): string
	local shifted = days + 719468
	local of_era = shifted % 146097
	local year = (of_era - of_era // 1460 + of_era // 36524 - of_era // 146096) // 365
	local of_year = of_era - (365 * year + year // 4 - year // 100)
	local part = (5 * of_year + 2) // 153
	return `{WEEKDAYS[(days + 4) % 7 + 1]} {of_year - (153 * part + 2) // 5 + 1} {MONTHS[(part + 2) % 12 + 1]}`
end

-- "40s", "6m", "4h 34m", "3d 2h".
local function span(seconds: number?): string
	local left = math.max(0, math.floor(seconds or 0))
	if left < MINUTE then
		return `{left}s`
	elseif left < HOUR then
		return `{left // MINUTE}m`
	elseif left < DAY then
		return string.format("%dh %02dm", left // HOUR, left % HOUR // MINUTE)
	end
	return `{left // DAY}d {left % DAY // HOUR}h`
end

-- Of lines, the newest first, each thing once as it stands now, with its past
-- as `console-board` takes it. A run that began shows how the last one went.
local function things(list: { any }, most: number?): { any }
	local found: { any } = {}
	local by_key: { [string]: any } = {}
	for _, line in list do
		if line.state == "info" then
			continue
		end
		local key = `{line.source}/{line.thing or line.title}`
		local one = by_key[key]
		if not one then
			one = { id = key, source = line.source, title = line.title, state = line.state, text = line.text, at = line.at, url = line.url, past = {} }
			by_key[key] = one
			table.insert(found, one)
		end
		for _ = 1, math.min(line.times or 1, most or 18) do
			if #one.past < (most or 18) then
				table.insert(one.past, 1, line.state)
			end
		end
	end
	return found
end

local all = { mark = mark, bad = bad, day = day, clock = clock, date = date, span = span, things = things }

return component {
	title = "Console Format",
	category = "Lists",
	icon = "clock",
	description = "The functions a console writes with: times, spans, the mark of each state, and the things a log is about.",
	when = "With the other console components, to build a console of your own: `things(lines)` is what `console-board` draws.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { `{clock(1782892800)} · {span(16440)}`, style = { font = "mono" } } else all
	end,
}
