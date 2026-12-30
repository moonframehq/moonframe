-- Fictional local contacts. No messages leave this window.
local workspace = use "messaging-workspace"

return mod {
	tab = { title = "Sample contacts", icon = "message-circle", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return workspace {
			id = "contacts", mode = "relay", title = "Sample contacts",
			rooms = {
				{ id = "lena", name = "Lena", kind = "dm", messages = {
					{ id = "where", mine = true, text = "Do you still have the gallery keys?", time = "13:20" },
					{ id = "keys", text = "Yes, I can drop them off at four.", time = "13:25" },
				} },
				{ id = "ari", name = "Ari", kind = "dm", unread = 1, messages = {
					{ id = "poster", text = "Can we go over the proofs again?", time = "13:45" },
				} },
			},
		}
	end,
}
