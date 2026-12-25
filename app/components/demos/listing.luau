-- A shop's invoices and what a search found in them. Click a row to open it,
-- a bar for its year, or press c for the console. "Search again" shows a
-- search going through the years, one a click.
local listing = use "listing"
local segmented = use "segmented"

local ROWS: { any } = {
	{ id = 1, from = "Harbour Power", subject = "March electricity", text = "64.20, paid by card", sent = "2026-03-14", files = true, size = "84k", unread = true },
	{ id = 2, from = "Northwind Air", subject = "Lisbon, two seats", text = "212.00, paid by card", sent = "2025-09-02", files = true, size = "120k" },
	{ id = 3, from = "Harbour Power", subject = "March electricity", text = "58.75, paid by card", sent = "2025-03-13", size = "81k" },
	{ id = 4, from = "Pixel Kitchen", subject = "A stand mixer", text = "349.00, two years of warranty", sent = "2023-11-24", files = true, size = "96k" },
	{ id = 5, from = "Oak & Sons", subject = "A desk, delivered", text = "480.00, by bank transfer", sent = "2022-06-08", size = "44k" },
	{ id = 6, from = "Pixel Kitchen", subject = "Knives, sharpened", text = "18.00, in cash", sent = "2022-02-19", size = "12k" },
}

type State = { look: string, read: number, message: any, saved: any }

return mod<<State>> {
	init = function(previous)
		return previous or { look = "comfortable", read = 5, message = nil, saved = {} }
	end,

	update = function(state, msg)
		if msg == "again" then
			state.read = if state.read == 5 then 1 else state.read + 1
		elseif msg == "stop" then
			state.read = 5
		elseif type(msg) == "table" and msg.open then
			local row = ROWS[msg.open]
			state.message = {
				id = row.id,
				subject = row.subject,
				from = row.from,
				email = "billing@example.com",
				to = "You",
				date = row.sent,
				text = `Thank you for your order.\n\n{row.text}.`,
				files = if row.files then { { name = "invoice.pdf", size = row.size, opens = true } } else {},
			}
		elseif type(msg) == "table" and (msg.save or msg.show) then
			local file = msg.save or msg.show
			state.saved[`{file.id}:{file.file}`] = { name = "invoice.pdf", opened = msg.show ~= nil }
		elseif type(msg) == "table" and msg.look then
			state.look = msg.look
		end
		return state
	end,

	view = function(state)
		local reading = 2026 - state.read
		local rows: { any } = {}
		for _, row in ROWS do
			if state.read == 5 or (tonumber(string.sub(row.sent, 1, 4)) :: number) > reading then
				table.insert(rows, row)
			end
		end
		return ui.column {
			grow = true,
			gap = "normal",
			ui.row {
				gap = "normal",
				segmented { selected = state.look, event = "look", options = { { id = "comfortable", label = "Comfortable" }, { id = "console", label = "Console" } } },
				ui.button { if state.read < 5 then "Read the next year" else "Search again", small = true, variant = "outline", msg = "again" },
			},
			ui.column {
				height = 480,
				style = { border = "all", border_color = "border", radius = 10, clip = true },
				listing {
					id = state.look,
					look = state.look,
					words = { one = "invoice", who = "SHOP", what = "FOR" },
					items = rows,
					message = state.message,
					saved = state.saved,
					pick = 4,
					first = 2022,
					last = 2026,
					searches = { { text = "card or cash", state = if state.read < 5 then "running" else "done", found = #rows, read = state.read, years = 5, reading = reading } },
				},
			},
		}
	end,
}
