-- What Simple can connect to, to search and add: services it signs in to,
-- MCP servers it knows, those other apps here have, and any other by hand.
-- What is added already is in the list Settings draws, not here.

local account_row = use "account-row"
local mcp_add = use "mcp-add"
local search_field = use "search-field"
local sign_in = use "sign-in"
local telegram_setup = use "telegram-setup"

type Props = { accounts: any?, mcp: any?, telegram: any? }

-- How connecting Telegram stands, with its link: never in the state, which
-- Moonframe saves to disk.
local telegram: any = nil

type State = {
	query: string,
	-- The service whose sign-in is open.
	service: string?,
	-- Telegram's steps show in place of the list.
	telegram: boolean,
	-- Counts what it told, so that shows.
	told: number,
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
		return { query = if previous then previous.query else "", service = previous and previous.service, telegram = false, told = 0, busy = false, agent_problem = previous and previous.agent_problem }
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
		elseif msg.service then
			state.service = if state.service == msg.service then nil else msg.service
		elseif msg.add or msg.import then
			state.busy = true
			state.problem = nil
			state.agent_problem = nil
			return state, { { to = "provider:mcp", msg = { add = msg.add, import = msg.import, source = msg.source, id = "change" } } }
		elseif msg.reply == "change" then
			state.busy = false
			state.problem = if msg.ok then nil else msg.error or "That did not work."
		elseif msg.agent_problem ~= nil then
			state.agent_problem = msg.agent_problem or nil
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State): any
		if state.telegram and props.telegram then
			return telegram_setup { id = "telegram", stands = telegram, leave = { setup = false } }
		end
		local accounts: any = props.accounts or {}
		local mcp: any = props.mcp or {}
		local found: { any } = {}
		for _, one in mcp.imports or {} do
			if matches(state, one.name, one.target, one.source) then
				table.insert(found, server(one, state, `Set up in {one.source}`, "download", { import = one.name, source = one.source }))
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
					open and sign_in {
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
			if not preset.added and matches(state, preset.name, preset.target, preset.about) then
				local about = if preset.needs then `Needs {preset.needs}` else preset.about or preset.target
				local icon = preset.icon or if preset.kind == "http" then "globe" else "terminal"
				table.insert(services, server(preset, state, about, icon, { add = preset.id }))
			end
		end
		local searched = string.match(state.query, "%S") ~= nil
		return ui.column {
			gap = "small",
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
			group("Set up in other apps", found),
			group("Services", services),
			searched and #found + #services == 0 and ui.text { "Nothing by that name. Add it by its address below.", class = "catalogue-note", tone = "muted" },
			mcp.available and ui.column {
				gap = "small",
				shrink = false,
				class = "catalogue-own",
				ui.text { "Something else", size = "small", weight = "semibold" },
				ui.text { "Any MCP server, by its address or a command. Every chat can use it, here and in Sheprd.", size = "small", tone = "muted", wrap = true },
				mcp_add { id = "own", options = true },
			},
			mcp.error and ui.text { mcp.error, class = "catalogue-note", size = "small", tone = "danger", wrap = true },
		}
	end,
}
