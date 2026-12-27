-- The tools button in Simple's bar and its panel: the user's own MCP
-- servers (Linear, Notion, Playwright, a URL or a command), to see which are
-- on and turn one on or off. Every chat gets them through Sheprd's gateway,
-- so a switch is for all of them. Adding and removing one is in Settings,
-- Connections; with none there is no button. The `mcp` provider keeps the
-- list in Sheprd's settings, shared with Sheprd; signing in is Sheprd's,
-- which keeps the credentials (crates/moonframe-mcp-servers).

local icon_button = use "icon-button"
local switch = use "switch"

-- It grows the app's window to fit, and tells its parent as it opens and
-- closes (`tools-open`, `tools-closed`): the shell knows what else needs the
-- room, so it decides when the launcher gives it back.
type Props = { mcp: any? }

type State = {
	open: boolean,
	busy: boolean,
	problem: string?,
}

local PROVIDER = "provider:mcp"
-- What the app's window grows to, at least, for the panel to fit.
local ROOM = { width = 680, height = 520 }

-- As the panel opens: what Sheprd says of each server now, with room for the
-- panel (Simple opens as a short launcher).
local function opened(): { any }
	return {
		{ to = PROVIDER, msg = { look = true } },
		{ to = "app:grow", msg = ROOM },
		{ to = "parent", msg = "tools-open" },
	}
end

type Tone = "muted" | "warning"

local STATES: { [string]: { text: string, tone: Tone } } = {
	ready = { text = "Ready", tone = "muted" },
	off = { text = "Off", tone = "muted" },
	sign_in = { text = "Needs sign-in", tone = "warning" },
	approval = { text = "Approve in Sheprd", tone = "warning" },
	unknown = { text = "Sign-in unknown", tone = "muted" },
}

local function ask(state: State, msg: any): (State, { any })
	state.busy = true
	state.problem = nil
	msg.id = "change"
	return state, { { to = PROVIDER, msg = msg } }
end

local function server_row(server: any, state: State): Element
	local look = STATES[server.state] or STATES.unknown
	local detail = if server.state == "ready" and server.tools then `{server.tools} tools` else look.text
	local needs_sign_in = server.state == "sign_in" or server.state == "unknown"
	return ui.row {
		-- As long as a key may be, so with nothing before it.
		key = server.name,
		class = "mcp-row",
		align = "center",
		gap = "small",
		tooltip = server.target,
		ui.icon { name = if server.kind == "http" then "globe" else "terminal", size = "small", tone = "muted" },
		ui.text { server.name, truncate = true },
		ui.spacer(),
		if needs_sign_in and server.enabled
			then ui.button { "Sign In", small = true, variant = "outline", disabled = state.busy, msg = { sign_in = server.name } }
			else ui.text { detail, size = "small", tone = look.tone },
		server.state ~= "approval" and switch { on = server.enabled, small = true, disabled = state.busy, msg = { toggle = server.name, on = not server.enabled } },
	}
end

return component {
	title = "MCP Servers",
	category = "Simple",
	icon = "plug",
	description = "The tools button: the user's own MCP servers, which every chat gets, to turn on or off and sign in to. Adding and removing one is in Settings.",
	when = "Simple's shell only: the `mcp` provider takes changes from its `managers`.",
	props = {
		["mcp"] = "`app.mcp`",
	},
	styles = {
		[".mcp-servers"] = { padding = 6 },
		[".mcp-dot"] = { background = "accent", radius = 4 },
		[".mcp-row"] = { padding = { 6, 8 }, radius = 8 },
		[".mcp-row:hover"] = { background = "list-hover" },
	},
	example = {
		mcp = {
			available = true,
			sheprd = true,
			active = 2,
			servers = {
				{ name = "linear", kind = "http", target = "https://mcp.linear.app", enabled = true, state = "ready", tools = 23 },
				{ name = "notion", kind = "http", target = "https://mcp.notion.com", enabled = true, state = "sign_in" },
				{ name = "playwright", kind = "command", target = "npx @playwright/mcp@0.0.87", enabled = false, state = "off" },
			},
		},
	},

	init = function(): State
		return { open = false, busy = false, problem = nil }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "close" or msg == "manage" or (msg == "toggle" and state.open) then
			state.open = false
			local sends: { any } = { { to = "parent", msg = "tools-closed" } }
			if msg == "manage" then
				table.insert(sends, { to = "app:window", msg = { open = "settings/connections" } })
			end
			return state, sends
		elseif msg == "toggle" or msg == "open" then
			if state.open then
				return state, nil
			end
			-- An agent may ask for the panel with nothing to show in it.
			if #((props.mcp and props.mcp.servers) or {}) == 0 then
				return state, { { to = "app:window", msg = { open = "settings-connections" } } }
			end
			state.open = true
			state.problem = nil
			return state, opened()
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.sign_in then
			return ask(state, { sign_in = msg.sign_in })
		elseif msg.toggle then
			return ask(state, { [if msg.on then "enable" else "disable"] = msg.toggle })
		elseif msg.reply == "change" then
			state.busy = false
			if not msg.ok then
				state.problem = msg.error or "That did not work."
			end
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State): any
		local mcp = props.mcp
		local rows: { any } = {}
		for _, server in (mcp and mcp.servers) or {} do
			table.insert(rows, server_row(server, state))
		end
		-- None yet, or a build without the `mcp` provider. An open panel stays
		-- as its last one goes, to be closed as any other.
		if #rows == 0 and not state.open then
			return ui.row { float = "top-left", width = 0, shrink = false }
		end
		mcp = mcp or {}
		local content = ui.column {
			class = "mcp-servers",
			gap = "small",
			ui.row {
				align = "center",
				gap = "small",
				ui.text { "Tools", weight = "semibold" },
				state.busy and ui.icon { name = "loader-circle", size = "small", spin = true },
				ui.spacer(),
				ui.text {
					"For all chats",
					size = "small",
					tone = "muted",
					tooltip = "Every chat gets these, here and in Sheprd. One already running may need starting again to see a change.",
				},
			},
			#rows == 0 and ui.text { mcp.error or "No MCP servers.", size = "small", tone = "muted", wrap = true },
			#rows > 0 and ui.column { gap = "none", scroll = true, max_height = 320, shrink = false, table.unpack(rows) },
			not mcp.sheprd and ui.text { "Signing in to a server needs Sheprd, which keeps the sign-ins.", size = "small", tone = "muted", wrap = true },
			state.problem and ui.text { state.problem, size = "small", tone = "danger", wrap = true },
			ui.divider(),
			ui.row { ui.button { "Manage connections…", icon = "settings", small = true, variant = "ghost", msg = "manage" }, ui.spacer() },
		}
		local on = (mcp.active or 0) > 0
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "bottom",
			align = "end",
			gap = 6,
			width = 320,
			keys = { escape = "close" },
			content = content,
			ui.row {
				shrink = false,
				icon_button {
					icon = "plug",
					size = "small",
					tooltip = if on then `Tools: {mcp.active} MCP servers on` else "Tools: no MCP server is on",
					active = state.open,
					msg = "toggle",
				},
				on and ui.row { class = "mcp-dot", width = 7, height = 7, float = { top = 3, right = 3 } },
			},
		}
	end,
}
