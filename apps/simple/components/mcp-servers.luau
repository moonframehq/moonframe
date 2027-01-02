-- The plug in the quiet line under a chat's message box, with how many of the
-- user's own MCP servers (Linear, Notion, Playwright, a URL or a command) that
-- chat gets, and its panel: a switch for each, for this chat alone, and Sign
-- In. A new chat gets them all; what is picked before its first message goes
-- with the chat's start, saved before the agent gets that message, and can't
-- change until the chat is there. Adding one, and turning one off for every
-- chat, is in Settings, Connections; with none there is no plug. The `mcp`
-- provider keeps the list and the sign-ins, Simple's own, and opens the
-- browser to sign in (crates/moonframe-mcp-servers).

local switch = use "switch"

-- It grows the app's window to fit, and tells the shell as it opens and
-- closes (`tools-open`, `tools-closed`): the shell knows what else needs the
-- room, so it decides when the launcher gives it back.
type Props = {
	-- Stands in for `app.mcp`, for a preview.
	mcp: any?,
	-- The number of the chat's window, once it started.
	window: number?,
	-- It runs on another computer, where Simple's servers are not, or in a
	-- worktree: picks are kept by a window's folder, and it has none.
	elsewhere: boolean?,
	-- The chat's start is on its way with what was picked, so a switch would
	-- come too late for it and too early for the chat.
	starting: boolean?,
	-- The shell has it open, as an agent asked, until `tools-closed`.
	asked: boolean?,
}

type State = {
	open: boolean,
	busy: boolean,
	problem: string?,
	-- By server, what was picked: before the chat starts, and since, until the
	-- provider has it.
	early: { [string]: boolean },
	picks: { [string]: boolean },
	-- How many switches were asked for, and the last of each server: only its
	-- answer settles what was picked.
	asks: number,
	latest: { [string]: number },
}

local PROVIDER = "provider:mcp"
-- What the app's window grows to, at least, for the panel to fit.
local ROOM = { width = 680, height = 520 }

-- As the panel opens: how each server stands now, with room for the
-- panel (Simple opens as a short launcher).
local function opened(): { any }
	return {
		{ to = PROVIDER, msg = { look = true } },
		{ to = "app:grow", msg = ROOM },
		{ to = "shell", msg = "tools-open" },
	}
end

type Tone = "muted" | "warning"

local STATES: { [string]: { text: string, tone: Tone } } = {
	ready = { text = "Ready", tone = "muted" },
	unknown = { text = "Check keyring", tone = "warning" },
	sign_in = { text = "Needs sign-in", tone = "warning" },
	signing_in = { text = "In your browser…", tone = "muted" },
}

-- Whether this chat gets `server`.
local function gets(server: any, mcp: any, props: Props, state: State): boolean
	if not server.enabled then
		return false
	end
	local picked = (if props.window then state.picks else state.early)[server.name]
	if picked ~= nil then
		return picked
	end
	local off = props.window and mcp.chats and mcp.chats[`window-{props.window}`]
	if off then
		return table.find(off, server.name) == nil
	end
	return server.new_chats ~= false
end

local function server_row(index: number, server: any, on: boolean, state: State, starting: boolean): Element
	local look = STATES[server.state] or STATES.ready
	local detail: any
	if not server.enabled then
		detail = ui.text { "Off for all chats", size = "small", tone = "muted" }
	elseif not on then
		detail = ui.text { "Off here", size = "small", tone = "muted" }
	elseif server.state == "sign_in" and server.auth ~= "oauth" then
		detail = ui.button { "Add key", small = true, variant = "outline", msg = "manage" }
	elseif server.state == "signing_in" then
		detail = ui.button { "Cancel", small = true, variant = "ghost", tooltip = "Finish signing in in your browser", msg = { cancel = server.name, binding = server.binding } }
	elseif server.state == "sign_in" then
		detail = ui.button { "Sign In", small = true, variant = "outline", disabled = state.busy, msg = { sign_in = server.name, binding = server.binding } }
	elseif server.state == "ready" and server.tools then
		detail = ui.text { `{server.tools} tools`, size = "small", tone = "muted" }
	else
		detail = ui.text { look.text, size = "small", tone = look.tone }
	end
	return ui.row {
		-- Its place, as a name may have what a key may not, such as a space.
		key = `server-{index}`,
		class = "mcp-row",
		align = "center",
		gap = "small",
		tooltip = server.target,
		ui.icon { name = if server.kind == "http" then "globe" else "terminal", size = "small", tone = "muted" },
		ui.text { server.name, truncate = true },
		ui.spacer(),
		detail,
		switch { on = on, small = true, disabled = starting or not server.enabled, msg = { toggle = server.name, on = not on } },
	}
end

