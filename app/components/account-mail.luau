-- The mail of an account the user signed in to (Fastmail, over JMAP), as a
-- `listing`: the inbox, or a search that reads one year at a time, newest
-- first. It asks the `accounts` provider, which adds the credentials and asks
-- the user before a chat's first use. It only reads: opening a message does
-- not mark it as read.

local listing = use "listing"
local listing_data = use "listing-data"
local data: any = listing_data {}

type Props = {
	id: string?,
	account: string?,
	search: any,
	pick: string?,
	look: string?,
	limit: number?,
	to: string?,
}

type State = {
	id: string,
	-- Which reading this is: answers to an earlier one are dropped.
	run: number,
	-- What the last answer changed, so that it draws.
	heard: number,
	look: string?,
}

type Mail = {
	account: string?,
	items: { any },
	known: { [string]: boolean },
	hits: { any },
	searches: { any },
	first: number?,
	last: number?,
	full: boolean?,
	loading: boolean,
	problem: string?,
	-- How many of `items` and `hits` the listing was told.
	told: number,
	linked: number,
	afresh: boolean,
	-- What it was asked for, by `asked`.
	asked: string?,
}

local USING = { "urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail" }
-- How many messages are read of the inbox, and of each year of a search.
local INBOX, YEAR = 200, 100
-- How many a listing holds, and is told of at once: a message carries no more
-- than 10,000 values.
local MOST, CHUNK = 3000, 300
-- The longest text shown of a message.
local LONGEST = 200_000

-- By the component's id; mail is never in the state, which is saved to disk.
local boxes: { [string]: Mail } = {}

local function fresh(): Mail
	return { items = {}, known = {}, hits = {}, searches = {}, loading = true, problem = nil, told = 0, linked = 0, afresh = true }
end

local function box(state: State): Mail
	local mail = boxes[state.id] or fresh()
	boxes[state.id] = mail
	return mail
end

-- What `search` asks for, one text or several.
local function texts(props: Props): { string }
	local list: { string } = {}
	for _, text in if type(props.search) == "table" then props.search else { props.search } do
		if type(text) == "string" and string.match(text, "%S") then
			table.insert(list, text)
		end
	end
	return list
end

-- What the mail is asked for by, as one text: it is read anew when it changes.
local function asked(props: Props): string
	return `{props.account or "fastmail"}\n{props.limit or INBOX}\n{table.concat(texts(props), "\n")}`
end

-- The listing's id. Another request or pick makes another listing, which
-- says it is there (`watch`): that is how a change of the props is heard.
local function list_id(props: Props): string
	local sum = 0
	for _, byte in { string.byte(`{string.sub(asked(props), 1, 2000)}\n{props.pick or ""}`, 1, -1) } do
		sum = (sum * 31 + byte) % 4294967296
	end
	return `list-{string.format("%x", sum)}`
end

-- `from:alice has:attachment "washing machine"` as JMAP's conditions.
local FIELDS = { from = "from", to = "to", cc = "cc", subject = "subject", body = "body" }
local function conditions(text: string): { any }
	local list: { any } = {}
	-- Spaces inside quotes stay with their words.
	local quoted = string.gsub(text, '"([^"]*)"', function(words: string): string
		return (string.gsub(words, "%s", "\1"))
	end)
	for word in string.gmatch(quoted, "%S+") do
		local plain = string.gsub(word, "\1", " ")
		local name, value = string.match(plain, "^(%a+):(.+)$")
		local day = value and string.match(value, "^%d%d%d%d%-%d%d%-%d%d$")
		if name and value and FIELDS[name] then
			table.insert(list, { [FIELDS[name]] = value })
		elseif name == "has" and value == "attachment" then
			table.insert(list, { hasAttachment = true })
		elseif (name == "after" or name == "before") and day then
			table.insert(list, { [name :: string] = `{day}T00:00:00Z` })
		else
			table.insert(list, { text = plain })
		end
	end
	return list
