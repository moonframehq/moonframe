-- What `chats-window` holds of the chats found: dates, the rows its filters
-- leave, and how many each day or month and each app has. Plain functions, as
-- a component with no look: `local chats: any = chats_data {}`.

export type Chat = {
	-- `simple:<id>`, or `<app>:<session>` of another app's, or
	-- `<app>@<computer>:<session>` where that was had on another computer.
	id: string,
	session: string?,
	computer: string?,
	app: string,
	name: string,
	title: string,
	project: string?,
	at: string,
	updated: number,
	messages: number?,
	unread: boolean?,
	working: boolean?,
	gone: boolean?,
	-- The computer it was had on, if that is another.
	host: string?,
	window: number?,
	before: string?,
	found: string?,
	after: string?,
}
export type Bar = { key: string, label: string, name: string, count: number, days: boolean }
export type Filters = { days: number?, from: string?, to: string?, off: { [string]: boolean }, title: string, project: string, bar: string? }
export type Held = {
	own: { Chat },
	others: { Chat },
	today: string?,
	-- After filters, newest first; and what of them each app and bar has.
	shown: { Chat },
	total: number,
	apps: { { id: string, name: string, count: number } },
	bars: { Bar },
	-- There is no room for more: the `updated` of the oldest held.
	floor: number?,
}

-- The most the chats held may weigh, in bytes. A component has 8 MB, of which
-- what is no longer held, and not cleared yet, may take over half: at this
-- the most seen in use is about 6.5 MB, and it differs from run to run.
local ROOM = 1700000
-- What a chat weighs besides its longer texts.
local WEIGHT = 750

