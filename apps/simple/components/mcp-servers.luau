-- The tools button in Simple's bar and its panel, or with `page` the same
-- list on a page of Settings: the user's own MCP
-- servers (Linear, Notion, Playwright, a URL or a command), which every chat
-- gets through Sheprd's gateway. The `mcp` provider keeps the list in
-- Sheprd's settings, shared with Sheprd; signing in is Sheprd's, which keeps
-- the credentials (crates/moonframe-mcp-servers).

local icon_button = use "icon-button"
local switch = use "switch"

-- It grows the app's window to fit, and tells its parent as it opens and
-- closes (`tools-open`, `tools-closed`): the shell knows what else needs the
-- room, so it decides when the launcher gives it back.
type Props = { mcp: any?, page: boolean? }

type State = {
	open: boolean,
	-- What the user typed to add one: a URL, or a command and its words.
	target: string,
	busy: boolean,
	problem: string?,
	-- The server whose Remove was pressed once.
	removing: string?,
}

local PROVIDER = "provider:mcp"
-- What the app's window grows to, at least, for the panel to fit.
local ROOM = { width = 680, height = 520 }

-- As the panel opens: what Sheprd says of each server now, and what other
-- agents have, with room for the panel (Simple opens as a short launcher).
local function opened(): { any }
	return {
		{ to = PROVIDER, msg = { look = true } },
		{ to = "app:grow", msg = ROOM },
		{ to = "parent", msg = "tools-open" },
	}
end

type Tone = "accent" | "danger" | "muted" | "normal" | "success" | "warning"

local STATES: { [string]: { text: string, tone: Tone } } = {
	ready = { text = "Ready", tone = "success" },
	off = { text = "Off", tone = "muted" },
	sign_in = { text = "Needs sign-in", tone = "warning" },
	approval = { text = "Approve in Sheprd", tone = "warning" },
	unknown = { text = "Sign-in unknown", tone = "muted" },
}

