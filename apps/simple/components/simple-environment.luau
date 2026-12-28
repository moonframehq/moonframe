-- Settings, Environment: the variables and secrets the terminals and agents
-- Simple starts are given, as a table to filter, with an editor that opens
-- under a row. The `env` provider keeps them (crates/moonframe-env); this
-- never sees a secret's value, only its last characters, and sends one only
-- as the user types it.

local checkbox = use "checkbox"
local chips = use "chips"
local icon_button = use "icon-button"
local menu = use "menu"
local notice = use "notice"
local pill = use "pill"
local segmented = use "segmented"

type Props = { env: any?, agents: { string }? }

type Draft = {
	-- The variable edited; nil for a new one.
	id: number?,
	name: string,
	secret: boolean,
	-- It was kept as a secret: its value is not here to send again.
	kept_secret: boolean,
	kind: string,
	folder: string,
	agents: { [string]: boolean },
	-- The SSH key made for agents: it has hosts, and no value to type.
	ssh: boolean,
	-- Its hosts as the user typed them; nil until they do, and then not sent:
	-- they may have changed since the editor opened.
	hosts: string?,
}

type State = {
	filter: string,
	query: string,
	-- "new", or the id of the variable whose editor is open.
	open: (number | string)?,
	draft: Draft?,
	problem: string?,
	busy: boolean,
	-- The id whose menu is open.
	menu: number?,
	importing: boolean,
	-- Names in the pasted text a tool may run: nothing is imported until the
	-- user says what to do with them.
	asks: { string }?,
	-- The import waited for, by its number: an answer to another one is about
	-- a text no longer there.
	waiting: number?,
	told: string?,
}

local PROVIDER = "provider:env"

-- What the user typed as a value (for a secret kept already, empty keeps
-- it) and the .env text pasted: in this module's memory, never in state,
-- which is saved to disk as it changes.
local typed = { value = "", import = "" }
-- Counts the imports sent; never starts over, so no two share a number.
local imports = 0
local AGENTS = { "claude", "codex" }

local function find(env: any, id: number): any
	for _, var in (env and env.vars) or {} do
		if var.id == id then
			return var
		end
	end
	return nil
end

-- The hosts typed, apart by commas or spaces.
local function hosts_of(text: string): { string }
	local hosts: { string } = {}
	for host in string.gmatch(text, "[^%s,]+") do
		table.insert(hosts, host)
	end
	return hosts
end

local function draft_of(var: any?): Draft
	-- A plain value shows whole, so it is edited in place.
	typed.value = if var and not var.secret then var.shown else ""
	local scope = (var and var.scope) or { kind = "everywhere" }
	local agents: { [string]: boolean } = {}
	for _, agent in scope.agents or {} do
		agents[agent] = true
	end
	return {
		id = var and var.id,
		name = (var and var.name) or "",
		secret = if var then var.secret else true,
		kept_secret = var ~= nil and var.secret,
		kind = scope.kind or "everywhere",
		folder = scope.folder or "",
		agents = agents,
		ssh = var ~= nil and var.ssh ~= nil,
	}
end

local function scope_of(draft: Draft): any
	if draft.kind == "folder" then
		return { kind = "folder", folder = draft.folder }
	elseif draft.kind == "agents" then
		local agents: { string } = {}
		for agent, on in draft.agents do
			if on then
				table.insert(agents, agent)
			end
		end
		table.sort(agents)
		return { kind = "agents", agents = agents }
	end
	return { kind = "everywhere" }
end

local function scope_pill(scope: any): any
	if scope.kind == "folder" then
		return pill { label = scope.folder, icon = "folder" }
	elseif scope.kind == "agents" then
		return pill { label = `Only {table.concat(scope.agents or {}, ", ")}`, icon = "bot" }
	end
	return pill { label = "Everywhere", icon = "globe", tone = "warning", tooltip = "Every terminal and agent can read it" }
end

local function shows(state: State, var: any): boolean
	local secret = var.secret or var.ssh ~= nil
	if state.filter == "secret" and not secret then
		return false
	elseif state.filter == "plain" and secret then
		return false
	end
	local query = string.lower(state.query)
	return query == "" or string.find(string.lower(var.name), query, 1, true) ~= nil