local WEEK = { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" }
local MONTHS = { "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec" }
-- The most days that get a bar each; more are shown by month.
local MOST_DAYS = 31

local APPS = {
	{ id = "simple", name = "Simple", color = "#818cf8" },
	{ id = "claude", name = "Claude Code", color = "#d97757" },
	{ id = "codex", name = "Codex", color = "#22c55e" },
	{ id = "copilot", name = "Copilot", color = "#a855f7" },
	{ id = "gemini", name = "Gemini", color = "#eab308" },
	{ id = "opencode", name = "OpenCode", color = "#0ea5e9" },
	{ id = "pi", name = "Pi", color = "#ec4899" },
}

local function parts(date: string): (number, number, number)
	local year, month, day = string.match(date, "^(%d+)-(%d+)-(%d+)")
	return tonumber(year or "") or 1970, tonumber(month or "") or 1, tonumber(day or "") or 1
end

-- Days since 1970 of a date, and back: the sandbox has no calendar.
local function number_of(date: string): number
	local year, month, day = parts(date)
	if month <= 2 then
		year -= 1
	end
	local era = year // 400
	local of_era = year - era * 400
	local of_year = (153 * ((month + 9) % 12) + 2) // 5 + day - 1
	return era * 146097 + of_era * 365 + of_era // 4 - of_era // 100 + of_year - 719468
end

local function date_of(number: number): string
	local n = number + 719468
	local era = n // 146097
	local left = n - era * 146097
	local of_era = (left - left // 1460 + left // 36524 - left // 146096) // 365
	local of_year = left - (365 * of_era + of_era // 4 - of_era // 100)
	local month = (5 * of_year + 2) // 153
	local day = of_year - (153 * month + 2) // 5 + 1
	month = if month < 10 then month + 3 else month - 9
	local year = of_era + era * 400 + (if month <= 2 then 1 else 0)
	return string.format("%04d-%02d-%02d", year, month, day)
end

local function weekday(date: string): string
	return WEEK[(number_of(date) + 3) % 7 + 1]
end

-- A date as the user may type it, or nil.
local function read_date(text: string): string?
	local year, month, day = string.match(text, "^%s*(%d%d%d%d)-(%d%d?)-(%d%d?)%s*$")
	if not year then
		return nil
	end
	local date = string.format("%s-%02d-%02d", year, tonumber(month) or 0, tonumber(day) or 0)
	return if date_of(number_of(date)) == date then date else nil
end

-- When a chat last went on, as short as says it on `today`.
local function when(at: string, today: string?): string
	local date, time = string.sub(at, 1, 10), string.sub(at, 12, 16)
	if not today or date == today then
		return time
	elseif number_of(today) - number_of(date) < 7 then
		return `{string.sub(weekday(date), 1, 2)} {time}`
	end
	local year, month, day = parts(date)
	return if string.sub(today, 1, 4) == string.sub(date, 1, 4) then `{MONTHS[month]} {day}` else `{MONTHS[month]} {year}`
end

-- The days or months `filters` ask for, oldest first, with none counted yet.
local function bars(filters: Filters, today: string): { Bar }
	local list: { Bar } = {}
	local last = filters.to or today
	local days = if filters.days and filters.days > 0 then filters.days elseif filters.from then number_of(last) - number_of(filters.from) + 1 else nil
	if days and days <= MOST_DAYS then
		for back = days - 1, 0, -1 do
			local date = date_of(number_of(last) - back)
			local _, _, day = parts(date)
			table.insert(list, { key = date, label = if days <= 10 then `{weekday(date)} {day}` else tostring(day), name = `{weekday(date)} {day}`, count = 0, days = true })
		end
		return list
	end
	local year, month = parts(last)
	for back = 11, 0, -1 do
		local at = year * 12 + month - 1 - back
		table.insert(list, { key = string.format("%04d-%02d", at // 12, at % 12 + 1), label = MONTHS[at % 12 + 1], name = `{MONTHS[at % 12 + 1]} {at // 12}`, count = 0, days = false })
	end
	return list
end

local function new(): Held
	return { own = {}, others = {}, today = nil, shown = {}, total = 0, apps = {}, bars = {} }
end

-- Leaves out `list` from `first` on.
local function cut(list: { Chat }, first: number)
	for index = #list, first, -1 do
		list[index] = nil
	end
end

-- Works out `shown`, `apps` and `bars` again after rows came or a filter
-- changed. Each count is of what the other filters leave.
local function settle(held: Held, filters: Filters)
	local own, others = held.own, held.others
	local title, project = string.lower(filters.title), string.lower(filters.project)
	local bar_list = if held.today then bars(filters, held.today) else {}
	local by_key: { [string]: Bar } = {}
	for _, bar in bar_list do
		by_key[bar.key] = bar
	end
	local width = if bar_list[1] and bar_list[1].days then 10 else 7
	local shown: { Chat }, counts: { [string]: number }, names: { [string]: string } = {}, {}, {}
	-- Both are newest first already.
	local i, j, total, weight = 1, 1, 0, 0
	local newest: Chat? = nil
	while own[i] or others[j] do
		local mine = not others[j] or (own[i] and own[i].updated >= others[j].updated)
		local chat: Chat = if mine then own[i] else others[j]
		weight += WEIGHT + #chat.title + (if chat.found then #(chat.before or "") + #chat.found + #(chat.after or "") else 0)
		-- What is older than the first left out is left out too, so that no
		-- chat is missing between two that are there.
		if weight > ROOM or (held.floor and chat.updated < held.floor) then
			if newest and weight > ROOM then
				held.floor = newest.updated
			end
			cut(own, i)
			cut(others, j)
			break
		end
		newest = chat
		if mine then
			i += 1
		else
			j += 1
		end
		if
			(title == "" or string.find(string.lower(chat.title), title, 1, true))
			and (project == "" or string.find(string.lower(chat.project or ""), project, 1, true))
		then
			local key = string.sub(chat.at, 1, width)
			local in_bar = filters.bar == nil or key == filters.bar
			names[chat.app] = chat.name
			counts[chat.app] = (counts[chat.app] or 0) + (if in_bar then 1 else 0)
			if not filters.off[chat.app] then
				total += 1
				if by_key[key] then
					by_key[key].count += 1
				end
				if in_bar then
					table.insert(shown, chat)
				end
			end
		end
	end
	held.apps = {}
	for _, app in APPS do
		if names[app.id] then
			table.insert(held.apps, { id = app.id, name = app.name, count = counts[app.id] })
			names[app.id] = nil :: any
		end
	end
	for id, name in names do
		table.insert(held.apps, { id = id, name = name, count = counts[id] })
	end
	held.shown, held.total, held.bars = shown, total, bar_list
end

local function color(id: string): string
	for _, app in APPS do
		if app.id == id then
			return app.color
		end
	end
	return "muted-foreground"
end

-- A chat's id as the key of what is drawn of it, which has few letters.
local function key_of(id: string): string
	return string.sub((string.gsub(id, "[^%w_-]", "-")), -60)
end

local function plural(count: number, one: string): string
	return `{count} {one}{if count == 1 then "" else "s"}`
end

local all = { new = new, settle = settle, when = when, read_date = read_date, date_of = date_of, number_of = number_of, weekday = weekday, color = color, plural = plural, key_of = key_of }

return component {
	title = "Chats Data",
	category = "Simple",
	icon = "messages-square",
	description = "The functions that hold, filter and count what `chats-window` shows; it draws nothing.",
	when = "Inside `chats-window` only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Holds the chats found", tone = "muted" } else all
	end,
}
