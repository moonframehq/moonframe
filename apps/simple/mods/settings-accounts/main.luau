-- Settings, Accounts: the services Simple is signed in to and the chats that
-- may use each. `region = "settings"` makes it a page of the app's Settings
-- window. The `accounts` provider trusts it, so it is `guarded`.

local account_asks = use "account-asks"

-- What an agent passes for a chat and an account: `window-7 fastmail`.
local function named(value: string?): (string?, string?)
	return string.match(value or "", "^(%S+) (%S+)$")
end

local function service_name(app: any, id: string?): string?
	for _, service in (app.accounts and app.accounts.services) or {} do
		if service.id == id then
			return service.name
		end
	end
	return nil
end

-- The chat whose window `party` is, as the user knows it.
local function who(app: any, party: string): string
	for _, chat in (app.chat and app.chat.chats) or {} do
		if chat.owner == "shell" and string.match(chat.cwd or "", "window%-%d+$") == party then
			return `the chat “{(chat.view and chat.view.title) or "New chat"}”`
		end
	end
	return `“{party}”`
end

return mod {
	title = "Accounts",
	region = "settings",
	order = 1,
	guarded = true,
	tab = { title = "Accounts", icon = "key-round" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	-- Never a token: signing in is the user's, on the page the shell's
	-- `show_accounts` opens. The rest the app asks them each time.
	agents = {
		commands = {
			{ name = "sign_out", about = "Sign out of an account: no chat can use it until the user signs in again.", msg = "sign-out", value = "a service's `id`", asks = true },
			{ name = "take_back_account", about = "Stop a chat from using an account.", msg = "revoke", value = "a `party` in `grants`, a space, and its `account`", asks = true },
			{ name = "allow_account", about = "Let a chat use an account the user refused it before. Only when they ask for that.", msg = "allow", value = "a `party` in `denied`, a space, and its `account`", asks = true },
		},
		tells = function(_, app)
			local accounts: any = app.accounts or {}
			local services: { any } = {}
			for _, service in accounts.services or {} do
				table.insert(services, { id = service.id, name = service.name, status = service.auth.status })
			end
			return { services = services, grants = accounts.grants, denied = accounts.denied, unsaved = accounts.unsaved }
		end,
		question = function(_, app, command: string, value: string?): string?
			if command == "sign_out" then
				local name = service_name(app, value)
				return if name then `Sign out of {name}? No chat can use it until you sign in again.` else nil
			end
			local party, account = named(value)
			local name = service_name(app, account)
			if not party or not name then
				return nil
			end
			return if command == "allow_account" then `Allow {who(app, party)} to use your {name} account?` else `Stop {who(app, party)} from using your {name} account?`
		end,
	},

	update = function(state, msg)
		if type(msg) ~= "table" then
			return state, nil
		elseif msg.msg == "sign-out" then
			return state, { { to = "provider:accounts", msg = { account = msg.value, sign_out = true } } }
		elseif msg.msg == "revoke" or msg.msg == "allow" then
			local party, account = named(msg.value)
			if party and account then
				return state, { { to = "provider:accounts", msg = { [msg.msg] = party, account = account } } }
			end
		end
		return state, nil
	end,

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
