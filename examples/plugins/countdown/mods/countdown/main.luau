-- Days until what you wait for (a trip, a deadline), in the line under
-- Simple's chat. The nearest one shows; a click opens them all, and adds
-- more. The dates stay in this mod's own state.
--
-- Days are counted from 1970-01-01, as the app's clock (`app.clock.day`)
-- counts them, so nothing here needs the time and it changes at midnight.

local date_picker = use "date-picker"
local icon_button = use "icon-button"

type Entry = { id: number, title: string, day: number }

type State = {
	entries: { Entry },
	last: number,
	open: boolean,
	-- The one being added.
	title: string,
	day: number?,
	picking: boolean,
	-- Months from this one, for the calendar.
	month: number,
}

local MONTHS = { "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December" }

-- The day of a date, and back: Howard Hinnant's days_from_civil.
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
	local shifted: number = (5 * of_year + 2) // 153
	local month = shifted + (if shifted < 10 then 3 else -9)
	return year + era * 400 + (if month <= 2 then 1 else 0), month, of_year - (153 * shifted + 2) // 5 + 1
end

local function written(day: number): string
	local year, month, date = from_day(day)
	return `{string.sub(MONTHS[month], 1, 3)} {date}, {year}`
end

local function away(days: number): string
	if days == 0 then
		return "today"
	elseif days == 1 then
		return "tomorrow"
	elseif days == -1 then
		return "yesterday"
	end
	return if days > 0 then `in {days} days` else `{-days} days ago`
end

-- The month `offset` from today's: its name, and its weeks from Monday.
local function calendar(today: number, offset: number): (string, { any })
	local year, month = from_day(today)
	local count = year * 12 + month - 1 + offset
	local shown_year, shown_month = count // 12, count % 12 + 1
	local first = to_day(shown_year, shown_month, 1)
	-- 1970-01-01 was a Thursday.
	local day = first - (first + 3) % 7
	local next_month = count + 1
	local after = to_day(next_month // 12, next_month % 12 + 1, 1)
	local weeks = {}
	while day < after do
		local week = {}
		for _ = 1, 7 do
			local _, _, date = from_day(day)
			table.insert(week, { id = tostring(day), day = tostring(date), today = day == today, outside = day < first or day >= after })
			day += 1
		end
		table.insert(weeks, week)
	end
	return `{MONTHS[shown_month]} {shown_year}`, weeks
end

-- What comes first, then what has passed, the latest first.
local function sorted(entries: { Entry }, today: number): { Entry }
	local out = table.clone(entries)
	table.sort(out, function(a: Entry, b: Entry): boolean
		local a_past, b_past = a.day < today, b.day < today
		if a_past ~= b_past then
			return b_past
		elseif a.day ~= b.day then
			return if a_past then a.day > b.day else a.day < b.day
		end
		return a.id < b.id
	end)
	return out
end

local function row(entry: Entry, today: number): Element
	return ui.row {
		class = "countdown-row",
		align = "center",
		ui.column {
			grow = true,
			gap = "none",
			ui.text { entry.title, truncate = true },
			ui.text { written(entry.day), class = "countdown-date" },
		},
		ui.text { away(entry.day - today), class = if entry.day < today then "countdown-date" else nil },
		icon_button { icon = "x", size = "small", tooltip = "Remove", msg = { remove = entry.id } },
	}
end

return mod<<State>> {
	region = "status",
	title = "Countdown",
	order = 40,

	styles = {
		[".countdown"] = { padding = { 2, 6 }, gap = 5, radius = 6, color = "muted-foreground" },
		[".countdown:hover"] = { background = "list-hover" },
		-- Not the status line's own color.
		[".countdown-sheet"] = { color = "foreground" },
		[".countdown-row"] = { padding = { 4, 0 }, gap = 8 },
		[".countdown-date"] = { size = "small", color = "muted-foreground" },
	},

	init = function(previous: any)
		local state = previous or {}
		state.entries = state.entries or {}
		state.last = state.last or 0
		state.title = state.title or ""
		state.open = false
		state.picking = false
		state.month = 0
		return state
	end,

	update = function(state, msg)
		if msg == "toggle" then
			state.open = not state.open
			state.picking = false
		elseif msg == "close" then
			state.open = false
		elseif msg == "pick" then
			state.picking = not state.picking
			state.month = 0
		elseif msg == "previous" then
			state.month -= 1
		elseif msg == "next" then
			state.month += 1
		elseif msg == "add" then
			local title = string.match(state.title, "^%s*(.-)%s*$") or ""
			if title ~= "" and state.day then
				state.last += 1
				table.insert(state.entries, { id = state.last, title = title, day = state.day })
				state.title = ""
				state.day = nil
			end
		elseif type(msg) ~= "table" then
			return
		elseif msg.titled then
			state.title = msg.value or ""
		elseif msg.select then
			state.day = tonumber(msg.select)
			state.picking = false
		elseif msg.remove then
			for index, entry in state.entries do
				if entry.id == msg.remove then
					table.remove(state.entries, index)
					break
				end
			end
		end
	end,

	view = function(state, app)
		local today = app.clock and app.clock.day
		-- An older Moonframe has no clock.
		if not today then
			return ui.row {}
		end
		local entries = sorted(state.entries, today)
		local nearest = entries[1]
		if nearest and nearest.day < today then
			nearest = nil :: any
		end
		local rows: { Element } = {}
		for _, entry in entries do
			table.insert(rows, row(entry, today))
		end
		local month, weeks = calendar(today, state.month)
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "top",
			align = "start",
			width = 316,
			ui.row {
				class = "countdown",
				align = "center",
				msg = "toggle",
				tooltip = if state.open then nil else "Countdown",
				ui.icon { name = "hourglass", size = "small" },
				ui.text { if nearest then `{nearest.title} {away(nearest.day - today)}` else "Countdown", size = "small", truncate = true },
			},
			content = ui.column {
				class = "countdown-sheet",
				gap = "normal",
				#rows > 0 and ui.column { gap = "none", max_height = 180, scroll = true, table.unpack(rows) },
				ui.input {
					id = "title",
					value = state.title,
					placeholder = "A trip, a deadline…",
					change = { titled = true },
					submit = "add",
				},
				state.picking and date_picker {
					title = month,
					weeks = weeks,
					selected = state.day and tostring(state.day),
					previous = "previous",
					next = "next",
				},
				ui.row {
					align = "center",
					ui.button { if state.day then written(state.day) else "Pick a day", icon = "calendar", variant = "outline", small = true, msg = "pick" },
					ui.spacer(),
					ui.button {
						"Add",
						small = true,
						variant = "primary",
						disabled = state.day == nil or string.match(state.title, "%S") == nil,
						msg = "add",
					},
				},
			},
		}
	end,
}