end

local function ask(state: State, props: Props, step: any, body: any): any
	step.run = state.run
	return {
		to = props.to or "provider:accounts",
		msg = {
			id = step,
			request = { account = props.account or "fastmail", path = if body then "/jmap/api/" else "/jmap/session", body = body },
		},
	}
end

local ROW = { "subject", "from", "receivedAt", "preview", "size", "hasAttachment", "keywords" }

-- The calls that find messages and read `properties` of each, the latter as
-- `id`.
local function find(account: string?, id: string, filter: any, limit: number, oldest: boolean, properties: { string }): (any, any)
	return { "Email/query", { accountId = account, filter = filter, sort = { { property = "receivedAt", isAscending = oldest } }, limit = limit }, `{id}-ids` },
		{ "Email/get", { accountId = account, ["#ids"] = { resultOf = `{id}-ids`, name = "Email/query", path = "/ids" }, properties = properties }, id }
end

-- The messages that pass `filter`, with what a row shows of each.
local function query(state: State, props: Props, step: any, filter: any, limit: number): any
	local ids, rows = find(box(state).account, "rows", filter, limit, false, ROW)
	return ask(state, props, step, { using = USING, methodCalls = { ids, rows } })
end

-- The oldest message and the newest, for the years there are to read.
local function span(state: State, props: Props): any
	local account = box(state).account
	local old, oldest = find(account, "oldest", nil, 1, true, { "receivedAt" })
	local new, newest = find(account, "newest", nil, 1, false, { "receivedAt" })
	return ask(state, props, { step = "span" }, { using = USING, methodCalls = { old, oldest, new, newest } })
end

local function year_of(got: any): number?
	local email = got and got.list and got.list[1]
	return if email then tonumber(string.sub(email.receivedAt or "", 1, 4)) else nil
end

-- The result of the call `id`, or why there is none.
local function result(body: any, id: string): (any, string?)
	for _, call in (type(body) == "table" and body.methodResponses) or {} do
		if call[1] == "error" then
			return nil, call[2] and (call[2].description or call[2].type) or "the mail server refused"
		elseif call[3] == id then
			return call[2], nil
		end
	end
	return nil, "the mail server gave no answer"
end

local function size(bytes: number?): string
	local number = bytes or 0
	return if number >= 1_000_000 then string.format("%.1fM", number / 1_000_000) else `{math.max(1, math.floor(number / 1000))}k`
end

local function who(person: any): string
	return if person == nil then "" elseif person.name and person.name ~= "" then person.name else person.email or ""
end

local function people(list: any): string?
	local names: { string } = {}
	for _, person in list or {} do
		table.insert(names, if person.name and person.name ~= "" and person.email then `{person.name} <{person.email}>` else who(person))
	end
	return if #names > 0 then table.concat(names, ", ") else nil
end

-- Adds what a query found; how many, for the search at `place`.
local function add(mail: Mail, list: { any }, place: number?): number
	for _, email in list do
		if not mail.known[email.id] and #mail.items >= MOST then
			mail.full = true
			continue
		elseif not mail.known[email.id] then
			mail.known[email.id] = true
			table.insert(mail.items, {
				id = email.id,
				from = who(email.from and email.from[1]),
				subject = if email.subject and email.subject ~= "" then email.subject else "(no subject)",
				text = email.preview or "",
				sent = email.receivedAt,
				files = email.hasAttachment == true,
				unread = not (email.keywords and email.keywords["$seen"]),
				size = size(email.size),
			})
		end
		if place then
			table.insert(mail.hits, { place, email.id })
		end
	end
	return #list
end

