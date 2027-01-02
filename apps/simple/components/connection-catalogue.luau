-- What Simple can connect to, to search and add: services it signs in to,
-- MCP servers it knows, those other apps here have, and any other by hand.
-- What is added already is in the list Settings draws, not here.

type Props = { accounts: any?, mcp: any?, telegram: any? }

-- How connecting Telegram stands, with its link: never in the state, which
-- Moonframe saves to disk.
local telegram: any = nil

type State = {
	query: string,
	-- The service whose sign-in is open, or the preset whose setup is.
	service: string?,
	-- Telegram's steps show in place of the list.
	telegram: boolean,
	-- Counts what it told, so that shows.
	told: number,
	-- The servers to finish connecting the user closed: each is open until
	-- then, while nothing else is.
	closed: { [string]: boolean },
	busy: boolean,
	problem: string?,
	-- Why a change an agent asked for failed. The page opens to say so, so it
	-- stays until the user closes it or adds something.
	agent_problem: string?,
}

local TELEGRAM = "Talk with your chats from your phone"

local function matches(state: State, ...: string?): boolean
	local query = string.lower(string.match(state.query, "^%s*(.-)%s*$") or "")
	if query == "" then
		return true
	end
	for _, text in { ... } do
		if string.find(string.lower(text :: string), query, 1, true) then
			return true
		end
	end
	return false
end

local function group(title: string, rows: { any }): any
	return #rows > 0 and ui.column {
		gap = "none",
		shrink = false,
		ui.text { title, class = "catalogue-group" },
		table.unpack(rows),
	}
end

-- What a server the user added asks of them: to finish in their browser, or
-- its key, by the names it has.
local function finish_form(one: any): any
	-- A new binding creates a fresh component, including its private fields.
	if not one.binding or not one.target or one.target == "" then
		return ui.text { "Reopen Connections to verify the destination.", wrap = true }
	end
	local methods: { any } = {}
	if one.auth == "oauth" then
		methods = { { kind = "browser" } }
	elseif one.auth == "header" and #(one.keys or {}) > 1 then
		local fields: { any } = {}
		for _, name in one.keys do
			table.insert(fields, { id = name, label = name, secret = true })
		end
		methods = { { kind = "fields", fields = fields } }
	else
		methods = { { kind = "token", placeholder = if one.keys then one.keys[1] else "Token" } }
	end
	return (use "sign-in") {
		id = `finish-{one.binding}`,
		binding = one.binding,
		about = one.target,
		name = one.name,
		icon = "globe",
		auth = { status = if one.state == "signing_in" then "pending" else "signed_out", error = one.problem },
		methods = methods,
		to = "provider:mcp",
		account = one.name,
	}
end

local function server(one: any, state: State, about: string, icon: string, msg: any): any
	return ui.row {
		-- A preset's name may have a space, which a key may not.
		key = `server-{one.id or one.name}`,
		class = "catalogue-row",
		align = "center",
		shrink = false,
		ui.row { class = "catalogue-icon", shrink = false, align = "center", justify = "center", ui.icon { name = icon :: any } },
		ui.column {
			grow = true,
			gap = "none",
			ui.text { one.name, weight = "medium", truncate = true },
			ui.text { about, size = "small", tone = "muted", truncate = true },
		},
		ui.button { "Add", small = true, variant = "outline", disabled = state.busy or one.needs ~= nil, msg = msg },
	}
end

-- Where a server another app has is set up, and how it will be here when that
-- is not on in every chat.
local function import_about(one: any): string
	if one.off then
		return `Set up in {one.source}, and off there: it is added off`
	elseif one.limited then
		return `Set up in {one.source} for some folders: new chats start without it`
	end
	return `Set up in {one.source}`
end

