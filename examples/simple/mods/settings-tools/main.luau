-- Settings, Tools: the user's MCP servers, as the plug button shows them.
-- The `mcp` provider takes changes from it, so it is `guarded`.

local mcp_servers = use "mcp-servers"

-- What an agent may ask, each once the user said yes, to what it asks them.
-- Adding one is the shell's `add_mcp_server`.
local CHANGES: { [string]: { does: string, asks: string } } = {
	turn_on_mcp_server = { does = "enable", asks = "Turn on the MCP server “%s” for every chat, here and in Sheprd?" },
	turn_off_mcp_server = { does = "disable", asks = "Turn off the MCP server “%s” for every chat, here and in Sheprd?" },
	remove_mcp_server = { does = "remove", asks = "Remove the MCP server “%s” from every chat, here and in Sheprd?" },
	import_mcp_server = { does = "import", asks = "Add the MCP server “%s” from another app's settings, for every chat?" },
	sign_in_to_mcp_server = { does = "sign_in", asks = "Sign in to the MCP server “%s”?" },
}

return mod {
	title = "Tools",
	region = "settings",
	order = 2,
	guarded = true,
	tab = { title = "Tools", icon = "plug" },
	-- Told as the page shows, to ask Sheprd how each server stands now.
	subscribe = { "app/window" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	agents = {
		commands = {
			{ name = "turn_on_mcp_server", about = "Turn an MCP server on.", msg = "enable", value = "its `name` in `servers`", asks = true },
			{ name = "turn_off_mcp_server", about = "Turn an MCP server off. It stays in the list.", msg = "disable", value = "its `name` in `servers`", asks = true },
			{ name = "remove_mcp_server", about = "Take an MCP server off the list.", msg = "remove", value = "its `name` in `servers`", asks = true },
			{ name = "import_mcp_server", about = "Add an MCP server found in another app's settings.", msg = "import", value = "its `name` in `imports`", asks = true },
			{ name = "sign_in_to_mcp_server", about = "Start signing in to an MCP server; the user finishes in their browser.", msg = "sign_in", value = "its `name` in `servers`", asks = true },
		},
		tells = function(_, app)
			local servers: { any } = {}
			local imports: { any } = {}
			for _, server in (app.mcp and app.mcp.servers) or {} do
				table.insert(servers, { name = server.name, target = server.target, on = server.enabled, state = server.state })
			end
			for _, found in (app.mcp and app.mcp.imports) or {} do
				table.insert(imports, { name = found.name, target = found.target, source = found.source })
			end
			return { servers = servers, imports = imports }
		end,
		question = function(_, app, command: string, value: string?): string?
			local change = CHANGES[command]
			local list = app.mcp and (if command == "import_mcp_server" then app.mcp.imports else app.mcp.servers)
			for _, server in list or {} do
				if change and server.name == value then
					return string.format(change.asks, server.name)
				end
			end
			return nil
		end,
	},

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "app/window" then
			return state, { { to = "mcp-servers#page", msg = "look" } }
		elseif type(msg) == "table" and msg.reply == "agent" then
			-- The agent heard `Done.` as it asked: the page says what went wrong.
			if not msg.ok then
				return state, { { to = "mcp-servers#page", msg = { problem = msg.error or "That did not work." } }, { to = "app:window", msg = { open = "settings-tools" } } }
			end
		elseif type(msg) == "table" then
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
			mcp_servers { id = "page", mcp = app.mcp, page = true },
		}
	end,
}