end

-- What puts the key on a host.
local function key_steps(ssh: any): any
	return ui.column {
		key = "key-steps",
		gap = "small",
		ui.text { "The app made this key for agents, which ask for it when they need a host. A host takes it once this is in its ~/.ssh/authorized_keys:", size = "small", tone = "muted", wrap = true },
		ui.row {
			class = "env-key",
			gap = "small",
			align = "center",
			ui.row { grow = true, ui.text { ssh.public, truncate = true, class = "env-mono", size = "small" } },
			ui.button { "Copy public key", icon = "copy", small = true, variant = "outline", copy = ssh.public },
		},
	}
end

-- The hosts agents say they reached, which other chats are told of only once
-- the user confirms them.
local function hosts_waiting(id: number, hosts: { string }): any
	local rows: { any } = {}
	for at, host in hosts do
		table.insert(
			rows,
			ui.row {
				-- A host has characters a key may not.
				key = `waiting-{at}`,
				class = "env-key",
				gap = "small",
				align = "center",
				-- Whole: what is cut off may be whose host it is.
				ui.column { grow = true, ui.text { host, wrap = true, class = "env-mono", size = "small" } },
				ui.button { "Dismiss", small = true, variant = "ghost", msg = { settle = host, id = id, keep = false } },
				ui.button { "Confirm", small = true, variant = "outline", msg = { settle = host, id = id, keep = true } },
			}
		)
	end
	return ui.column {
		key = "waiting",
		gap = "small",
		ui.text { "An agent says it logged in here with this key. Confirm only a host of yours: later chats are then told they can use it.", size = "small", tone = "warning", wrap = true },
		table.unpack(rows),
	}
end

local function editor(state: State, props: Props): any
	local draft = state.draft :: Draft
	local kept = draft.kept_secret
	local var = if draft.id then find(props.env, draft.id) else nil
	local made = var and var.ssh
	local agents: { any } = {}
	local selected: { string } = {}
	local offered = if props.agents and #props.agents > 0 then props.agents else AGENTS
	for _, agent in offered do
		table.insert(agents, { id = agent, label = agent, icon = `agent-{agent}` })
	end
	for agent, on in draft.agents do
		if on then
			table.insert(selected, agent)
		end
	end
	return ui.column {
		key = "editor",
		class = "env-editor",
		gap = "small",
		made and key_steps(made),
		made and #(made.waiting or {}) > 0 and hosts_waiting(var.id, made.waiting),
		ui.row {
			gap = "small",
			align = "center",
			ui.input { id = "env-name", value = draft.name, placeholder = "NAME", mono = true, width = 220, change = { field = "name" } },
			draft.ssh and ui.input { id = "env-hosts", value = draft.hosts or table.concat((made and made.hosts) or {}, ", "), placeholder = "Hosts it works on: deploy@web1, db", mono = true, grow = true, change = { field = "hosts" }, submit = "save" },
			not draft.ssh and ui.input {
				id = if draft.secret then "env-secret" else "env-value",
				value = typed.value,
				placeholder = if kept and draft.secret then "Leave empty to keep the current value" elseif kept then "Type the value again to show it" else "Value",
				secret = draft.secret,
				mono = true,
				grow = true,
				change = { field = "value" },
				submit = "save",
			},
		},
		ui.row {
			gap = "normal",
			align = "center",
			ui.text { "Given to", size = "small", tone = "muted" },
			segmented {
				small = true,
				event = "kind",
				selected = draft.kind,
				options = { { id = "everywhere", label = "Everywhere" }, { id = "folder", label = "A folder" }, { id = "agents", label = "Some agents" } },
			},
			ui.row { grow = true },
			not draft.ssh and checkbox { label = "Secret", checked = draft.secret, msg = "secret" },
		},
		draft.kind == "folder" and ui.input { id = "env-folder", value = draft.folder, placeholder = "~/code/project", mono = true, change = { field = "folder" } },
		draft.kind == "agents" and chips { chips = agents, selected = selected, event = "agent" },
		ui.text {
			if draft.ssh then `Simple keeps the private half in the system's keyring, and logs in with it only for chats it is given to, once one asks, until 10 minutes pass unused. {if props.env.open_keyring then "On Linux any program you run, agents too, can read the keyring while it is unlocked: limiting who gets the key holds back Simple, not a program that copies it. " else ""}On the hosts, give it a user that can do only what agents should.`
			elseif draft.kind == "agents" then "Only those agents' chats get it. Terminals never do."
			elseif draft.kind == "folder" then "Terminals and agents started in that folder or under it get it."
			else "Every terminal and agent Simple starts gets it, and anything they run can read it.",
			size = "small",
			tone = if draft.ssh or (draft.kind == "everywhere" and draft.secret) then "warning" else "muted",
			wrap = true,
		},
		state.problem and ui.text { state.problem, tone = "danger", size = "small", wrap = true },
		ui.row {
			gap = "small",
			align = "center",
			ui.row { grow = true },
			ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
			ui.button { "Save", small = true, variant = "primary", disabled = state.busy or draft.name == "", msg = "save" },
		},
	}
