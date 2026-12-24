-- What a chat's msgvault searches found, as `mail-window` and `mail-card`
-- hold it: `mail_found {}` gives the functions. The `msgvault` provider sends
-- each message once, so what comes is added to what is there. A view keeps
-- it in a table of its file, never in its state, which is saved to disk.

export type Held = {
	-- What the provider last said, without its messages.
	mail: any,
	-- The messages, newest first, and those each search found.
	rows: { any },
	by_id: { [number]: any },
	hits: { [number]: { [number]: boolean } },
	-- Messages opened, and what became of their files.
	open: { [number]: any },
	files: { [string]: any },
	-- What `shown` answered last, and to what.
	key: string?,
	last: { any },
	-- Counts what was heard.
	heard: number,
}

export type Filters = { query: number?, year: number?, from: string?, has: string?, text: string? }

local function new(): Held
	return { mail = { state = "loading" }, rows = {}, by_id = {}, hits = {}, open = {}, files = {}, key = nil, last = {}, heard = 0 }
end

-- Adds what the provider said; true when the list was started afresh.
local function hear(held: Held, mail: any): boolean
	local afresh = mail.afresh == true and #held.rows > 0
	if mail.afresh then
		held.rows, held.by_id, held.hits, held.open, held.files = {}, {}, {}, {}, {}
	end
	local sorted = true
	for _, row in mail.rows or {} do
		local before = held.rows[#held.rows]
		sorted = sorted and (before == nil or before.sent >= row.sent)
		held.by_id[row.id] = row
		table.insert(held.rows, row)
	end
	if not sorted then
		table.sort(held.rows, function(a: any, b: any)
			return if a.sent == b.sent then a.id > b.id else a.sent > b.sent
		end)
	end
	for _, hit in mail.hits or {} do
		local found = held.hits[hit[1]] or {}
		found[hit[2]] = true
		held.hits[hit[1]] = found
	end
	held.mail = mail
	held.heard += 1
	return afresh
end

local function matches(held: Held, row: any, filters: Filters, but: string?): boolean
	if filters.query and not (held.hits[filters.query] or {})[row.id] then
		return false
	elseif filters.year and but ~= "year" and row.year ~= filters.year then
		return false
	elseif filters.from and but ~= "from" and row.from ~= filters.from then
		return false
	elseif filters.has == "file" and not row.files then
		return false
	elseif filters.has == "reply" and string.match(string.lower(row.subject), "^re ?:") == nil then
		return false
	end
	local text = filters.text
	if text and text ~= "" then
		local said = string.lower(`{row.from} {row.subject} {row.text}`)
		return string.find(said, string.lower(text), 1, true) ~= nil
	end
	return true
end

-- The messages that pass, kept until something changes: it is asked on every
-- draw.
local function shown(held: Held, filters: Filters): { any }
	local key = `{held.heard}|{filters.query}|{filters.year}|{filters.from}|{filters.has}|{filters.text}`
	if held.key ~= key then
		held.last = {}
		for _, row in held.rows do
			if matches(held, row, filters) then
				table.insert(held.last, row)
			end
		end
		held.key = key
	end
	return held.last
end

-- How many messages each year has, whichever year is picked.
local function by_year(held: Held, filters: Filters): { [number]: number }
	local counts: { [number]: number } = {}
	for _, row in held.rows do
		if row.year and matches(held, row, filters, "year") then
			counts[row.year] = (counts[row.year] or 0) + 1
		end
	end
	return counts
end

-- Who sent the most, `{ name, count }`, at most `most`.
local function by_sender(held: Held, filters: Filters, most: number): { any }
	local counts: { [string]: number } = {}
	for _, row in held.rows do
		if matches(held, row, filters, "from") then
			counts[row.from] = (counts[row.from] or 0) + 1
		end
	end
	local list: { any } = {}
	for name, count in counts do
		table.insert(list, { name = name, count = count })
	end
	table.sort(list, function(a: any, b: any)
		return if a.count == b.count then a.name < b.name else a.count > b.count
	end)
	while #list > most do
		table.remove(list)
	end
	return list
end

-- The search that runs, the last one if several do.
local function running(held: Held): any
	local searches: { any } = held.mail.searches or {}
	for index = #searches, 1, -1 do
		if searches[index].state == "running" then
			return searches[index]
		end
	end
	return nil
end

-- "1 message", "2 messages".
local function count(number: number, one: string, many: string?): string
	return `{number} {if number == 1 then one else many or one .. "s"}`
end

-- Where the searches are, in a few words and then more: "Reading 2017" and
-- "10 of 19 years · 30 found so far".
local function progress(held: Held): (string, string, number?)
	local now = running(held)
	local searches: { any } = held.mail.searches or {}
	local total = #held.rows
	if now then
		local label = if now.reading then `Reading {now.reading}` else "Searching"
		return label, `{now.read} of {count(now.years, "year")} · {total} found so far`, if now.years > 0 then now.read / now.years else 0
	end
	local last = searches[#searches]
	local detail = if last and last.state == "stopped" then `stopped after {count(last.read, "year")}`
		elseif last and last.state == "failed" then last.error or "msgvault failed"
		elseif last then `{count(last.years, "year")} read`
		else ""
	local found = if held.mail.full then `The first {total} messages` else count(total, "message")
	return if total == 0 then "Nothing found" else `{found} found`, detail, nil
end

-- What to say when there is no list to show: the title and what to do.
local function without(mail: any): (string?, string?)
	local state = mail.state
	if state == "asking" then
		return "May the agent search your mail?", "Answer the question over the message box."
	elseif state == "refused" then
		return "The mail is not shared", "Ask the agent to search again, and connect msgvault when the app asks."
	elseif state == "off" then
		return "The mail is not shared", "You turned it off. Turn it on in Settings, Connections."
	elseif state == "unavailable" then
		return "No mail to show", mail.error or "msgvault can't be asked."
	elseif state == "empty" then
		return "Nothing searched yet", "Ask the agent to find a message. What it finds shows here."
	end
	return nil, nil
end

local all = {
	new = new,
	hear = hear,
	shown = shown,
	by_year = by_year,
	by_sender = by_sender,
	running = running,
	progress = progress,
	without = without,
	count = count,
}

return component {
	title = "Mail Found",
	category = "Simple",
	icon = "mail-search",
	description = "The functions that hold and filter what a chat's msgvault searches found; it draws nothing.",
	when = "Inside `mail-window` and `mail-card` only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Holds what a search found", tone = "muted" } else all
	end,
}