-- Tells the listing what it has not heard, a part at a time.
local function news(state: State, props: Props): { any }
	local mail = box(state)
	local sends: { any } = {}
	repeat
		local rows, hits = {}, {}
		for index = mail.told + 1, math.min(#mail.items, mail.told + CHUNK) do
			table.insert(rows, mail.items[index])
		end
		for index = mail.linked + 1, math.min(#mail.hits, mail.linked + CHUNK) do
			table.insert(hits, mail.hits[index])
		end
		table.insert(sends, {
			to = `listing#{list_id(props)}`,
			msg = {
				listing = {
					state = "ready",
					afresh = mail.afresh,
					rows = rows,
					hits = hits,
					searches = mail.searches,
					first = mail.first,
					last = mail.last,
					full = mail.full,
					pick = props.pick,
					look = state.look or props.look,
				},
			},
		})
		mail.told += #rows
		mail.linked += #hits
		mail.afresh = false
	until mail.told >= #mail.items and mail.linked >= #mail.hits
	return sends
end

-- HTML as text: enough to read a message that has no text of its own.
local NAMED = { amp = "&", lt = "<", gt = ">", quot = '"', nbsp = " ", apos = "'", euro = "€", rsquo = "’", lsquo = "‘", ldquo = "“", rdquo = "”", hellip = "…", ndash = "–", mdash = "—" }
local function plain(html: string): string
	local text = html
	for _, tag in { "[hH][eE][aA][dD]", "[sS][tT][yY][lL][eE]", "[sS][cC][rR][iI][pP][tT]" } do
		text = string.gsub(text, `<{tag}[%s>].-</{tag}>`, "")
	end
	text = string.gsub(text, "<!%-%-.-%-%->", "")
	text = string.gsub(text, "%s+", " ")
	text = string.gsub(text, "<%s*/?%s*(%w+)[^>]*>", function(tag: string)
		local name = string.lower(tag)
		return if name == "br" or name == "p" or name == "div" or name == "tr" or name == "li" or string.match(name, "^h%d$") then "\n" else ""
	end)
	text = string.gsub(text, "&#(%d+);", function(code: string)
		local number = tonumber(code) or 0
		return if number > 31 and number < 0xD800 then utf8.char(number) else ""
	end)
	text = string.gsub(text, "&(%a+);", function(name: string)
		return NAMED[name] or `&{name};`
	end)
	text = string.gsub(text, " *\n *", "\n")
	text = string.gsub(text, "\n\n\n+", "\n\n")
	return (string.match(text, "^%s*(.-)%s*$")) or ""
end

local function message(email: any): any
	local text, cut = "", false
	for _, part in email.textBody or {} do
		local value = email.bodyValues and email.bodyValues[part.partId]
		if value then
			text ..= if part.type == "text/html" then plain(value.value) else value.value
			cut = cut or value.isTruncated == true
		end
	end
	local files: { any } = {}
	for _, part in email.attachments or {} do
		-- The provider has no way to fetch one yet.
		table.insert(files, { name = part.name or "attachment", size = size(part.size), opens = false, saves = false })
	end
	local from = email.from and email.from[1]
	local day = data.day_of(email.receivedAt)
	local time = string.match(email.receivedAt or "", "T(%d+:%d+)")
	return {
		id = email.id,
		subject = email.subject,
		from = people(email.from),
		name = who(from),
		email = from and from.email,
		to = people(email.to),
		cc = people(email.cc),
		date = if day and time then `{day}, {time} UTC` else email.receivedAt,
		text = text,
		cut = cut,
		files = files,
	}
end

-- Reads the mail anew: the account first, then what is asked for.
local function begin(state: State, props: Props): (State, { any })
	state.run += 1
	local before = box(state)
	local mail = fresh()
	-- What is there stays until its answer comes.
	mail.items, mail.known, mail.told = before.items, before.known, before.told
	mail.afresh = before.afresh
	mail.asked = asked(props)
	boxes[state.id] = mail
	return state, { ask(state, props, { step = "session" }, nil) }
end

local function fail(state: State, why: string): State
	local mail = box(state)
	mail.loading, mail.problem = false, why
	for _, search in mail.searches do
		if search.state == "running" then
			search.state, search.error = "failed", why
		end
	end
	return state
end

-- The next year of the search that runs, or the next search.
local function read_on(state: State, props: Props): (State, { any })
	local mail = box(state)
	for place, search in mail.searches do
		if search.state == "running" then
			if search.read < search.years then
				local year = (mail.last :: number) - search.read
				search.reading = year
				local list = conditions(search.text)
				-- JMAP's `before` leaves out its moment, and `after` takes it.
				table.insert(list, { after = `{year}-01-01T00:00:00Z` })
				table.insert(list, { before = `{year + 1}-01-01T00:00:00Z` })
				return state, { query(state, props, { step = "year", place = place }, { operator = "AND", conditions = list }, YEAR) }
			end
			search.state, search.reading = "done", nil
		elseif search.state == "waiting" then
			search.state = "running"
			return read_on(state, props)
		end
	end
	mail.loading = false
	return state, {}
end

local function inbox_limit(props: Props): number
	return math.clamp(props.limit or INBOX, 1, 500)
end

local function hear(state: State, msg: any, props: Props): (State, { any })
	local mail, step = box(state), msg.reply
	if type(step) ~= "table" or step.run ~= state.run then
		return state, {}
	end
	state.heard += 1
	local problem = msg.error or (type(msg.status) == "number" and msg.status >= 400 and `the mail server answered {msg.status}`) or nil
	if step.step == "message" then
		local got, refused = nil, problem
		if not refused then
			got, refused = result(msg.body, "a")
		end
		local email = got and got.list and got.list[1]
		local told = if email then message(email) else { id = step.id, error = refused or "This message is gone." }
		return state, { { to = `listing#{list_id(props)}`, msg = { message = told } } }
	elseif problem then
		return fail(state, problem), {}
	elseif step.step == "session" then
		mail.account = type(msg.body) == "table" and msg.body.primaryAccounts and msg.body.primaryAccounts[USING[2]] or nil
		if not mail.account then
			return fail(state, "This account has no mail, or its token does not allow reading it."), {}
		end
		mail.items, mail.known, mail.told, mail.afresh = {}, {}, 0, true
		if #texts(props) > 0 then
			return state, { span(state, props) }
		end
		return state, { ask(state, props, { step = "mailbox" }, { using = USING, methodCalls = { { "Mailbox/query", { accountId = mail.account, filter = { role = "inbox" } }, "a" } } }) }
	elseif step.step == "mailbox" then
		local got, refused = result(msg.body, "a")
		local inbox = got and got.ids and got.ids[1]
		if not inbox then
			return fail(state, refused or "This account has no inbox."), {}
		end
		return state, { query(state, props, { step = "inbox" }, { inMailbox = inbox }, inbox_limit(props)) }
	end
	if step.step == "span" then
		local oldest, refused = result(msg.body, "oldest")
		local first, last = year_of(oldest), year_of((result(msg.body, "newest")))
		if refused then
			return fail(state, refused), {}
		elseif not first or not last then
			mail.loading = false
			return state, {}
		end
		-- Mail with no date of its own is from 1970, before there was any.
		mail.first, mail.last = math.clamp(first, 1980, math.max(last, 1980)), math.max(last, 1980)
		for _, text in texts(props) do
			table.insert(mail.searches, { text = text, state = "waiting", found = 0, read = 0, years = (mail.last :: number) - (mail.first :: number) + 1 })
		end
		return read_on(state, props)
	end
	local got, refused = result(msg.body, "rows")
	if not got then
		return fail(state, refused or "the mail server gave no answer"), {}
	elseif step.step == "inbox" then
		mail.full = add(mail, got.list or {}) >= inbox_limit(props)
		mail.loading = false
	elseif step.step == "year" then
		local search = mail.searches[step.place]
		local found = add(mail, got.list or {}, step.place)
		search.found += found
		search.more = search.more or found >= YEAR
		search.read += 1
		if search.state == "stopped" then
			return state, {}
		end
		return read_on(state, props)
	end
	return state, {}
end

return component {
	title = "Account Mail",
	category = "Accounts",
	icon = "mail",
	description = "The mail of an account the user signed in to, such as Fastmail: the inbox, or a search through all its years with its progress, as a `listing` with the open message beside it.",
	when = "Showing the user's own mail from an account in the `accounts` provider. It asks for it, holds it and draws it: write no requests of your own for that. For mail from anywhere else fill a `listing`.",
	props = {
		["id"] = "an id of its own",
		["account"] = "the account's id in `accounts` (default \"fastmail\"), one that speaks JMAP",
		["search"] = "words to search all mail for, one text or a list of them, with from: to: cc: subject: body: has:attachment after:2024-01-31 before: and \"exact words\"; without it, the inbox",
		["pick"] = "the id of the message that answers what was asked: marked, and opened",
		["look"] = "\"comfortable\" (default) or \"console\"",
		["limit"] = "how many messages of the inbox (default 200, at most 500)",
		["to"] = "where its requests go (default \"provider:accounts\"; \"parent\" sends them to the mod, as a demo does)",
	},
	example = { id = "example", to = "parent" },
	usage = [[
local account_mail = use "account-mail"
account_mail { id = "inbox" }

-- What a search finds, a year at a time:
account_mail { id = "found", search = { "washing machine", "from:darty has:attachment" } }
]],
	-- It reads the user's mail as its mod: no other mod may drive it.
	guarded = true,

	init = function(previous: State?, props: Props)
		local state: State = previous or { id = props.id or "mail", run = 0, heard = 0 }
		return begin(state, props)
	end,

	update = function(state: State, msg: any, props: Props)
		local mail = box(state)
		if msg == "refresh" then
			return begin(state, props)
		elseif type(msg) ~= "table" then
			return state
		elseif msg.watch and mail.asked ~= asked(props) then
			boxes[state.id] = nil
			return begin(state, props)
		elseif msg.watch then
			-- A listing just drawn knows nothing yet.
			mail.told, mail.linked, mail.afresh = 0, 0, true
			return state, news(state, props)
		elseif msg.look then
			state.look = msg.look
			return state, news(state, props)
		elseif msg.stop then
			for _, search in mail.searches do
				if search.state == "running" or search.state == "waiting" then
					search.state, search.reading = "stopped", nil
				end
			end
			mail.loading = false
			state.heard += 1
			return state, news(state, props)
		elseif msg.reply then
			local _, sends = hear(state, msg, props)
			for _, send in news(state, props) do
				table.insert(sends, send)
			end
			return state, sends
		elseif msg.open and mail.account then
			return state,
				{
					ask(state, props, { step = "message", id = msg.open }, {
						using = USING,
						methodCalls = {
							{
								"Email/get",
								{
									accountId = mail.account,
									ids = { msg.open },
									properties = { "subject", "from", "to", "cc", "receivedAt", "bodyValues", "textBody", "attachments" },
									bodyProperties = { "partId", "type", "name", "size" },
									fetchTextBodyValues = true,
									maxBodyValueBytes = LONGEST,
								},
								"a",
							},
						},
					}),
				}
		end
		return state
	end,

	build = function(props: Props, state: State)
		local mail = box(state)
		local empty = if mail.problem then { title = "No mail to show", message = mail.problem, icon = "circle-alert" }
			elseif #mail.searches > 0 and not mail.loading then { title = "Nothing found", message = "Words match as they are: try others." }
			elseif mail.loading then { title = "Reading your mail", message = "If the app asks whether this may use your account, answer there.", icon = "mail", busy = true }
			else { title = "The inbox is empty", icon = "inbox" }
		return listing {
			id = list_id(props),
			source = "parent",
			words = { one = "message", source = props.account or "fastmail" },
			empty = empty,
			refresh = true,
		}
	end,
}
