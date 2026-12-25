-- Settings, Accounts: the services Simple is signed in to and the chats that
-- may use each. `region = "settings"` makes it a page of the app's Settings
-- window. The `accounts` provider trusts it, so it is `guarded`.

local account_asks = use "account-asks"

return mod {
	title = "Accounts",
	region = "settings",
	order = 1,
	guarded = true,
	tab = { title = "Accounts", icon = "key-round" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	view = function(_, app)
		return ui.column {
			class = "settings-body",
			grow = true,
			scroll = true,
			if app.accounts
				then account_asks { accounts = app.accounts, chats = {}, live = (app.chat and app.chat.chats) or {}, page = true }
				else ui.text { "This build keeps no accounts.", tone = "muted" },
		}
	end,
}