-- A command line's words as a shell splits them: `"…"` and `'…'` keep
-- spaces, and `\` keeps the next character. Nil while a quote is open.
local function split(text: string): { string }?
	local words: { string } = {}
	local word: { string } = {}
	local started = false
	local quote: string? = nil
	local escaped = false
	for _, code in utf8.codes(text) do
		local c = utf8.char(code)
		if escaped then
			table.insert(word, c)
			escaped = false
		elseif c == "\\" and quote ~= "'" then
			escaped = true
			started = true
		elseif quote then
			if c == quote then
				quote = nil
			else
				table.insert(word, c)
			end
		elseif c == "'" or c == '"' then
			quote = c
			started = true
		elseif string.match(c, "^%s$") then
			if started then
				table.insert(words, table.concat(word))
				word = {}
				started = false
			end
		else
			table.insert(word, c)
			started = true
		end
	end
	if quote or escaped then
		return nil
	end
	if started then
		table.insert(words, table.concat(word))
	end
	return words
end

-- `{ add }` from what was typed: a URL, else a command and its words.
local function added(target: string): any?
	local text = string.match(target, "^%s*(.-)%s*$") or ""
	if text == "" then
		return nil
	end
	if string.match(text, "^https?://") then
		return { url = text }
	end
	local words = split(text)
	if words == nil or #words == 0 then
		return nil
	end
	local command = table.remove(words, 1)
	return { command = command, args = words }
end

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
		key = `server-{server.name}`,
		class = "mcp-row",
		align = "center",
		gap = "small",
		ui.icon { name = if server.kind == "http" then "globe" else "terminal", size = "small", tone = "muted" },
		ui.column {
			grow = true,
			gap = "none",
			ui.text { server.name, truncate = true },
			ui.text { server.target, size = "small", tone = "muted", truncate = true },
		},
		needs_sign_in and server.enabled and ui.button { "Sign In", small = true, variant = "outline", disabled = state.busy, msg = { sign_in = server.name } },
		not needs_sign_in and ui.text { detail, size = "small", tone = look.tone },
		server.state ~= "approval" and switch { on = server.enabled, small = true, disabled = state.busy, msg = { toggle = server.name, on = not server.enabled } },
		icon_button {
			icon = if state.removing == server.name then "check" else "trash-2",
			size = "small",
			tone = if state.removing == server.name then "danger" else nil,
			tooltip = if state.removing == server.name then "Remove it from every chat" else "Remove",
			disabled = state.busy,
			msg = { remove = server.name },
		},
	}
end

local function adding(mcp: any, state: State): Element
	local chips: { any } = {}
	for _, preset in mcp.presets or {} do
		if not preset.added then
			table.insert(chips, ui.button {
				preset.name,
				small = true,
				variant = "outline",
				disabled = state.busy or preset.needs ~= nil,
				tooltip = if preset.needs then `Needs {preset.needs}` else preset.target,
				msg = { add = preset.id },
			})
		end
	end
	local found: { any } = {}
	for _, import in mcp.imports or {} do
		table.insert(found, ui.row {
			key = `import-{import.name}`,
			class = "mcp-row",
			align = "center",
			gap = "small",
			ui.icon { name = "download", size = "small", tone = "muted" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { import.name, truncate = true },
				ui.text { `{import.target} · from {import.source}`, size = "small", tone = "muted", truncate = true },
			},
			ui.button { "Add", small = true, variant = "ghost", disabled = state.busy, msg = { import = import.name } },
		})
	end
	return ui.column {
		gap = "small",
		ui.text { "Add a server", size = "small", weight = "medium", tone = "muted" },
		#chips > 0 and ui.row { gap = "small", wrap = true, table.unpack(chips) },
		#found > 0 and ui.column { gap = "none", scroll = true, max_height = 160, shrink = false, table.unpack(found) },
		ui.row {
			gap = "small",
			align = "center",
			ui.input {
				id = "mcp-target",
				class = "mcp-target",
				grow = true,
				value = state.target,
				placeholder = "https://… or a command",
				change = "target",
				submit = "add",
			},
			ui.button { "Add", small = true, variant = "primary", disabled = state.busy or added(state.target) == nil, msg = "add" },
		},
	}
end

return component {
	title = "MCP Servers",
	category = "Simple",
	icon = "plug",
	description = "The tools button: the user's own MCP servers, which every chat gets, to add, turn off, sign in to or remove.",
	when = "Simple's shell only: the `mcp` provider takes changes from its `managers`.",
	props = {
		["mcp"] = "`app.mcp`",
		["page"] = "the list alone, for Settings, in place of the button",
	},
	styles = {
		[".mcp-servers"] = { padding = 6 },
		[".mcp-dot"] = { background = "accent", radius = 4 },
		[".mcp-row"] = { padding = { 6, 8 }, radius = 8 },
		[".mcp-row:hover"] = { background = "list-hover" },
		[".mcp-target"] = { background = "background", border = true, border_color = "border", radius = 8, padding = { 6, 8 } },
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
			presets = {
				{ id = "browsermcp", name = "Browser MCP", kind = "command", target = "npx -y @browsermcp/mcp@2.5.0", added = false },
			},
		},
	},

	init = function(previous: any): State
		local state = previous or {}
		return { open = false, target = state.target or "", busy = false, problem = nil, removing = nil }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		-- The Settings page shows: what Sheprd says of each server now.
		if msg == "look" then
			state.problem = nil
			state.removing = nil
			return state, { { to = PROVIDER, msg = { look = true } } }
		end
		local closing = msg == "close" or (msg == "toggle" and state.open)
		if closing then
			state.open = false
			state.removing = nil
			return state, { { to = "parent", msg = "tools-closed" } }
		elseif msg == "toggle" or msg == "open" then
			local opening = not state.open
			state.open = true
			state.problem = nil
			state.removing = nil
			if opening then
				return state, opened()
			end
		elseif msg == "add" or (type(msg) == "table" and msg.msg == "add") then
			-- The Add button, or Enter in the field.
			if type(msg) == "table" and msg.value ~= nil then
				state.target = msg.value
			end
			local add = added(state.target)
			if add then
				state.target = ""
				return ask(state, { add = add })
			end
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.msg == "target" then
			state.target = msg.value or ""
		elseif msg.add or msg.import or msg.sign_in then
			return ask(state, msg)
		elseif msg.toggle then
			return ask(state, { [if msg.on then "enable" else "disable"] = msg.toggle })
		elseif msg.remove then
			if state.removing ~= msg.remove then
				state.removing = msg.remove
				return state, nil
			end
			state.removing = nil
			return ask(state, { remove = msg.remove })
		elseif msg.problem then
			-- What the shell heard went wrong with a change the agent asked for.
			state.open = true
			state.busy = false
			state.problem = msg.problem
			return state, opened()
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
		if mcp == nil then
			-- A build without the `mcp` provider.
			return ui.row { float = "top-left", width = 0, shrink = false }
		end
		local rows: { any } = {}
		for _, server in mcp.servers or {} do
			table.insert(rows, server_row(server, state))
		end
		local content = ui.column {
			class = "mcp-servers",
			gap = "small",
			ui.row {
				align = "center",
				not props.page and ui.text { "Tools", weight = "semibold" },
				ui.spacer(),
				state.busy and ui.icon { name = "loader-circle", size = "small", spin = true },
			},
			ui.text {
				"MCP servers every chat can use, here and in Sheprd. A chat already running may need starting again to see a new one.",
				size = "small",
				tone = "muted",
				wrap = true,
			},
			not mcp.available and ui.text { mcp.error or "Sheprd's settings can't be read here.", size = "small", tone = "danger", wrap = true },
			-- Scrolls past a few, so the field to add one stays in reach.
			#rows > 0 and ui.column { gap = "none", scroll = true, max_height = if props.page then nil else 260, shrink = false, table.unpack(rows) },
			mcp.available and adding(mcp, state),
			not mcp.sheprd and ui.text { "Signing in to a server needs Sheprd, which keeps the sign-ins.", size = "small", tone = "muted", wrap = true },
			state.problem and ui.text { state.problem, size = "small", tone = "danger", wrap = true },
		}
		if props.page then
			return content
		end
		local on = (mcp.active or 0) > 0
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "bottom",
			align = "end",
			gap = 6,
			width = 380,
			keys = { escape = "close" },
			content = content,
			ui.row {
				shrink = false,
				icon_button {
					icon = "plug",
					size = "small",
					tooltip = if on then `Tools: {mcp.active} MCP servers` else "Tools: add MCP servers",
					active = state.open,
					msg = "toggle",
				},
				on and ui.row { class = "mcp-dot", width = 7, height = 7, float = { top = 3, right = 3 } },
			},
		}
	end,
}
