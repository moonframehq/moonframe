-- What a `listing` and a `listing-card` hold: `listing_data {}` gives the
-- functions. A source (a provider) sends each row once, so what comes is added
-- to what is there; `items` in the props are taken whole. A view keeps it in a
-- table of its file, never in its state, which is saved to disk.

export type Held = {
	-- What the source last said, without its rows.
	about: any,
	-- The rows, newest first, and those each search found.
	rows: { any },
	by_id: { [any]: any },
	hits: { [number]: { [any]: boolean } },
	-- Rows opened, and what became of their files.
	open: { [any]: any },
	files: { [string]: any },
	-- What `shown` answered last, and to what.
	key: string?,
	last: { any },
	-- Counts what was heard.
	heard: number,
	-- The `items` it was made of.
	items: any,
}

-- What the rows are called, and the console's headings.
export type Words = { one: string?, many: string?, title: string?, who: string?, what: string?, source: string? }

export type Filters = { query: number?, year: number?, from: string?, has: string?, text: string? }

local function new(): Held
	return { about = { state = "loading" }, rows = {}, by_id = {}, hits = {}, open = {}, files = {}, key = nil, last = {}, heard = 0 }
end

local MONTHS = { "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec" }

-- "14 Mar 2026" and its parts, of "2026-03-14" and what follows.
local function day_of(sent: string?): (string?, string?, string?, string?)
	local year, month, day = string.match(sent or "", "^(%d%d%d%d)-(%d%d)-(%d%d)")
	if not (year and month and day) then
		return nil, nil, nil, nil
	end
	return `{tonumber(day)} {MONTHS[tonumber(month) :: number] or month} {year}`, year, month, day
end

-- `items` as the rows a source sends: `sent` ("2026-03-14" and more) gives
-- the year and the dates that are not there.
local function rows_of(items: { any }): ({ any }, boolean)
	local rows: { any } = {}
	local dated = true
	for _, item in items do
		local row = table.clone(item)
		local said, year, month, day = day_of(row.sent)
		if said and year and month and day then
			row.year = row.year or tonumber(year)
			row.day = row.day or said
			row.date = row.date or `{string.sub(year, 3)}-{month}-{day}`
			row.time = row.time or string.match(row.sent, "^.-[T ](%d%d:%d%d)")
		else
			dated = false
		end
		table.insert(rows, row)
	end
	return rows, dated
end

-- Adds what the source said; true when the list was started afresh.
local function hear(held: Held, said: any): boolean
	local afresh = said.afresh == true and #held.rows > 0
	if said.afresh then
		held.rows, held.by_id, held.hits, held.open, held.files = {}, {}, {}, {}, {}
	end
	local sorted = true
	for _, row in rows_of(said.rows or {}) do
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
	for _, hit in said.hits or {} do
		local found = held.hits[hit[1]] or {}
		found[hit[2]] = true
		held.hits[hit[1]] = found
	end
	held.about = said
	held.heard += 1
	return afresh
end

-- Takes what the props of a listing without a source hold. The same `items`
-- are read once.
local function take(held: Held, props: any)
	if held.items ~= props.items then
		held.items = props.items
		local rows, dated = rows_of(props.items)
		if dated then
			-- Those of one moment stay as given.
			local place: { [any]: number } = {}
			for index, row in rows do
				place[row] = index
			end
			table.sort(rows, function(a: any, b: any)
				return if a.sent == b.sent then place[a] < place[b] else a.sent > b.sent
			end)
		end
		held.rows, held.by_id = rows, {}
		for _, row in rows do
			held.by_id[row.id] = row
		end
		held.heard += 1
	end
	held.hits = {}
	for _, hit in props.hits or {} do
		local found = held.hits[hit[1]] or {}
		found[hit[2]] = true
		held.hits[hit[1]] = found
	end
	local first, last = props.first, props.last
	for _, row in if first and last then {} else held.rows do
		if row.year then
			first, last = math.min(first or row.year, row.year), math.max(last or row.year, row.year)
		end
	end
	local message = props.message
	if message then
		held.open[message.id] = message
	end
	held.files = props.saved or {}
	held.about = {
		state = "ready",
		searches = props.searches or {},
		first = first,
		last = last,
		pick = props.pick,
		full = props.full,
		look = props.look,
	}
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
	elseif filters.has == "reply" and string.match(string.lower(row.subject or ""), "^re ?:") == nil then
		return false
	end
	local text = filters.text
	if text and text ~= "" then
		local said = string.lower(`{row.from or ""} {row.subject or ""} {row.text or ""}`)
		return string.find(said, string.lower(text), 1, true) ~= nil
	end
	return true
end

-- The rows that pass, kept until something changes: it is asked on every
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

