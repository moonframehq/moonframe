-- Adds an MCP server by hand: a URL, or a command and its words, and with
-- `options` how a URL signs in. The `mcp` provider writes it to Simple's list;
-- the key or token itself is typed on the page once it is added.

local checkbox = use "checkbox"
local segmented = use "segmented"

type Props = { options: boolean? }

type State = {
	-- What the user typed: a URL, or a command and its words.
	target: string,
	-- How it signs in, and the header or client id that takes.
	auth: string,
	header: string,
	client: string,
	busy: boolean,
	apps: boolean?,
	problem: string?,
}

local WAYS = {
	{ id = "oauth", label = "Browser" },
	{ id = "bearer", label = "Token" },
	{ id = "header", label = "Key in a header" },
	{ id = "none", label = "None" },
}

local function trimmed(text: string): string
	return string.match(text, "^%s*(.-)%s*$") or ""
end

local function remote(target: string): boolean
	return string.match(trimmed(target), "^https?://") ~= nil
end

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
	local text = trimmed(target)
	if text == "" then
		return nil
	end
	if remote(text) then
		return { url = text }
	end
	local words = split(text)
	if words == nil or #words == 0 then
		return nil
	end
	local command = table.remove(words, 1)
	return { command = command, args = words }
end

-- What the provider is asked, or nil while something is missing.
local function asked(state: State, props: Props): any?
	local add = added(state.target)
	if add == nil or add.url == nil or not props.options then
		return add
	end
	add.auth = state.auth
	if state.auth == "header" then
		add.header = trimmed(state.header)
		return if add.header == "" then nil else add
	elseif state.auth == "oauth" and trimmed(state.client) ~= "" then
		add.client_id = trimmed(state.client)
	end
	return add
end

local function field(id: string, value: string, placeholder: string): any
	return ui.input { id = `mcp-{id}`, class = "mcp-target", grow = true, value = value, placeholder = placeholder, change = id, submit = "add" }
end

return component {
	title = "MCP Add",
	category = "Simple",
	icon = "plug",
	description = "A field that adds an MCP server by its URL or command, with how it signs in.",
	when = "Simple's page of what can be connected: the `mcp` provider takes changes from its `managers` only.",
	props = {
		["options"] = "offer how a URL signs in, not the browser alone",
	},
	styles = {
		[".mcp-target"] = { background = "background", border = true, border_color = "border", radius = 8, padding = { 6, 8 } },
	},
	example = { options = true },

	init = function(previous: State?): State
		local state: State = previous or { target = "", auth = "oauth", header = "", client = "", busy = false }
		state.busy = false
		state.problem = nil
		return state
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "add" or (type(msg) == "table" and msg.msg == "add") then
			local add = asked(state, props)
			if add and not state.busy then
				if add.command and state.apps then add.apps = true end
				state.busy = true
				state.problem = nil
				return state, { { to = "provider:mcp", msg = { add = add, id = "add" } }, { to = "parent", msg = "adding" } }
			end
		elseif msg == "apps" then
			state.apps = not state.apps
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.msg == "target" or msg.msg == "header" or msg.msg == "client" then
			if msg.msg == "target" and state.target ~= msg.value then state.apps = nil end
			(state :: any)[msg.msg] = msg.value or ""
		elseif msg.way then
			state.auth = msg.way
		elseif msg.reply == "add" then
			state.busy = false
			if msg.ok then
				state.target = ""
				state.apps = nil
				state.header = ""
				state.client = ""
			else
				state.problem = msg.error or "That did not work."
			end
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State, app: any): any
		local options = props.options and remote(state.target)
		local apps = app and app.capabilities and app.capabilities["web-view"] and props.options and not options and trimmed(state.target) ~= ""
		return ui.column {
			gap = "small",
			shrink = false,
			ui.row {
				gap = "small",
				align = "center",
				field("target", state.target, "https://… or a command"),
				ui.button { "Add", small = true, variant = "primary", disabled = state.busy or asked(state, props) == nil, msg = "add" },
			},
			apps and checkbox { label = "Read interactive MCP Apps from this command (experimental)", checked = state.apps == true, disabled = state.busy, msg = "apps" },
			options and ui.row {
				gap = "small",
				align = "center",
				ui.text { "Sign-in", size = "small", tone = "muted" },
				segmented { options = WAYS, selected = state.auth, event = "way", small = true },
			},
			options and state.auth == "header" and field("header", state.header, "Header, such as X-API-Key"),
			options and state.auth == "oauth" and field("client", state.client, "Your own client ID, if it needs one"),
			options and (state.auth == "header" or state.auth == "bearer") and ui.text { "Once it is added, you type the key itself.", size = "small", tone = "muted" },
			state.problem and ui.text { state.problem, size = "small", tone = "danger", wrap = true },
		}
	end,
}
