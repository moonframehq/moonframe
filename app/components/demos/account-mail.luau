-- An account's inbox and a search of all its years, with this demo playing
-- the mail server. In an app, leave out `to`: the `accounts` provider asks
-- the real one.
local account_mail = use "account-mail"
local segmented = use "segmented"

local MAIL: { any } = {
	{ id = "m1", from = "Priya Shah", subject = "Photos from the weekend", preview = "Uploaded the album, there's one of you on the boat.", at = "2026-11-28T09:12:00Z", new = true },
	{ id = "m2", from = "Home Insurance", subject = "Renewal: check your appliances", preview = "Washing machine (2024), dishwasher (2022). Tell us what changed.", at = "2026-09-19T08:00:00Z", file = "renewal.pdf" },
	{ id = "m3", from = "Leo Martin", subject = "Re: laundry", preview = "Ours died too. Get one with a five year warranty.", at = "2025-02-03T18:40:00Z" },
	{ id = "m4", from = "Pixel Appliances", subject = "Your invoice 4471", preview = "Washing machine, 549.00. Two years of warranty.", at = "2024-03-14T17:22:00Z", file = "invoice-4471.pdf" },
	{ id = "m5", from = "Pixel Appliances", subject = "Your delivery is confirmed", preview = "Your washing machine comes on Tuesday, between 8 and 12.", at = "2024-03-15T10:05:00Z" },
}

local function email(one: any): any
	return {
		id = one.id,
		subject = one.subject,
		from = { { name = one.from, email = "hello@example.com" } },
		to = { { name = "You", email = "you@example.com" } },
		receivedAt = one.at,
		preview = one.preview,
		size = 84000,
		hasAttachment = one.file ~= nil,
		keywords = if one.new then {} else { ["$seen"] = true },
		textBody = { { partId = "1", type = "text/plain" } },
		bodyValues = { ["1"] = { value = `Hello,\n\n{one.preview}\n\n{one.from}` } },
		attachments = if one.file then { { name = one.file, size = 84000 } } else {},
	}
end

-- The newest messages that pass a JMAP filter, as far as this demo needs.
local function matching(filter: any): { any }
	local list: { any } = {}
	for _, one in MAIL do
		local fits = true
		for _, condition in filter and filter.conditions or {} do
			local words = string.lower(`{one.from} {one.subject} {one.preview}`)
			fits = fits and (condition.text == nil or string.find(words, string.lower(condition.text), 1, true) ~= nil)
			fits = fits and (condition.after == nil or one.at >= condition.after) and (condition.before == nil or one.at < condition.before)
		end
		if fits then
			table.insert(list, email(one))
		end
	end
	return list
end

local function respond(request: any): any
	if request.body == nil then
		return { primaryAccounts = { ["urn:ietf:params:jmap:mail"] = "demo" } }
	end
	local answers: { any } = {}
	local found: { any } = {}
	for _, call in request.body.methodCalls do
		local name, args, id = call[1], call[2], call[3]
		if name == "Mailbox/query" then
			table.insert(answers, { name, { ids = { "inbox" } }, id })
		elseif name == "Email/query" then
			found = matching(args.filter)
			if args.sort[1].isAscending then
				found = { email(MAIL[4]) }
			end
		elseif args.ids then
			for _, one in MAIL do
				if one.id == args.ids[1] then
					table.insert(answers, { name, { list = { email(one) } }, id })
				end
			end
		else
			table.insert(answers, { name, { list = found }, id })
		end
	end
	return { methodResponses = answers }
end

type State = { shows: string }

return mod<<State>> {
	init = function(previous)
		return previous or { shows = "search" }
	end,

	update = function(state, msg)
		if type(msg) == "table" and msg.request then
			return state, { { to = `account-mail#{state.shows}`, msg = { reply = msg.id, ok = true, status = 200, body = respond(msg.request) } } }
		elseif type(msg) == "table" and msg.shows then
			state.shows = msg.shows
		end
		return state
	end,

	view = function(state)
		local search = state.shows == "search"
		return ui.column {
			grow = true,
			gap = "normal",
			ui.row { segmented { selected = state.shows, event = "shows", options = { { id = "search", label = "A search" }, { id = "inbox", label = "The inbox" } } } },
			ui.column {
				height = 480,
				style = { border = "all", border_color = "border", radius = 10, clip = true },
				account_mail {
					id = state.shows,
					to = "parent",
					search = if search then "\"washing machine\"" else nil,
					pick = if search then "m4" else nil,
				},
			},
		}
	end,
}