-- How many rows each year has, whichever year is picked.
local function by_year(held: Held, filters: Filters): { [number]: number }
	local counts: { [number]: number } = {}
	for _, row in held.rows do
		if row.year and matches(held, row, filters, "year") then
			counts[row.year] = (counts[row.year] or 0) + 1
		end
	end
	return counts
end

-- Who has the most, `{ name, count }`, at most `most`.
local function by_sender(held: Held, filters: Filters, most: number): { any }
	local counts: { [string]: number } = {}
	for _, row in held.rows do
		if row.from and matches(held, row, filters, "from") then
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
	local searches: { any } = held.about.searches or {}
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

-- "37 messages", in the listing's own words.
local function counted(number: number, words: Words?): string
	local one = words and words.one or "message"
	return count(number, one, words and words.many or one .. "s")
end

-- What the list is of: "msgvault" for `provider:msgvault`, else "invoices".
local function named(words: Words?, source: string?): string
	local one = words and words.one or "message"
	return words and words.source or string.match(source or "", "^provider:(.+)$") or words and words.many or one .. "s"
end

-- Where the searches are, in a few words and then more: "Reading 2017" and
-- "10 of 19 years · 30 found so far".
local function progress(held: Held, words: Words?): (string, string, number?)
	local now = running(held)
	local searches: { any } = held.about.searches or {}
	local total = #held.rows
	if now then
		local label = if now.reading then `Reading {now.reading}` else "Searching"
		return label, `{now.read} of {count(now.years, "year")} · {total} found so far`, if now.years > 0 then now.read / now.years else 0
	end
	local last = searches[#searches]
	local detail = if last and last.state == "stopped" then `stopped after {count(last.read, "year")}`
		elseif last and last.state == "failed" then last.error or "the search failed"
		elseif last then `{count(last.years, "year")} read`
		else ""
	if not last then
		-- Nothing was searched for: it is only a list.
		return if held.about.full then `The newest {counted(total, words)}` else counted(total, words), "", nil
	end
	local found = if held.about.full then `The first {counted(total, words)}` else counted(total, words)
	return if total == 0 then "Nothing found" else `{found} found`, detail, nil
end

-- What to say when there is no list to show: the title and what to do. `name`
-- is what the list is of.
local function without(said: any, name: string): (string?, string?)
	local state = said.state
	if state == "asking" then
		return `May the agent search {name}?`, "Answer the question over the message box."
	elseif state == "refused" then
		return `{name} is not shared`, `Ask the agent to search again, and connect {name} when the app asks.`
	elseif state == "off" then
		return `{name} is not shared`, "You turned it off. Turn it on in Settings, Connections."
	elseif state == "unavailable" then
		return "Nothing to show", said.error or `{name} can't be asked.`
	elseif state == "empty" then
		return "Nothing searched yet", "Ask the agent to find something. What it finds shows here."
	end
	return nil, nil
end

-- What stands where the rows would be when there are none: the props of an
-- `empty-state`. `held` has no row at all, or its filters leave none.
local function nothing(held: Held, refresh: boolean?, words: Words?): any
	local rows = words and words.many or (words and words.one or "message") .. "s"
	if #held.rows > 0 then
		return { icon = "list-filter", title = `No {rows} match`, message = "The filters or the words typed leave none.", action = "Show All", msg = "all" }
	end
	local searches: { any } = held.about.searches or {}
	local last = searches[#searches]
	local again = if refresh then "Refresh" else nil
	if running(held) then
		return { icon = "search", title = "Searching…", message = `{rows} show here as they are found.` }
	elseif last and last.state == "failed" then
		return { icon = "circle-x", title = "The search failed", message = last.error or "Ask the agent to try again.", action = again, msg = "refresh" }
	elseif last and last.state == "stopped" then
		return { icon = "circle-stop", title = `No {rows} yet`, message = "The search was stopped before it found any.", action = again, msg = "refresh" }
	elseif last then
		return { icon = "search-x", title = `No {rows} found`, message = "Ask the agent to search for something else.", action = again, msg = "refresh" }
	end
	return { icon = "inbox", title = `No {rows} yet`, action = again, msg = "refresh" }
end

local all = {
	nothing = nothing,
	new = new,
	hear = hear,
	take = take,
	day_of = day_of,
	shown = shown,
	by_year = by_year,
	by_sender = by_sender,
	running = running,
	progress = progress,
	without = without,
	count = count,
	counted = counted,
	named = named,
}

return component {
	title = "Listing Data",
	category = "Lists",
	icon = "mail-search",
	description = "The functions that hold, filter and count what a `listing` shows; it draws nothing.",
	when = "Inside `listing` and `listing-card` only, or a listing of your own look.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Holds what a search found", tone = "muted" } else all
	end,
}
