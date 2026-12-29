-- The days issues are due on: read, written and laid out by week.
-- `issues_days {}` gives the functions; it draws nothing.

local MONTHS = { "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December" }

-- Days from 1970-01-01, as `app.clock.day` counts, and back: Howard
-- Hinnant's days_from_civil.
local function to_day(year: number, month: number, date: number): number
	local y = if month <= 2 then year - 1 else year
	local era = y // 400
	local of_era = y - era * 400
	local of_year = (153 * (month + (if month > 2 then -3 else 9)) + 2) // 5 + date - 1
	return era * 146097 + of_era * 365 + of_era // 4 - of_era // 100 + of_year - 719468
end

local function from_day(day: number): (number, number, number)
	local z = day + 719468
	local era = z // 146097
	local of_era = z - era * 146097
	local year = (of_era - of_era // 1460 + of_era // 36524 - of_era // 146096) // 365
	local of_year = of_era - (365 * year + year // 4 - year // 100)
	local m = (5 * of_year + 2) // 153
	local month = if m < 10 then m + 3 else m - 9
	return year + era * 400 + (if month <= 2 then 1 else 0), month, of_year - (153 * m + 2) // 5 + 1
end

local function day_of(at: string?): number?
	local y, m, d = string.match(at or "", "^(%d+)-(%d+)-(%d+)")
	return if y and m and d then to_day(tonumber(y) :: number, tonumber(m) :: number, tonumber(d) :: number) else nil
end

local function iso(day: number): string
	local year, month, date = from_day(day)
	return string.format("%04d-%02d-%02d", year, month, date)
end

-- "Today", "Jan 6", and "Jan 6, 2028" when that could be another one.
local function short_day(at: string?, today: number?): string?
	local day = day_of(at)
	if not day then
		return nil
	elseif today and day - today >= -1 and day - today <= 1 then
		return if day == today then "Today" elseif day > today then "Tomorrow" else "Yesterday"
	end
	local year, month, date = from_day(day)
	local short = `{string.sub(MONTHS[month], 1, 3)} {date}`
	return if today and math.abs(day - today) < 180 then short else `{short}, {year}`
end

-- A month's name and its weeks, Monday first, as `date-picker` takes them.
local function month(today: number, offset: number): (string, { any })
	local year, now = from_day(today)
	local index = year * 12 + now - 1 + offset
	local shown_year, shown = index // 12, index % 12 + 1
	local first = to_day(shown_year, shown, 1)
	local after = to_day((index + 1) // 12, (index + 1) % 12 + 1, 1)
	-- 1970-01-01 was a Thursday.
	local day = first - (first + 3) % 7
	local weeks: { any } = {}
	while day < after do
		local week: { any } = {}
		for _ = 1, 7 do
			local _, _, date = from_day(day)
			table.insert(week, { id = iso(day), day = tostring(date), today = day == today, outside = day < first or day >= after })
			day += 1
		end
		table.insert(weeks, week)
	end
	return `{MONTHS[shown]} {shown_year}`, weeks
end

local all = { day_of = day_of, short_day = short_day, month = month, iso = iso }

return component {
	title = "Issues Days",
	category = "Simple",
	icon = "calendar",
	description = "The days issues are due on, as words and as weeks; it draws nothing.",
	when = "Inside the `issues-*` components and the plugins that use them.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Counts days", tone = "muted" } else all
	end,
}
