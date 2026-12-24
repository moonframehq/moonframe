-- Settings, Tools: the user's MCP servers, as the plug button shows them.
-- The `mcp` provider takes changes from it, so it is `guarded`.

local mcp_servers = use "mcp-servers"

return mod {
	title = "Tools",
	region = "settings",
	order = 2,
	guarded = true,
	tab = { title = "Tools", icon = "plug" },
	-- Told as the page shows, to ask Sheprd how each server stands now.
	subscribe = { "app/window" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "app/window" then
			return state, { { to = "mcp-servers#page", msg = "look" } }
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
