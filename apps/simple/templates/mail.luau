-- Fictional correspondence only. A connected mailbox needs account approval.
local mailbox = use "mail-workspace"

local accounts = {
	{ id = "studio", name = "Studio · Sample", email = "studio@example.test", threads = {
		{ id = "poster", subject = "Proofs for the opening", unread = true, messages = {
			{ from = "Ari", email = "ari@example.test", time = "09:40", body = "Do you have the last poster proof? The doors open at six." },
			{ from = "Lena", email = "lena@example.test", time = "10:15", body = "Here it is. I changed the date and left the colors alone.",
				attachments = { { name = "Gallery proof.pdf" } } },
		} },
		{ id = "paper", from = "Mina", email = "mina@example.test", subject = "Paper delivery", time = "Yesterday",
			body = "The cream stock will arrive on Friday." },
		{ id = "invoice", from = "Ari", email = "ari@example.test", subject = "Print run", time = "Monday",
			body = "Approved for 120 copies.", folder = "archive" },
	} },
	{ id = "club", name = "Photo club · Sample", email = "club@example.test", threads = {
		{ id = "walk", from = "Jo", email = "jo@example.test", subject = "Saturday photo walk", unread = true,
			time = "08:30", body = "Meet by the bridge at two. Bring a tripod." },
	} },
}

return mod {
	tab = { title = "Sample mail", icon = "mail", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return mailbox { id = "mail", accounts = accounts }
	end,
}