end

-- The row's ⋯: a click opens its menu, as a right-click on the row does.
local function more(state: State, var: any): any
	local open = state.menu == var.id
	local button = icon_button { icon = "ellipsis", size = "small", tooltip = "More", active = open, msg = if open then "close-menu" else { menu = var.id } }
	if not open then
		return button
	end
	return ui.popover {
		open = true,
		dismiss = "close-menu",
		side = "bottom",
		align = "end",
		gap = 4,
		width = 170,
		class = "env-menu",
		content = menu {
			items = {
				-- `edit` closes an open editor, and what is typed in it.
				{ id = "edit", label = "Edit", icon = "pencil", msg = if state.open == var.id then "close-menu" else { edit = var.id } },
				{ id = "copy", label = "Copy name", icon = "copy", copy = var.name, msg = "close-menu" },
				var.ssh and { id = "copy-key", label = "Copy public key", icon = "key-round", copy = var.ssh.public, msg = "close-menu" },
				"separator",
				{ id = "delete", label = "Delete", icon = "trash-2", danger = true, msg = { delete = var.id } },
			},
		},
		button,
	}
end

local function row(state: State, var: any): any
	local shown = var.shown
	if var.ssh then
		local waiting = #(var.ssh.waiting or {})
		shown = if waiting > 0
			then (if waiting == 1 then "1 host to confirm" else `{waiting} hosts to confirm`)
			elseif #var.ssh.hosts > 0 then table.concat(var.ssh.hosts, ", ")
			else "Not on a host yet"
	end
	return ui.row {
		key = `var-{var.id}`,
		class = if state.open == var.id or state.menu == var.id then "env-row env-row-open" else "env-row",
		align = "center",
		gap = "normal",
		msg = { edit = var.id },
		context = { menu = var.id },
		ui.row {
			width = 200,
			gap = "small",
			align = "center",
			ui.icon { if var.ssh then "key-round" elseif var.secret then "lock" else "variable", tone = "muted" },
			ui.text { var.name, truncate = true, class = "env-mono" },
		},
		ui.row { grow = true, ui.text { shown, truncate = true, tone = "muted", class = "env-mono" } },
		ui.row { width = 170, if var.refused then pill { label = "Not given", icon = "ban", tone = "warning", tooltip = `{var.refused}. Delete it, or rename it.` } else scope_pill(var.scope) },
		ui.row { width = 28, shrink = false, justify = "end", more(state, var) },
	}
end

-- What the table looks like in use, faded, while there is nothing in it.
local GHOSTS = {
	{ name = "GITHUB_TOKEN", shown = "••••••••Q7aF", icon = "lock", scope = { label = "Everywhere", icon = "globe" }, opacity = 0.5 },
	{ name = "OPENAI_API_KEY", shown = "••••••••x2Lm", icon = "lock", scope = { label = "Only codex", icon = "bot" }, opacity = 0.35 },
	{ name = "RUST_LOG", shown = "debug", icon = "variable", scope = { label = "~/code/project", icon = "folder" }, opacity = 0.2 },
}

