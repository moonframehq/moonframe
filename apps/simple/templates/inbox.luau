local listing = use "listing"
local segmented = use "segmented"

-- Items have their full body here, so opening one requires no external request.
local mail = {
	{ id = "print", from = "Ari", subject = "Revised print proofs", sent = "2026-03-04", unread = true, body = "We corrected the blue in the cover proof. Can you check it before Thursday?" },
	{ id = "visit", from = "Bea", subject = "Studio visit", sent = "2026-02-27", body = "Meet by the glass doors at ten. Bring the new paper samples." },
	{ id = "quote", from = "Ari", subject = "Winter price list", sent = "2025-12-07", body = "The minimum print run drops to 25 copies in January." },
}
local articles = {
	{ id = "ink", from = "Print Journal", subject = "A second life for ink", sent = "2026-03-01", body = "A small cooperative pools the unused ink from local presses to create one new color each season." },
	{ id = "night", from = "City Desk", subject = "After hours at the bindery", sent = "2026-02-26", body = "The old bindery is opening its doors to night classes. This month’s workshops cover hand stitching and case binding." },
}

return mod<<any>> {
	tab = { title = "Reader", icon = "mail", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { folder = "Mail" } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.select then state.folder = msg.select end
	end,
	view = function(state)
		local news = state.folder == "Articles"
		return ui.column { grow = true,
			ui.row { padding = "normal", align = "center",
				ui.text { "Demo archive", weight = "semibold" }, ui.spacer(),
				segmented { selected = state.folder, options = { { label = "Mail" }, { label = "Articles" } } },
			},
			listing { id = state.folder, items = if news then articles else mail, words = { one = if news then "article" else "email" } },
		}
	end,
}
