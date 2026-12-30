-- Messages stay in the local window. Start with an empty room for a new team.
local workspace = use "messaging-workspace"

return mod {
	tab = { title = "Studio · Sample", icon = "messages-square", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return workspace {
			id = "team", title = "Studio · Sample",
			rooms = {
				{ id = "design", name = "design", kind = "channel", topic = "Print proofs and revisions", messages = {
					{ id = "proof", author = "Lena", text = "Which cover should we print?", time = "09:30" },
					{ id = "navy", author = "Ari", text = "The navy one.", reply_to = "proof", time = "09:32" },
					{ id = "test", author = "Ari", text = "I left a test copy on the desk.", time = "10:15", reactions = { { emoji = "👍", count = 2 } } },
				} },
				{ id = "events", name = "open-studio", kind = "channel", unread = 1, messages = {
					{ id = "doors", author = "Mina", text = "Doors open at six.", time = "10:30" },
				} },
			},
		}
	end,
}
