-- How a `listing`'s comfortable look puts its rows together: the messages of
-- one subject as a thread, and what a subject line says of itself. It draws
-- nothing; `listing_threads {}` gives the functions.

export type Thread = { rows: { any }, key: string }
export type Threads = { list: { Thread }, rows: { any }, days: { [string]: number } }
export type Said = { title: string, project: string?, number: string?, state: string? }

-- A subject without what a reply or a forward put before it, and whether it
-- was a reply.
local function bare(subject: string): (string, boolean)
	local rest, reply = subject, false
	while true do
		local mark, after = string.match(rest, "^%s*(%a+):%s*(.*)$")
		local word = mark and string.lower(mark)
		if word ~= "re" and word ~= "fw" and word ~= "fwd" then
			return rest, reply
		end
		reply = reply or word == "re"
		rest = after :: string
	end
end

-- What GitHub and Netdata write into a subject, taken apart; any other
-- subject is its own title.
local function said(subject: string): Said
	local title = bare(subject)
	local project, rest = string.match(title, "^%[[^%]/%s]+/([^%]%s]+)%]%s*(.+)$")
	if project and rest then
		local named, number = string.match(rest, "^(.-)%s*%(%a+ (#%d+)%)$")
		return { title = named or rest, project = project, number = number }
	end
	local state, what, host = string.match(title, "^(Recovered), (.+), on (%S+)$")
	if not state then
		state, what, host = string.match(title, "^(Raised to %a+), (.+), on (%S+)$")
	end
	if state and what then
		return { title = what, project = host, state = state }
	end
	return { title = title }
end

-- `rows` (newest first) as threads, in the order of their newest message. A
-- subject someone replied to is one thread; without a reply, only the same
-- sender's messages are, so two shops' "Invoice" stay apart.
local function group(rows: { any }): Threads
	local replied: { [string]: boolean } = {}
	for _, row in rows do
		local title, reply = bare(row.subject or "")
		if reply then
			replied[title] = true
		end
	end
	local list: { Thread } = {}
	local by_key: { [string]: Thread } = {}
	local days: { [string]: number } = {}
	for _, row in rows do
		local title = bare(row.subject or "")
		local key = if title == "" then `#{row.id}` elseif replied[title] then title else `{title}\0{row.from or ""}`
		local thread = by_key[key]
		if not thread then
			thread = { rows = {}, key = key }
			by_key[key] = thread
			table.insert(list, thread)
		end
		table.insert(thread.rows, row)
		if row.day then
			days[row.day] = (days[row.day] or 0) + 1
		end
	end
	local ordered: { any } = {}
	for _, thread in list do
		table.move(thread.rows, 1, #thread.rows, #ordered + 1, ordered)
	end
	return { list = list, rows = ordered, days = days }
end

-- `group`, kept with what holds the list until its rows change.
local function of(held: any, rows: { any }): Threads
	local kept = held.threads
	if kept and kept.of == rows and kept.heard == held.heard then
		return kept.threads
	end
	local threads = group(rows)
	held.threads = { of = rows, heard = held.heard, threads = threads }
	return threads
end

local all = { of = of, said = said }

return component {
	title = "Listing Threads",
	category = "Lists",
	icon = "messages-square",
	description = "The functions that put a `listing`'s messages together as threads and read what a subject line says; it draws nothing.",
	when = "Inside `listing` only, in its comfortable look.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Puts messages of one subject together", tone = "muted" } else all
	end,
}