local function ghost(example: any): any
	return ui.row {
		key = `ghost-{example.name}`,
		class = "env-ghost",
		style = { opacity = example.opacity },
		align = "center",
		gap = "normal",
		ui.row { width = 200, gap = "small", align = "center", ui.icon { name = example.icon, tone = "muted" }, ui.text { example.name, truncate = true, class = "env-mono" } },
		ui.row { grow = true, ui.text { example.shown, truncate = true, tone = "muted", class = "env-mono" } },
		ui.row { width = 170, pill(example.scope) },
		ui.row { width = 28 },
	}
end

local function told(answer: any): string
	local errors = answer.errors or {}
	return `Imported {answer.imported}.` .. (if #errors > 0 then ` Left out: {table.concat(errors, "; ")}` else "")
end

-- Sends the pasted text; it stays until the answer, which may ask about it.
local function import(state: State, risky: string?): { any }
	imports += 1
	state.waiting, state.problem = imports, nil
	return { { to = PROVIDER, msg = { import = typed.import, risky = risky, request = imports } } }
end

local function importer(state: State): any
	local waiting = state.waiting ~= nil
	return ui.column {
		key = "import",
		class = "env-editor",
		gap = "small",
		ui.text { "Paste a .env file. Each NAME=value line is kept as a secret, given everywhere; one of a name already there is replaced.", size = "small", tone = "muted", wrap = true },
		ui.input { id = "env-import", value = typed.import, multiline = true, rows = 6, mono = true, placeholder = "GITHUB_TOKEN=ghp_…", change = { field = "import" } },
		state.problem and ui.text { state.problem, tone = "danger", size = "small", wrap = true },
		state.asks and ui.text {
			`A program may run what some of these say: {table.concat(state.asks, ", ")}. Keep them only if you know who wrote this file.`,
			tone = "warning",
			size = "small",
			wrap = true,
		},
		ui.row {
			gap = "small",
			ui.row { grow = true },
			ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
			state.asks and ui.button { "Import all", small = true, variant = "outline", disabled = waiting, msg = { import = "keep" } },
			if state.asks
				then ui.button { "Import without them", small = true, variant = "primary", disabled = waiting, msg = { import = "leave" } }
				else ui.button { "Import", small = true, variant = "primary", disabled = waiting or typed.import == "", msg = "import" },
		},
	}
end

return component {
	title = "Simple Environment",
	category = "Simple",
	icon = "variable",
	description = "Settings' Environment page: the variables and secrets Simple's terminals and agents start with, to filter, add, import, edit and delete.",
	when = "Simple's Settings only: the `env` provider takes changes from its `env` mods.",
	props = {
		["env"] = "`app.env`",
		["agents"] = "the agents a variable can be given to, `app.chat.agents`",
	},
	styles = {
		[".env-mono"] = { font = "mono" },
		[".env-head"] = { padding = { 0, 8 } },
		[".env-ghost"] = { padding = { 6, 8 }, border = "top", border_color = "border" },
		[".env-start"] = { padding = { 18, 0 } },
		[".env-menu"] = { padding = 4, radius = 10 },
		[".env-row"] = { padding = { 6, 8 }, border = "top", border_color = "border" },
		[".env-row:hover"] = { background = "list-hover" },
		[".env-key"] = { padding = { 6, 8 }, background = "muted-foreground/8", radius = 8 },
		[".env-row-open"] = { background = "list-hover" },
		[".env-editor"] = { padding = { 12, 12 }, background = "muted-foreground/5", radius = 10, margin = { 4, 0, 8, 0 } },
	},
	example = {
		agents = { "claude", "codex" },
		env = {
			vars = {
				{ id = 1, name = "GITHUB_TOKEN", secret = true, shown = "••••••••Q7aF", scope = { kind = "everywhere" } },
				{ id = 2, name = "OPENAI_API_KEY", secret = true, shown = "••••••••x2Lm", scope = { kind = "agents", agents = { "codex" } } },
				{ id = 4, name = "AGENT_SSH_KEY", secret = false, shown = "/home/me/.local/state/simple/agent_ed25519.pub", scope = { kind = "agents", agents = { "claude" } }, ssh = { public = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample agents-of-me@laptop", hosts = { "deploy@web1", "db" }, waiting = {}, path = "/home/me/.local/state/simple/agent_ed25519.pub" } },
				{ id = 3, name = "RUST_LOG", secret = false, shown = "moonframe=debug", scope = { kind = "folder", folder = "~/code/moonframe" } },
			},
		},
	},

	init = function(previous: any): State
		local state = previous or {}
		typed.value, typed.import = "", ""
		return { filter = state.filter or "all", query = state.query or "", busy = false, importing = false }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if (msg == "add" or msg == "show-import") and #((props.env and props.env.vars) or {}) == 0 then
			-- An empty page shows no filter: one left on would hide what is added.
			state.filter, state.query = "all", ""
		end
		if msg == "add" then
			state.open, state.draft, state.problem, state.importing = "new", draft_of(nil), nil, false
		elseif msg == "show-import" then
			state.importing, state.open, state.draft, state.told, state.asks, state.problem, state.waiting = true, nil, nil, nil, nil, nil, nil
		elseif msg == "cancel" then
			state.open, state.draft, state.problem, state.importing, state.asks, state.waiting = nil, nil, nil, false, nil, nil
			typed.value, typed.import = "", ""
		elseif msg == "secret" and state.draft then
			state.draft.secret = not state.draft.secret
		elseif msg == "save" or (type(msg) == "table" and msg.msg == "save") then
			local draft = state.draft
			if not draft then
				return nil, nil
			end
			if draft.ssh then
				if type(msg) == "table" and msg.value ~= nil then
					draft.hosts = msg.value
				end
				state.busy, state.problem = true, nil
				local key = { id = draft.id, name = draft.name, hosts = if draft.hosts then hosts_of(draft.hosts) else nil, scope = scope_of(draft) }
				return state, { { to = PROVIDER, msg = { save = key } } }
			end
			if type(msg) == "table" and msg.value ~= nil then
				typed.value = msg.value
			end
			local save: any = { id = draft.id, name = draft.name, secret = draft.secret, scope = scope_of(draft) }
			-- Empty keeps a secret's value; a plain one is sent as it reads.
			if typed.value ~= "" or draft.id == nil or not draft.kept_secret then
				save.value = typed.value
			end
			state.busy, state.problem = true, nil
			return state, { { to = PROVIDER, msg = { save = save } } }
		elseif msg == "close-menu" then
			state.menu = nil
		elseif msg == "import" then
			return state, import(state, nil)
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.import then
			return state, import(state, msg.import)
		elseif msg.request and msg.request ~= state.waiting then
			-- Of a text changed or closed since. What it imported still was.
			if not msg.imported then
				return nil, nil
			end
			state.told = told(msg)
		elseif msg.asks then
			state.asks, state.problem, state.waiting = msg.asks, nil, nil
		elseif msg.settle then
			local draft = state.draft
			if msg.keep and draft and draft.hosts then
				-- What they typed is sent whole: it keeps this one too.
				draft.hosts = `{draft.hosts}, {msg.settle}`
			end
			state.problem = nil
			return state, { { to = PROVIDER, msg = { host = { id = msg.id, name = msg.settle, keep = msg.keep } } } }
		elseif msg.menu then
			state.menu = msg.menu
		elseif msg.delete then
			state.menu, state.problem = nil, nil
			if state.open == msg.delete then
				state.open, state.draft, state.problem = nil, nil, nil
				typed.value = ""
			end
			return state, { { to = PROVIDER, msg = { delete = msg.delete } } }
		elseif msg.edit then
			state.menu = nil
			if state.open == msg.edit then
				state.open, state.draft = nil, nil
				typed.value = ""
			else
				local var = find(props.env, msg.edit)
				state.open, state.draft, state.problem, state.importing = msg.edit, draft_of(var), nil, false
			end
		elseif msg.filter then
			state.filter = msg.filter
		elseif msg.kind and state.draft then
			state.draft.kind = msg.kind
		elseif msg.agent and state.draft then
			state.draft.agents[msg.agent] = not state.draft.agents[msg.agent]
		elseif msg.field == "query" then
			state.query = msg.value or ""
		elseif msg.field == "import" then
			-- Pasted text and a typed value go to `typed`, never to state.
			typed.import = msg.value or ""
			-- What was asked was about the text as it was.
			state.asks, state.waiting = nil, nil
		elseif msg.field == "value" then
			typed.value = msg.value or ""
		elseif msg.field == "name" and state.draft then
			state.draft.name = msg.value or ""
		elseif msg.field == "hosts" and state.draft then
			state.draft.hosts = msg.value or ""
		elseif msg.field == "folder" and state.draft then
			state.draft.folder = msg.value or ""
		elseif msg.saved then
			state.busy, state.open, state.draft = false, nil, nil
			typed.value = ""
		elseif msg.error then
			state.busy, state.waiting, state.problem = false, nil, msg.error
		elseif msg.imported then
			typed.import, state.importing, state.asks, state.waiting = "", false, nil, nil
			state.told = told(msg)
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State): any
		local env = props.env or {}
		local vars = env.vars or {}
		local secrets = 0
		for _, var in vars do
			if var.secret or var.ssh then
				secrets += 1
			end
		end
		local trouble = env.unread or env.unsaved
		-- Not while the saved ones can't be read: there may be some.
		local empty = #vars == 0 and not env.unread
		local idle = empty and state.open ~= "new" and not state.importing
		local rows: { any } = {
			ui.row {
				class = "env-head",
				gap = "normal",
				ui.row { width = 200, ui.text { "Name", size = "small", tone = "muted" } },
				ui.row { grow = true, ui.text { "Value", size = "small", tone = "muted" } },
				ui.row { width = 170, ui.text { "Given to", size = "small", tone = "muted" } },
				ui.row { width = 28 },
			},
		}
		if state.open == "new" then
			table.insert(rows, editor(state, props))
		end
		for _, var in vars do
			if shows(state, var) then
				table.insert(rows, row(state, var))
				if state.open == var.id and state.draft then
					table.insert(rows, editor(state, props))
				end
			end
		end
		if idle then
			for _, example in GHOSTS do
				table.insert(rows, ghost(example))
			end
		end
		return ui.column {
			gap = "normal",
			ui.text { `Terminals and agents start with these. Anything they run can read a secret, so give each only where it's needed. {if env.in_file then "A" else "Secrets stay in the Keychain; a"} change reaches what starts next.`, size = "small", tone = "muted", wrap = true },
			env.in_file and notice {
				id = "in-file",
				tone = "warning",
				title = "This development build can't use the Keychain",
				text = "Secrets you add here are kept in a file that any program you run can read. Agents can't get an SSH key, as it could be copied to log in to your hosts. Use a released version of Simple for both.",
			},
			trouble and ui.row {
				gap = "small",
				align = "center",
				ui.text { if env.unread then `The saved variables can't be read: {env.unread}` else `Your last change is not saved: {env.unsaved}`, tone = "warning", size = "small", wrap = true },
				ui.button { "Try again", small = true, variant = "outline", to = PROVIDER, msg = { retry = true } },
			},
			not empty and ui.row {
				align = "center",
				gap = "small",
				segmented {
					small = true,
					event = "filter",
					selected = state.filter,
					options = { { id = "all", label = "All", count = #vars }, { id = "secret", label = "Secrets", count = secrets }, { id = "plain", label = "Plain", count = #vars - secrets } },
				},
				ui.input { id = "env-filter", value = state.query, placeholder = "Filter", grow = true, change = { field = "query" } },
				ui.button { "Add variable", icon = "plus", small = true, variant = "outline", msg = "add" },
				ui.button { "Import .env", icon = "file-down", small = true, variant = "ghost", msg = "show-import" },
			},
			state.importing and importer(state),
			state.problem and not state.draft and not state.importing and ui.text { state.problem, tone = "danger", size = "small", wrap = true },
			state.told and ui.text { state.told, size = "small", tone = "muted", wrap = true },
			not (empty and state.importing) and ui.column { gap = "none", table.unpack(rows) },
			idle and ui.row {
				class = "env-start",
				gap = "small",
				justify = "center",
				ui.button { "Add variable", icon = "plus", small = true, variant = "primary", msg = "add" },
				ui.button { "Import .env", icon = "file-down", small = true, variant = "outline", msg = "show-import" },
			},
		}
	end,
}