return component {
	title = "MCP Servers",
	category = "Simple",
	icon = "plug",
	description = "The plug under a chat's message box: how many of the user's own MCP servers the chat gets, each to turn on or off for it and sign in to. Adding and removing one is in Settings.",
	when = "Simple's chats only: the `mcp` provider takes changes from its `managers`.",
	props = {
		["mcp"] = "stands in for `app.mcp`, for a preview",
		["window"] = "the number of the chat's window, once started",
		["elsewhere"] = "the chat runs on another computer or in a worktree: no plug",
		["starting"] = "the chat is asked for and not there yet: no switch works",
		["asked"] = "the panel is open though the user did not press the plug",
	},
	styles = {
		[".mcp-servers"] = { padding = 6 },
		[".mcp-head"] = { padding = { 0, 8 } },
		[".mcp-row"] = { padding = { 6, 8 }, radius = 8 },
		[".mcp-row:hover"] = { background = "list-hover" },
	},
	example = {
		window = 3,
		mcp = {
			available = true,
			active = 2,
			chats = { ["window-3"] = { "notion" } },
			servers = {
				{ name = "linear", kind = "http", target = "https://mcp.linear.app", enabled = true, state = "ready", tools = 23 },
				{ name = "notion", kind = "http", target = "https://mcp.notion.com", enabled = true, state = "sign_in" },
				{ name = "playwright", kind = "command", target = "npx @playwright/mcp@0.0.87", enabled = false, state = "off" },
			},
		},
	},

	init = function(previous: State?, _props: any, restored: boolean): State
		if not previous then
			return { open = false, busy = false, problem = nil, early = {}, picks = {}, asks = 0, latest = {} }
		end
		-- What was asked before may be answered to no one: `app.mcp` says how
		-- each switch is.
		previous.busy = false
		previous.picks, previous.latest = {}, {}
		-- An older version may not have saved these.
		previous.early, previous.asks = previous.early or {}, previous.asks or 0
		previous.open = previous.open and not restored
		return previous
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "close" or msg == "manage" or (msg == "toggle" and (state.open or props.asked)) then
			state.open = false
			local sends: { any } = { { to = "shell", msg = "tools-closed" } }
			if msg == "manage" then
				table.insert(sends, { to = "app:window", msg = { open = "settings/connections" } })
			end
			return state, sends
		elseif msg == "toggle" then
			state.open = true
			state.problem = nil
			return state, opened()
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.sign_in then
			state.busy = true
			state.problem = nil
			return state, { { to = PROVIDER, msg = { sign_in = msg.sign_in, binding = msg.binding, id = "change" } } }
		elseif msg.cancel then
			return state, { { to = PROVIDER, msg = { cancel = msg.cancel, binding = msg.binding, id = "change" } } }
		elseif msg.toggle then
			if props.starting then
				return nil, nil
			end
			state.problem = nil
			local on = msg.on == true
			if not props.window then
				state.early[msg.toggle] = on
				return state, { { to = "parent", msg = { picked_servers = state.early } } }
			end
			state.asks += 1
			state.picks[msg.toggle], state.latest[msg.toggle] = on, state.asks
			return state, { { to = PROVIDER, msg = { switch = msg.toggle, chat = `window-{props.window}`, on = on, id = `switch:{state.asks}:{msg.toggle}` } } }
		elseif type(msg.reply) == "string" then
			local ask, server = string.match(msg.reply, "^switch:(%d+):(.*)$")
			if server and state.latest[server] == tonumber(ask) then
				state.picks[server], state.latest[server] = nil, nil
			elseif not server then
				state.busy = false
			end
			if not msg.ok then
				state.problem = msg.error or "That did not work."
			end
		else
			return nil, nil
		end
		return state, nil
	end,

	-- `app` is read here, not handed down as a prop: the chat draws again with
	-- each word an answer streams, and would copy the list each time.
	build = function(props: Props, state: State, app: any): any
		local mcp = props.mcp or (app and app.mcp) or {}
		local servers = mcp.servers or {}
		local open = state.open or props.asked == true
		-- None yet, or a build without the `mcp` provider. An open panel shows
		-- without one, to say so and lead to Settings.
		if props.elsewhere or (#servers == 0 and not open) then
			return ui.row { float = "top-left", width = 0, shrink = false }
		end
		local on = 0
		for _, server in servers do
			on += if gets(server, mcp, props, state) then 1 else 0
		end
		-- Built only while open: a chat draws again with each word it streams.
		local content: any = ui.column {}
		if open then
			local rows: { any } = {}
			local problem = state.problem
			for index, server in servers do
				problem = problem or (server.problem and `{server.name}: {server.problem}`)
				table.insert(rows, server_row(index, server, gets(server, mcp, props, state), state, props.starting == true))
			end
			content = ui.column {
				class = "mcp-servers",
				gap = "small",
				ui.row {
					class = "mcp-head",
					align = "center",
					gap = "small",
					ui.text { "Tools in this chat", weight = "semibold" },
					state.busy and ui.icon { name = "loader-circle", size = "small", spin = true },
				},
				#rows == 0 and ui.text { mcp.error or "No MCP servers yet.", size = "small", tone = "muted", wrap = true },
				#rows > 0 and ui.column { gap = "none", scroll = true, max_height = 280, shrink = false, table.unpack(rows) },
				problem and ui.text { problem, size = "small", tone = "danger", wrap = true },
				ui.divider(),
				ui.row { ui.button { "Manage connections…", icon = "settings", small = true, variant = "ghost", msg = "manage" }, ui.spacer() },
			}
		end
		return ui.popover {
			open = open,
			dismiss = "close",
			side = "top",
			align = "start",
			gap = 6,
			width = 320,
			keys = { escape = "close" },
			content = content,
			ui.button {
				tostring(on),
				icon = "plug",
				small = true,
				variant = "ghost",
				class = "chat-controls-quiet",
				tooltip = `Tools in this chat: {on} of {#servers} MCP servers on`,
				msg = "toggle",
			},
		}
	end,
}
