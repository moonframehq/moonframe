-- What the form of the Schedules page holds, and what its controls do to it.
-- Plain functions, as a component with no look:
-- `local drafts: any = schedule_draft {}`. Luau has no clock, so days are
-- counted from the ones the scheduler's worker sends.

local DAYS = { "mon", "tue", "wed", "thu", "fri", "sat", "sun" }
local SHORT = { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" }
local MONTHS = {
	"January", "February", "March", "April", "May", "June",
	"July", "August", "September", "October", "November", "December",
}
local UNITS: { any } = { { id = "days", seconds = 86400 }, { id = "hours", seconds = 3600 }, { id = "minutes", seconds = 60 } }
-- Only for one an agent made that is no whole number of minutes.
local ODD = { id = "seconds", seconds = 1 }
local REMINDER_MAX, SHORTEST, LONGEST = 512, 60, 2592000

local function longer(text: string, than: number): boolean
	return (utf8.len(text) or #text) > than
end

-- Days since March 1 of year 0, and back: months then end with the leap day.
local function number(id: string): number
	local y, m, d = tonumber(string.sub(id, 1, 4)) or 2000, tonumber(string.sub(id, 6, 7)) or 1, tonumber(string.sub(id, 9, 10)) or 1
	if m <= 2 then y -= 1 end
	return 365 * y + y // 4 - y // 100 + y // 400 + (153 * ((m + 9) % 12) + 2) // 5 + d - 1
end

local function date(n: number): string
	local era = n // 146097
	local rest = n - era * 146097
	local y = (rest - rest // 1460 + rest // 36524 - rest // 146096) // 365
	local day = rest - (365 * y + y // 4 - y // 100)
	local m = (5 * day + 2) // 153
	local month = (m + 2) % 12 + 1
	return string.format("%04d-%02d-%02d", era * 400 + y + (if month <= 2 then 1 else 0), month, day - (153 * m + 2) // 5 + 1)
end

-- 0 for a Monday: March 1 of year 0 was a Wednesday.
local function weekday(n: number): number
	return (n + 2) % 7
end

local function label(id: string): string
	local month = MONTHS[tonumber(string.sub(id, 6, 7)) or 1]
	return `{SHORT[weekday(number(id)) + 1]}, {string.sub(month, 1, 3)} {tonumber(string.sub(id, 9, 10))}, {string.sub(id, 1, 4)}`
end

local function month_title(month: string): string
	return `{MONTHS[tonumber(string.sub(month, 6, 7)) or 1]} {string.sub(month, 1, 4)}`
end

-- The weeks of a month ("2026-12"), whole ones, for `date-picker`.
local function weeks(month: string, today: string?): { any }
	local first = number(month .. "-01")
	local n = first - weekday(first)
	local out: { any } = {}
	repeat
		local week = {}
		for _ = 1, 7 do
			local id = date(n)
			table.insert(week, { id = id, day = tostring(tonumber(string.sub(id, 9, 10))), today = id == today, outside = string.sub(id, 1, 7) ~= month })
			n += 1
		end
		table.insert(out, week)
	until string.sub(date(n), 1, 7) ~= month
	return out
end

local function moved(month: string, by: number): string
	local count = (tonumber(string.sub(month, 1, 4)) or 2000) * 12 + (tonumber(string.sub(month, 6, 7)) or 1) - 1 + by
	return string.format("%04d-%02d", count // 12, count % 12 + 1)
end

-- An empty form. `data` is the worker's, `chat` the one on screen.
local function fresh(data: any, chat: string?): any
	local day = (data.days or {})[2]
	local tomorrow = if day then day.id else "2027-01-01"
	return {
		kind = "notify", title = "", text = "", chat = chat, lasts = "30d",
		runs = "days", days = table.clone(DAYS), time = "09:00", zone = data.zone or "UTC",
		every = 1, unit = "hours", date = tomorrow, month = string.sub(tomorrow, 1, 7),
	}
end

-- The form for a schedule that is there.
local function of(job: any, data: any, chat: string?): any
	local plan = job.plan
	local d, t = plan.delivery, plan.trigger
	local out = fresh(data, chat)
	local message = plan.action.input.message
	out.job_id, out.revision, out.state = job.job_id, job.revision, job.state
	out.title, out.kind, out.was = plan.title or job.title, d.kind, d.kind
	-- What it checks, for one that is no reminder. The form keeps it.
	if not message then out.source, out.only = plan.action.input.source or "", d.when end
	out.text = d.instruction or message or ""
	-- What a reminder says beside what the agent is told, if it is not what `fill` makes from the form.
	local generated = if d.kind == "wake_conversation" and longer(out.text, REMINDER_MAX) then out.title else out.text
	if message and message ~= generated then out.message = message end
	if d.kind == "wake_conversation" and t.kind ~= "at" and d.mode == "once" then out.mode = "once" end
	if d.kind ~= "notify" then out.chat = job.chat end
	out.lasts = d.expires_in or out.lasts
	if t.kind == "calendar" then
		out.time, out.zone = t.time, t.zone
		if type(t.days) == "table" then out.days = table.clone(t.days) end
	elseif t.kind == "every" then
		out.runs = "every"
		local units = table.clone(UNITS)
		table.insert(units, ODD)
		for _, unit in units do
			if t.seconds % unit.seconds == 0 then
				out.every, out.unit = t.seconds // unit.seconds, unit.id
				break
			end
		end
	elseif t.kind == "at" then
		out.runs = "once"
		if job.once then
			out.date, out.time = job.once.day, job.once.time
			out.month = string.sub(out.date, 1, 7)
		end
	else
		out.runs = "manual"
	end
	return out
end

local function every_number(draft: any): number?
	local text = draft.every_text
	if text == nil then return draft.every end
	local digits = string.match(text, "^%s*(%d+)%s*$")
	return if digits then tonumber(digits) else nil
end

local function seconds(draft: any): number
	local n = every_number(draft) or 0
	for _, unit in UNITS do
		if unit.id == draft.unit then return n * unit.seconds end
	end
	return n
end

-- What a control sent, put in the draft. False for a message that is not one.
local function heard(draft: any, msg: any): boolean
	if type(msg) ~= "table" then return false end
	if msg.set then
		if msg.set == "every" then
			if type(msg.value) == "number" then
				if msg.value == msg.value then
					local n = math.clamp(msg.value, 1, LONGEST) // 1
					draft.every, draft.every_text = n, tostring(n)
				end
			else
				draft.every_text = tostring(msg.value or "")
				local n = every_number(draft)
				if n and n >= 1 then draft.every = math.min(n, LONGEST) // 1 end
			end
		else
			draft[msg.set] = msg.value or ""
		end
	elseif msg.draft_kind then
		draft.kind, draft.menu = msg.draft_kind, nil
	elseif msg.draft_runs then
		draft.runs, draft.menu = msg.draft_runs, nil
	elseif msg.draft_day then
		-- Kept in the week's order.
		local on: { string } = {}
		for _, day in DAYS do
			if (table.find(draft.days, day) ~= nil) ~= (day == msg.draft_day) then table.insert(on, day) end
		end
		draft.days = on
	elseif msg.draft_days then
		draft.days = if msg.draft_days == "weekdays" then { "mon", "tue", "wed", "thu", "fri" } else table.clone(DAYS)
	elseif msg.draft_time then
		draft.time = string.format("%02d:%02d", msg.draft_time.hour, msg.draft_time.minute)
	elseif msg.draft_date then
		draft.date, draft.month, draft.menu = msg.draft_date, string.sub(msg.draft_date, 1, 7), nil
	elseif msg.draft_month then
		draft.month = moved(draft.month, msg.draft_month)
	elseif msg.draft_menu ~= nil then
		draft.menu = if msg.draft_menu == draft.menu then nil else msg.draft_menu or nil
	elseif msg.draft_chat then
		draft.chat, draft.menu = msg.draft_chat, nil
	elseif msg.draft_lasts then
		draft.lasts, draft.menu = msg.draft_lasts, nil
	elseif msg.draft_unit then
		draft.unit, draft.menu = msg.draft_unit, nil
	else
		return false
	end
	return true
end

local function blank(text: string): boolean
	return string.match(text, "%S") == nil
end

-- Why it cannot be saved yet, or nil. An empty string says nothing: what is
-- missing is plain to see.
local function missing(draft: any, titles: { [string]: string }, today: string?): string?
	local wakes = draft.kind == "wake_conversation"
	if longer(draft.title, 128) then return "Use a shorter name, of at most 128 characters." end
	if (wakes or not draft.source) and longer(draft.text, if wakes then 4096 else REMINDER_MAX) then
		return `Use fewer words: at most {if wakes then 4096 else REMINDER_MAX} characters.`
	end
	if wakes and draft.message and longer(draft.message, REMINDER_MAX) then return `Use fewer words for the reminder: at most {REMINDER_MAX} characters.` end
	if draft.kind ~= "notify" and not (draft.chat and titles[draft.chat]) then return "Choose one of your open chats." end
	if draft.runs == "days" and #draft.days == 0 then return "Choose at least one day." end
	if draft.runs == "once" and today and draft.date < today then return "That day is past. Choose a later one." end
	if draft.runs == "every" then
		local text = draft.every_text
		if text ~= nil and blank(text) then return "" end
		if not every_number(draft) then return "Enter a whole number." end
		local every = seconds(draft)
		if every < SHORTEST or every > LONGEST then return "Choose from every minute to every 30 days." end
	end
	if blank(draft.title) or (wakes or not draft.source) and blank(draft.text) then return "" end
	if wakes and draft.message and blank(draft.message) then return "" end
	return nil
end

local function trigger(draft: any): any
	if draft.runs == "days" then
		return { kind = "calendar", days = if #draft.days == 7 then "daily" else draft.days, time = draft.time, zone = draft.zone }
	elseif draft.runs == "every" then
		return { kind = "every", seconds = seconds(draft) }
	elseif draft.runs == "once" then
		return { kind = "at", day = draft.date, time = draft.time }
	end
	return { kind = "manual" }
end

-- What the chat provider is asked to save.
local function message(draft: any, token: number): any
	return {
		scheduler = "save", token = token, job_id = draft.job_id, revision = draft.revision,
		kind = draft.kind, title = draft.title, text = draft.text,
		message = if draft.kind == "wake_conversation" then draft.message else nil,
		chat = if draft.kind == "notify" then nil else draft.chat,
		lasts = draft.lasts, trigger = trigger(draft),
	}
end

local all = {
	days = DAYS, every_number = every_number, fresh = fresh, heard = heard, label = label, message = message,
	missing = missing, month_title = month_title, of = of, short = SHORT, trigger = trigger, weeks = weeks,
}

return component {
	title = "Schedule Draft",
	category = "Simple",
	icon = "calendar-clock",
	description = "What the form of the Schedules page holds: a new schedule or one being edited, and what its controls do to it.",
	when = "Inside Simple's Schedules page only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { label "2026-12-28" } else all
	end,
}