return component {
	title = "Connection Catalogue",
	category = "Simple",
	icon = "plug",
	description = "What the app can connect to, to search and add: services, MCP servers, and any other by its address.",
	when = "Simple's Settings only, under Connections' Add: the `accounts` and `mcp` providers take changes from no other page.",
	props = {
		["accounts"] = "`app.accounts`",
		["mcp"] = "`app.mcp`",
		["telegram"] = "`app.telegram`",
	},
	styles = {
		[".catalogue-group"] = { size = "small", weight = "semibold", padding = { 10, 12, 4, 12 } },
		[".catalogue-row"] = { padding = { 9, 12 }, gap = 12, radius = 10 },
		[".catalogue-row:hover"] = { background = "list-hover" },
		[".catalogue-icon"] = { width = 32, height = 32, radius = 8, background = "muted" },
		[".catalogue-own"] = { padding = { 4, 12 } },
		[".catalogue-note"] = { padding = { 6, 12 } },
	},
	example = {
		accounts = { services = { { id = "fastmail", name = "Fastmail", icon = "mail", about = "Read your mail", methods = { { kind = "token" } }, auth = { status = "signed_out" } } } },
		mcp = {
			available = true,
			presets = { { id = "linear", name = "Linear", kind = "http", target = "https://mcp.linear.app", icon = "square-kanban", about = "Find, create and update issues and projects", added = false } },
			imports = { { id = "codex-computer-use", name = "computer-use", kind = "command", target = "SkyComputerUseClient", source = "Codex" } },
		},
	},

	init = function(previous: State?): State
		return { query = if previous then previous.query else "", service = previous and previous.service, closed = previous and previous.closed or {}, telegram = false, told = 0, busy = false, agent_problem = previous and previous.agent_problem }
	end,

	update = function(state: State, msg: any): (State?, { any }?)
		if msg == "look" then
			state.query = ""
			state.problem = nil
			state.telegram = false
			return state, { { to = "provider:mcp", msg = { look = true } } }
		elseif msg == "adding" then
			-- One by hand, which says itself how that goes.
			state.agent_problem = nil
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.msg == "query" then
			state.query = msg.value or ""
		elseif msg.setup ~= nil then
			state.telegram = msg.setup
			state.agent_problem = nil
			return state, if msg.setup then { { to = "provider:telegram", msg = { look = true } } } else nil
		elseif msg.telegram then
			telegram = msg.telegram
			state.told += 1
		elseif msg.close then
			state.closed[msg.close] = true
			if state.service == msg.close then
				state.service = nil
			end
		elseif msg.service then
			state.closed[msg.service] = nil
			state.service = if state.service == msg.service then nil else msg.service
		elseif msg.add or msg.import then
			state.busy = true
			state.problem = nil
			state.agent_problem = nil
			return state, { { to = "provider:mcp", msg = { add = msg.add, import = msg.import, source = msg.source, id = "change" } } }
		elseif msg.reply == "change" then
			state.busy = false
			state.problem = if msg.ok then nil else msg.error or "That did not work."
		elseif msg.connect then
			-- A preset with an app of the user's own: added, then signed in to.
			state.busy = true
			state.problem = nil
			state.agent_problem = nil
			return state, { { to = "provider:mcp", msg = { add = { service = msg.connect, client_id = msg.client_id, read_only = msg.read_only == true or nil }, id = "connect" } } }
		elseif msg.reply == "connect" and msg.ok and msg.name and msg.binding then
			state.service = nil
			return state, { { to = "provider:mcp", msg = { sign_in = msg.name, binding = msg.binding, id = "change" } } }
		elseif msg.reply == "connect" then
			state.busy = false
			state.problem = msg.error or "That did not work."
		elseif msg.agent_problem ~= nil then
			state.agent_problem = msg.agent_problem or nil
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State): any
		if state.telegram and props.telegram then
			return (use "telegram-setup") { id = "telegram", stands = telegram, leave = { setup = false } }
		end
		local account_row = use "account-row"
		local search_field = use "search-field"
		local accounts: any = props.accounts or {}
		local mcp: any = props.mcp or {}
		local found: { any } = {}
		for _, one in mcp.imports or {} do
			if matches(state, one.name, one.target, one.source) then
				table.insert(found, server(one, state, import_about(one), "download", { import = one.name, source = one.source }))
			end
		end
		-- A configuration set can add several servers at once. Show each
		-- destination beside the local key or browser sign-in it needs.
		local unfinished: { any } = {}
		for _, one in mcp.servers or {} do
			local waits = one.state == "signing_in" or one.state == "sign_in"
			if one.state == "unknown" and matches(state, one.name, one.target) then
				table.insert(unfinished, ui.column {
					key = `check-{one.name}`,
					ui.text { `{one.name}: {one.problem}`, wrap = true, tone = "danger" },
					ui.button { "Retry", small = true, msg = "look" },
				})
			elseif waits and matches(state, one.name, one.target) then
				local id = `finish:{one.name}`
				local open = state.service == id or (state.service == nil and not state.closed[id])
				table.insert(unfinished, account_row {
					name = one.name,
					icon = "globe",
					about = if one.auth == "oauth" then "Browser sign-in" else "Needs its key",
					auth = { status = if one.state == "signing_in" then "pending" else "signed_out" },
					open = open,
					msg = if open then { close = id } else { service = id },
					open and finish_form(one),
				})
			end
		end
		local services: { any } = {}
		for _, service in accounts.services or {} do
			if service.auth.status ~= "signed_in" and matches(state, service.name, service.about) then
				local open = state.service == service.id
				table.insert(services, account_row {
					name = service.name,
					icon = service.icon,
					about = service.about,
					auth = service.auth,
					open = open,
					msg = { service = service.id },
					open and (use "sign-in") {
						id = service.id,
						name = service.name,
						icon = service.icon,
						auth = service.auth,
						methods = service.methods,
						to = "provider:accounts",
						account = service.id,
					},
				})
			end
		end
		if props.telegram and not props.telegram.connected and matches(state, "Telegram", TELEGRAM) then
			table.insert(services, account_row { name = "Telegram", icon = "send", about = TELEGRAM, auth = { status = "signed_out" }, connect = "Connect", msg = { setup = true } })
		end
		for _, preset in mcp.presets or {} do
			if preset.added or not matches(state, preset.name, preset.target, preset.about) then
				continue
			end
			if preset.own_app then
				local open = state.service == preset.id
				table.insert(services, account_row {
					name = preset.name,
					icon = preset.icon,
					about = preset.about,
					auth = { status = "signed_out" },
					open = open,
					msg = { service = preset.id },
					open and (use "own-app") { id = preset.id, service = preset.id, name = preset.name, app = preset.own_app, busy = state.busy },
				})
			else
				local about = if preset.needs then `Needs {preset.needs}` else preset.about or preset.target
				local icon = preset.icon or if preset.kind == "http" then "globe" else "terminal"
				table.insert(services, server(preset, state, about, icon, { add = preset.id }))
			end
		end
		local searched = string.match(state.query, "%S") ~= nil
		return ui.column {
			gap = "small",
			-- As tall as its rows, or the page around it has nothing to scroll.
			shrink = false,
			accounts.unsaved and ui.row {
				class = "catalogue-note",
				align = "center",
				gap = "normal",
				shrink = false,
				ui.column {
					grow = true,
					gap = "none",
					ui.text { "Your last change is not saved", tone = "warning" },
					ui.text { `It holds until Simple quits, then the chats can use what they could before: {accounts.unsaved}`, size = "small", tone = "muted", wrap = true },
				},
				ui.button { "Try again", small = true, variant = "outline", to = "provider:accounts", msg = { save = true } },
			},
			state.agent_problem and ui.row {
				class = "catalogue-note",
				align = "center",
				gap = "normal",
				shrink = false,
				ui.column {
					grow = true,
					gap = "none",
					ui.text { "A change an agent made did not work", tone = "danger" },
					ui.text { state.agent_problem, size = "small", tone = "muted", wrap = true },
				},
				ui.button { "OK", small = true, variant = "outline", msg = { agent_problem = false } },
			},
			search_field { id = "connection-search", value = state.query, placeholder = "Search apps and services", change = "query" },
			state.problem and ui.text { state.problem, class = "catalogue-note", size = "small", tone = "danger", wrap = true },
			group("Finish connecting", unfinished),
			group("Set up in other apps", found),
			group("Services", services),
			searched and #unfinished + #found + #services == 0 and ui.text { "Nothing by that name. Add it by its address below.", class = "catalogue-note", tone = "muted" },
			mcp.available and ui.column {
				gap = "small",
				shrink = false,
				class = "catalogue-own",
				ui.text { "Something else", size = "small", weight = "semibold" },
				ui.text { "Any MCP server, by its address or a command. Every chat in Simple can use it.", size = "small", tone = "muted", wrap = true },
				(use "mcp-add") { id = "own", options = true },
			},
			mcp.error and ui.text { mcp.error, class = "catalogue-note", size = "small", tone = "danger", wrap = true },
		}
	end,
}
