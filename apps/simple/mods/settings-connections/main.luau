-- Settings, Connections, Add: what Simple can connect to. The app itself
-- draws the list of what is connected, and shows this page, by its name, for
-- Add. The `accounts`, `mcp` and `telegram` providers trust it, so it is
-- `guarded`.

local connection_catalogue = use "connection-catalogue"

local CATALOGUE = "connection-catalogue#page"

-- What an agent passes for a chat and an account: `window-7 fastmail`.
local function named(value: string?): (string?, string?)
	return string.match(value or "", "^(%S+) (%S+)$")
end

type Server = { name: string, enabled: boolean, state: string, auth: string, binding: string? }

local function sign_in_id(server: Server): string?
	if not server.enabled or server.state ~= "sign_in" or server.auth ~= "oauth" or not server.binding then
		return nil
	end
	return `{server.name} {server.binding}`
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

-- What each command of an agent's has `provider:mcp` do, and, of one done only
-- once the user said yes, what it asks them.
-- Adding one is the shell's `add_mcp_server`.
local CHANGES: { [string]: { does: string, asks: string?, yes: string? } } = {
	turn_on_mcp_server = { does = "enable", yes = "Turn On", asks = "Turn on the MCP server “%s” for every chat?" },
	turn_off_mcp_server = { does = "disable" },
	remove_mcp_server = { does = "remove", yes = "Remove", asks = "Remove the MCP server “%s” from every chat?" },
	import_mcp_server = { does = "import", yes = "Add", asks = "Add the MCP server “%s” (%s), set up in %s, for every chat?" },
	sign_in_to_mcp_server = { does = "sign_in", yes = "Sign In", asks = "Sign in to the MCP server “%s” at %s?" },
}

return mod {
	title = "Connections",
	region = "settings",
	order = 1,
	guarded = true,
	tab = { title = "Connections", icon = "link" },
	-- Told as the page shows, to read how each server stands now.
	subscribe = { "app/window" },
	styles = { [".settings-body"] = { padding = { 4, 16, 20, 16 } } },

	-- Never a token: signing in is the user's, on this page, which the shell's
	-- `show_accounts` opens. The app asks them before what gives a
	-- chat more, or cannot be taken back. Adding a
	-- server is the shell's `add_mcp_server`.
	agents = {
		-- What it shows is there to point at; a click there asks the user.
		view = "ask",
		commands = {
			{ name = "sign_out", about = "Sign out of an account: no chat can use it until the user signs in again.", msg = "sign-out", value = "a service's `id`", asks = true },
			{ name = "take_back_account", about = "Stop a chat from using an account.", msg = "revoke", value = "a `party` in `grants`, a space, and its `account`" },
			{ name = "allow_account", about = "Let a chat use an account the user refused it before. Only when they ask for that.", msg = "allow", value = "a `party` in `denied`, a space, and its `account`", asks = true },
			{ name = "turn_on_mcp_server", about = "Turn an MCP server on.", msg = "enable", value = "its `name` in `servers`", asks = true },
			{ name = "turn_off_mcp_server", about = "Turn an MCP server off. It stays in the list.", msg = "disable", value = "its `name` in `servers`" },
			{ name = "remove_mcp_server", about = "Take an MCP server off the list.", msg = "remove", value = "its `name` in `servers`", asks = true },
			{ name = "import_mcp_server", about = "Add an MCP server found in another app's settings.", msg = "import", value = "its `id` in `imports`", asks = true },
			{ name = "sign_in_to_mcp_server", about = "Start signing in to an MCP server; the user finishes in their browser.", msg = "sign_in", value = "its `sign_in_id` in `servers`", asks = true },
		},
		tells = function(_, app)
			local accounts: any = app.accounts or {}
			local services: { any } = {}
			for _, service in accounts.services or {} do
				table.insert(services, { id = service.id, name = service.name, status = service.auth.status })
			end
			local servers: { any } = {}
			local imports: { any } = {}
			for _, server in (app.mcp and app.mcp.servers) or {} do
				table.insert(servers, { name = server.name, target = server.target, on = server.enabled, state = server.state, sign_in_id = sign_in_id(server) })
			end
			for _, found in (app.mcp and app.mcp.imports) or {} do
				table.insert(imports, { id = found.id, name = found.name, target = found.target, source = found.source })
			end
			return { services = services, grants = accounts.grants, denied = accounts.denied, unsaved = accounts.unsaved, servers = servers, imports = imports }
		end,
		question = function(_, app, command: string, value: string?): (string?, string?)
			local change = CHANGES[command]
			if change and change.asks then
				if command == "import_mcp_server" then
					-- Two apps may each have one of a name: say which this is.
					for _, found in (app.mcp and app.mcp.imports) or {} do
						if found.id == value then
							return string.format(change.asks, found.name, found.target, found.source), change.yes
						end
					end
					return nil, nil
				end
				for _, server in (app.mcp and app.mcp.servers) or {} do
					if change.does == "sign_in" then
						if value and sign_in_id(server) == value then
							return string.format(change.asks, server.name, server.target), change.yes
						end
					elseif server.name == value then
						return string.format(change.asks, server.name), change.yes
					end
				end
				return nil, nil
			elseif command == "sign_out" then
				local name = service_name(app, value)
				return if name then `Sign out of {name}? No chat can use it until you sign in again.` else nil, "Sign Out"
			end
			local party, account = named(value)
			local name = service_name(app, account)
			if not party or not name then
				return nil, nil
			end
			return `Allow {who(app, party)} to use your {name} account?`, nil
		end,
	},

	update = function(state, msg)
		if type(msg) ~= "table" then
			return state, nil
		elseif msg.topic == "app/window" then
			return state, { { to = CATALOGUE, msg = "look" } }
		elseif msg.reply == "agent" then
			-- The agent heard `Done.` as it asked: the page says what went wrong.
			if not msg.ok then
				return state, { { to = CATALOGUE, msg = { agent_problem = msg.error or "That did not work." } }, { to = "app:window", msg = { open = "settings-connections" } } }
			end
		elseif msg.msg == "sign_in" then
			local name, binding = named(msg.value)
			if name and binding then
				return state, { { to = "provider:mcp", msg = { sign_in = name, binding = binding, id = "agent" } } }
			end
		elseif msg.msg == "sign-out" then
			return state, { { to = "provider:accounts", msg = { account = msg.value, sign_out = true } } }
		elseif msg.msg == "revoke" or msg.msg == "allow" then
			local party, account = named(msg.value)
			if party and account then
				return state, { { to = "provider:accounts", msg = { [msg.msg] = party, account = account } } }
			end
		else
			for _, change in CHANGES do
				if msg.msg == change.does and msg.value then
					return state, { { to = "provider:mcp", msg = { [change.does] = msg.value, id = "agent" } } }
				end
			end
		end
		return state, nil
	end,

	view = function(_, app)
		return ui.column {
			class = "settings-body",
			grow = true,
			scroll = true,
			connection_catalogue { id = "page", accounts = app.accounts, mcp = app.mcp, telegram = app.telegram },
		}
	end,
}
