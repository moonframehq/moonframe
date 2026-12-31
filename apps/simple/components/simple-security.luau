-- Settings, Security: a card for each key made for agents, the SSH key they
-- log in to hosts with and the GPG key that signs their commits. The `env`
-- provider keeps both as variables (crates/moonframe-env); no private half
-- ever reaches this.

local given_to_pill = use "given-to-pill"
local icon_button = use "icon-button"

type Props = { env: any?, agents: { string }?, hosts: boolean? }

type Draft = {
	-- The key edited; nil for a signing key to create.
	id: number?,
	name: string,
	email: string,
	scope: any,
	acknowledge: boolean?,
}

type SaveKind = "key" | "make-ssh" | "add-host" | "remove-host"

-- A card: that of the key with this id, or of one there is not yet, "new" for
-- signing.
type Card = number | "new" | "no-ssh"

type State = {
	draft: Draft?,
	-- The save waited for, by its number: a late answer to another is not
	-- about what shows now.
	request: { id: number, kind: SaveKind, at: Card }?,
	-- Errors without a request number can arrive after another card was used.
	page_problem: string?,
	-- The key whose host is being typed, and the host.
	adding: number?,
	host: string,
	-- The key whose menu is open.
	menu: number?,
	-- What went wrong or was done, and the card it is about.
	at: Card?,
	problem: string?,
	told: string?,
}

local PROVIDER = "provider:env"
local requests = 0

local function find(env: any, id: number?): any
	for _, var in (env and env.vars) or {} do
		if var.id == id then
			return var
		end
	end
	return nil
end

local function draft_of(var: any): Draft
	return { id = var.id, name = var.name, email = "", scope = table.clone(var.scope) }
end

local function clear(state: State, at: Card?)
	state.at, state.problem, state.told, state.menu = at, nil, nil, nil
	state.page_problem = nil
end

local function send_save(state: State, save: any, kind: SaveKind): { any }
	requests += 1
	local at = save.id or "new"
	clear(state, at)
	state.request = { id = requests, kind = kind, at = at }
	return { { to = PROVIDER, msg = { save = save, request = requests } } }
end

-- Saves the hosts of the SSH key `var`, all else as it is.
local function save_hosts(state: State, var: any, hosts: { string }, kind: "add-host" | "remove-host"): { any }
	return send_save(state, { id = var.id, name = var.name, scope = var.scope, hosts = hosts }, kind)
end

-- What the user typed, or what the input sent as they pressed Return.
local function entered(msg: any, typed: string): string
	return if type(msg) == "table" and msg.value ~= nil then msg.value else typed
end

local function needs_consent(draft: Draft, env: any): boolean
	return draft.id == nil and env ~= nil and env.open_keyring == true and not draft.acknowledge
end

local function outcome(state: State, at: Card): (any, any)
	if state.at ~= at then
		return nil, nil
	end
	return state.problem and ui.text { state.problem, tone = "danger", size = "small", wrap = true }, state.told and ui.text { state.told, tone = "muted", size = "small", wrap = true }
end

local function code(text: string, copy: string, label: string): any
	return ui.row {
		class = "key-card-code",
		gap = "small",
		align = "center",
		ui.row { grow = true, ui.text { text, truncate = true, class = "key-card-mono", size = "small" } },
		ui.button { label, icon = "copy", small = true, variant = "ghost", copy = copy },
	}
end

local function more(state: State, var: any): any
	local open = state.menu == var.id
	local button = icon_button { icon = "ellipsis", size = "small", tooltip = "More", active = open, msg = if open then "close-menu" else { menu = var.id } }
	if not open then
		return button
	end
	local menu = use "menu"
	return ui.popover {
		open = true,
		dismiss = "close-menu",
		side = "bottom",
		align = "end",
		gap = 4,
		width = 210,
		class = "key-card-menu",
		content = menu {
			items = {
				{ id = "edit", label = "Change who gets it", icon = "pencil", msg = { edit = var.id } },
				"separator",
				{ id = "delete", label = "Delete key", icon = "trash-2", danger = true, msg = { delete = var.id } },
			},
		},
		button,
	}
end

local function card(key: string, icon: any, title: string, aside: { any }, content: { any }): any
	return ui.column {
		key = key,
		class = "key-card",
		gap = "normal",
		shrink = false,
		ui.row {
			gap = "small",
			align = "center",
			ui.row { class = "key-card-icon", width = 30, height = 30, shrink = false, align = "center", justify = "center", ui.icon { name = icon } },
			ui.text { title, weight = "semibold" },
			ui.spacer(),
			table.unpack(aside),
		},
		table.unpack(content),
	}
end

-- Who gets a key, and for a signing key to create, whose commits it signs.
local function editor(state: State, props: Props, about: string): any
	local checkbox = use "checkbox"
	local given_to_field = use "given-to-field"
	local draft = state.draft :: Draft
	local new = draft.id == nil
	return ui.column {
		key = "editor",
		class = "key-card-editor",
		gap = "small",
		if new
			then ui.input { id = "key-email", value = draft.email, placeholder = "The email Git uses for commits", change = { field = "email" }, submit = "save" }
			else ui.row {
				gap = "normal",
				align = "center",
				ui.text { "Variable", size = "small", tone = "muted" },
				ui.input { id = "key-name", value = draft.name, mono = true, width = 220, change = { field = "name" }, submit = "save" },
			},
		given_to_field { id = "key-folder", scope = draft.scope, agents = props.agents },
		ui.text { about, size = "small", tone = "muted", wrap = true },
		new and props.env.open_keyring and checkbox { label = "I understand that programs on this computer can copy the signing key", checked = draft.acknowledge == true, msg = "acknowledge" },
		ui.row {
			gap = "small",
			align = "center",
			ui.row { grow = true },
			ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
			ui.button {
				if new then "Create GPG key" else "Save",
				small = true,
				variant = "primary",
				disabled = state.request ~= nil or draft.name == "" or needs_consent(draft, props.env),
				msg = "save",
			},
		},
	}
end

-- A host an agent says it reached, which other chats are told of only once
-- the user confirms it.
local function host_waiting(id: number, at: number, host: string): any
	return ui.row {
		-- A host has characters a key may not.
		key = `waiting-{at}`,
		class = "key-card-waiting",
		gap = "small",
		align = "center",
		ui.column {
			grow = true,
			gap = "none",
			-- Whole: what is cut off may be whose host it is.
			ui.text { host, wrap = true, class = "key-card-mono", size = "small" },
			ui.text { "An agent says it logged in here. Confirm only a host of yours.", size = "small", tone = "warning", wrap = true },
		},
		ui.button { "Dismiss", small = true, variant = "ghost", msg = { settle = host, id = id, keep = false } },
		ui.button { "Confirm", small = true, variant = "outline", msg = { settle = host, id = id, keep = true } },
	}
end

local function hosts(state: State, var: any): any
	local busy = state.request ~= nil
	local row: { [any]: any } = { gap = "small", align = "center", wrap = true }
	table.insert(row, ui.text { if #var.ssh.hosts > 0 then "Works on" else "Not on a host yet", size = "small", tone = "muted" })
	for at, host in var.ssh.hosts do
		table.insert(
			row,
			ui.row {
				key = `host-{at}`,
				class = "key-card-host",
				align = "center",
				hug = true,
				ui.icon { name = "server", size = "small", tone = "muted" },
				ui.text { host, size = "small", class = "key-card-mono" },
				ui.row { class = "key-card-remove", tooltip = `Remove {host}`, msg = if busy then nil else { remove_host = host, id = var.id }, ui.icon { name = "x", size = "small" } },
			}
		)
	end
	if state.adding ~= var.id then
		table.insert(row, ui.button { "Add host", icon = "plus", small = true, variant = "ghost", msg = { add_host = var.id } })
	end
	return ui.row(row)
end

-- Several may be pasted, apart by commas or spaces.
local function each_host(typed: string): { string }
	local all: { string } = {}
	for one in string.gmatch(typed, "[^%s,]+") do
		table.insert(all, one)
	end
	return all
end

-- `host` or `user@host` as one word of a shell's that `ssh` takes for no
-- option. The provider has the last word on what is kept (`check_host`).
local function is_plain(host: string): boolean
	local name = string.match(host, "^[%w%._][%w%._%-]*@(.+)$") or host
	local _, colons = string.gsub(name, ":", "")
	-- One colon would be a port, more are an IPv6 address.
	return colons ~= 1 and string.match(name, "^[%w%._:][%w%._:%-]*$") ~= nil
end

-- What the user runs to put the key on the hosts `typed`, with their own
-- login; nil until each is one. It holds the key shown here: the file that
-- `ssh-copy-id` would read, any program could have changed.
local function install_command(public: string, typed: string): string?
	local all = each_host(typed)
	local blob = string.match(public, "^ssh%-ed25519 ([%w%+/=]+)")
	if #all == 0 or not blob or not string.match(public, "^[%w%+/=@%._ %-]+$") then
		return nil
	end
	local commands: { string } = {}
	for _, host in all do
		if not is_plain(host) then
			return nil
		end
		-- Once, also when run again, and never at the end of another's line.
		-- A line with options before the key counts, one commented out doesn't.
		table.insert(commands, `ssh {host} 'umask 077; mkdir -p ~/.ssh; grep -qs "^[[:space:]]*[^#[:space:]].*{blob}" ~/.ssh/authorized_keys || printf "\\n%s\\n" "{public}" >> ~/.ssh/authorized_keys'`)
	end
	return table.concat(commands, "; ")
end

local function host_editor(state: State, var: any): any
	local install = install_command(var.ssh.public, state.host)
	return ui.column {
		key = "add-host",
		class = "key-card-editor",
		gap = "small",
		ui.input { id = "key-host", value = state.host, placeholder = "deploy@web1", mono = true, change = { field = "host" }, submit = "save-host" },
		ui.text {
			if install then "Run this in a terminal: it logs in as you do and puts the key there. Then add the host, so that chats know of it." else "Your host, as you give it to ssh. Pick a user that can do only what agents should.",
			size = "small",
			tone = "muted",
			wrap = true,
		},
		install and code(install, install, "Copy command"),
		ui.row {
			gap = "small",
			align = "center",
			ui.row { grow = true },
			ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
			ui.button { "Add", small = true, variant = "primary", disabled = state.request ~= nil or state.host == "", msg = "save-host" },
		},
	}
end

local function ssh_card(state: State, props: Props, var: any): any
	local problem, told = outcome(state, var.id)
	local content: { any } = { code(var.ssh.public, var.ssh.public, "Copy public key") }
	table.insert(content, hosts(state, var))
	if state.adding == var.id then
		table.insert(content, host_editor(state, var))
	end
	for at, host in var.ssh.waiting or {} do
		table.insert(content, host_waiting(var.id, at, host))
	end
	if state.draft and state.draft.id == var.id then
		table.insert(content, editor(state, props, "Simple logs in with the key only for chats it is given to, once one asks, until 10 minutes pass unused."))
	end
	if problem then
		table.insert(content, problem)
	end
	if told then
		table.insert(content, told)
	end
	return card(`key-{var.id}`, "key-round", "SSH key", { given_to_pill { scope = var.scope }, more(state, var) }, content)
end

local SIGNS = "You approve each commit here. Programs in allowed chats can request signatures for any repository."

-- In fours, as `gpg --fingerprint` prints it.
local function fingerprint(hex: string): string
	local fours = string.gsub(hex, "%x%x%x%x", "%0 ")
	return (string.gsub(fours, " $", ""))
end

local function signing_card(state: State, props: Props, var: any): any
	local problem, told = outcome(state, var.id)
	local content: { any } = {
		ui.column {
			gap = "small",
			ui.text { "Fingerprint", size = "small", tone = "muted" },
			code(fingerprint(var.gpg.fingerprint), var.gpg.public, "Copy GPG public key"),
		},
		ui.row {
			gap = "small",
			align = "center",
			ui.row { grow = true, ui.text { `{var.gpg.email} · you approve each commit`, size = "small", tone = "muted", truncate = true } },
			ui.button { "Back up revocation certificate", small = true, variant = "outline", msg = { backup = var.id } },
		},
		ui.text { "Add the public key to your Git host as a GPG key. Without a private copy of the certificate, a lost key can't be revoked.", size = "small", tone = "muted", wrap = true },
	}
	if state.draft and state.draft.id == var.id then
		table.insert(content, editor(state, props, SIGNS))
	end
	if problem then
		table.insert(content, problem)
	end
	if told then
		table.insert(content, told)
	end
	return card(`key-{var.id}`, "signature", "GPG signing key", { given_to_pill { scope = var.scope }, more(state, var) }, content)
end

-- Where there is no key yet: what makes one.
local function no_ssh_card(state: State): any
	local problem = outcome(state, "no-ssh")
	local create = ui.button { "Create SSH key", small = true, variant = "outline", disabled = state.request ~= nil, msg = "make-ssh" }
	local content: { any } = {
		ui.text { "No key yet. Create one for agents and put it on your hosts now, or Simple makes it when an agent first needs a host.", size = "small", tone = "muted", wrap = true },
	}
	if problem then
		table.insert(content, problem)
	end
	return card("no-ssh", "key-round", "SSH key", { create }, content)
end

local function no_signing_card(state: State, props: Props): any
	local problem = outcome(state, "new")
	local can = props.env.commit_signing == true
	local creating = state.draft ~= nil and state.draft.id == nil
	local content: { any } = {
		ui.text {
			if can then "Create a GPG key that signs agents' commits, separate from your own. The public key includes the email you give it." else "Agents' commits can't be signed on this computer.",
			size = "small",
			tone = "muted",
			wrap = true,
		},
	}
	if creating then
		table.insert(content, editor(state, props, SIGNS))
	end
	if problem then
		table.insert(content, problem)
	end
	return card("no-signing", "signature", "GPG signing key", { can and not creating and ui.button { "Set up signing", small = true, variant = "outline", msg = "set-up" } }, content)
end

-- It can open the native dialog, but never receives the commit, and has no
-- action for approving a signature.
local function signing_request(id: number): any
	return ui.row {
		key = `commit-{id}`,
		class = "key-card-commit",
		gap = "small",
		align = "center",
		shrink = false,
		ui.icon { name = "git-commit-horizontal", tone = "accent" },
		ui.column {
			grow = true,
			gap = "none",
			ui.text { "A commit is waiting for your approval", weight = "medium" },
			ui.text { "Git waits up to 3 minutes for you to sign or refuse it.", size = "small", tone = "muted", wrap = true },
		},
		ui.button { "Review commit", small = true, variant = "primary", msg = { review_commit = id } },
	}
end

return component {
	title = "Simple Security",
	category = "Simple",
	icon = "shield-check",
	description = "Settings' Security page: a card for the SSH key and the GPG signing key made for agents, and the commit waiting for approval.",
	when = "Simple's Settings only: the `env` provider takes changes from its `env` mods.",
	props = {
		["env"] = "`app.env`",
		["agents"] = "the agents a key can be given to, `app.chat.agents`",
		["hosts"] = "false where agents get no SSH key, as on Windows",
	},
	styles = {
		[".key-card"] = { padding = 14, border = "all", border_color = "border", radius = 12, background = "card" },
		[".key-card-icon"] = { background = "accent/12", color = "accent", radius = 8 },
		[".key-card-mono"] = { font = "mono" },
		[".key-card-code"] = { padding = { 6, 8 }, background = "muted-foreground/8", radius = 8 },
		[".key-card-host"] = { padding = { 2, 4, 2, 8 }, gap = 5, background = "muted-foreground/14", radius = 7 },
		[".key-card-remove"] = { padding = 2, radius = 5, color = "muted-foreground" },
		[".key-card-remove:hover"] = { background = "list-hover", color = "foreground" },
		[".key-card-waiting"] = { padding = { 6, 8 }, background = "warning/10", radius = 8 },
		[".key-card-editor"] = { padding = 12, background = "muted-foreground/5", radius = 10 },
		[".key-card-menu"] = { padding = 4, radius = 10 },
		[".key-card-commit"] = { padding = { 10, 12 }, background = "accent/8", border = "all", border_color = "accent/30", radius = 10 },
	},
	example = {
		agents = { "claude", "codex" },
		env = {
			commit_signing = true,
			pending_commit = 1,
			vars = {
				{ id = 4, name = "AGENT_SSH_KEY", secret = false, shown = "/home/me/.local/state/simple/agent_ed25519.pub", scope = { kind = "agents", agents = { "claude" } }, ssh = { public = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample agents-of-me@laptop", hosts = { "deploy@web1", "db" }, waiting = { "root@staging.example.com" }, path = "/home/me/.local/state/simple/agent_ed25519.pub" } },
				{ id = 5, name = "AGENT_GPG_KEY", secret = false, shown = "7F3A91C25D0E48B6A1F42C9D6E07B3580D1A94EF", scope = { kind = "folder", folder = "~/code/project" }, gpg = { public = "-----BEGIN PGP PUBLIC KEY BLOCK-----", fingerprint = "7F3A91C25D0E48B6A1F42C9D6E07B3580D1A94EF", email = "me@example.com" } },
			},
		},
	},

	-- Nothing half done is kept across a launch.
	init = function(): State
		return { host = "" }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local env = props.env
		local draft = state.draft
		local pressed = if type(msg) == "table" then msg.msg else msg
		if pressed == "set-up" then
			clear(state, "new")
			state.request, state.adding = nil, nil
			state.draft = { name = "AGENT_GPG_KEY", email = "", scope = { kind = "folder", folder = "" } }
		elseif pressed == "cancel" then
			clear(state, nil)
			state.draft, state.request, state.adding, state.host = nil, nil, nil, ""
		elseif pressed == "make-ssh" then
			if state.request then
				return nil, nil
			end
			requests += 1
			clear(state, "no-ssh")
			state.request = { id = requests, kind = "make-ssh", at = "no-ssh" }
			return state, { { to = PROVIDER, msg = { make_ssh = true, request = requests } } }
		elseif pressed == "close-menu" then
			state.menu = nil
		elseif pressed == "acknowledge" and draft then
			draft.acknowledge = not draft.acknowledge
		elseif pressed == "save" then
			if not draft or state.request or draft.name == "" or needs_consent(draft, env) then
				return nil, nil
			end
			local save: any = { id = draft.id, name = draft.name, scope = draft.scope }
			if draft.id then
				save.name = if type(msg) == "table" and msg.value ~= nil then msg.value else draft.name
			else
				save.gpg, save.acknowledge = entered(msg, draft.email), draft.acknowledge
			end
			return state, send_save(state, save, "key")
		elseif pressed == "save-host" then
			local var = find(env, state.adding)
			local host = entered(msg, state.host)
			if not var or not var.ssh or state.request or host == "" then
				return nil, nil
			end
			local all = table.clone(var.ssh.hosts)
			for _, one in each_host(host) do
				table.insert(all, one)
			end
			return state, save_hosts(state, var, all, "add-host")
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.cancelled then
			-- The user's own Cancel is no error; what they typed stays.
			if not state.request or msg.request ~= state.request.id then
				return nil, nil
			end
			state.request = nil
		elseif msg.saved or (msg.error and msg.request) then
			local request = state.request
			if not request or msg.request ~= request.id then
				return nil, nil
			end
			state.request = nil
			if msg.error then
				state.at, state.problem, state.told = request.at, msg.error, nil
			elseif request.kind == "key" then
				state.draft = nil
			elseif request.kind == "make-ssh" then
				-- Next, the hosts it goes on.
				state.adding, state.host = msg.saved, ""
			elseif request.kind == "add-host" then
				state.adding, state.host = nil, ""
			end
		elseif msg.error then
			state.page_problem = msg.error
		elseif msg.review_commit then
			clear(state, nil)
			return state, { { to = PROVIDER, msg = { review_commit = msg.review_commit } } }
		elseif msg.copied then
			clear(state, msg.copied)
			state.told = "Revocation certificate copied. It is cleared from the clipboard after one minute."
		elseif msg.menu then
			state.menu = msg.menu
		elseif msg.edit then
			local var = find(env, msg.edit)
			if not var or state.request then
				return nil, nil
			end
			clear(state, var.id)
			state.adding, state.host = nil, ""
			state.draft = draft_of(var)
		elseif msg.delete then
			clear(state, msg.delete)
			if draft and draft.id == msg.delete then
				state.draft, state.request = nil, nil
			end
			return state, { { to = PROVIDER, msg = { delete = msg.delete } } }
		elseif msg.backup then
			clear(state, msg.backup)
			return state, { { to = PROVIDER, msg = { export_revocation = msg.backup } } }
		elseif msg.settle then
			clear(state, msg.id)
			return state, { { to = PROVIDER, msg = { host = { id = msg.id, name = msg.settle, keep = msg.keep } } } }
		elseif msg.add_host then
			clear(state, msg.add_host)
			state.adding, state.host, state.draft, state.request = msg.add_host, "", nil, nil
		elseif msg.remove_host then
			local var = find(env, msg.id)
			if not var or not var.ssh or state.request then
				return nil, nil
			end
			local left: { string } = {}
			for _, host in var.ssh.hosts do
				if host ~= msg.remove_host then
					table.insert(left, host)
				end
			end
			return state, save_hosts(state, var, left, "remove-host")
		elseif msg.field == "host" then
			state.host = msg.value or ""
		elseif draft and msg.scope then
			draft.scope = msg.scope
		elseif draft and msg.field == "folder" then
			draft.scope.folder = msg.value or ""
		elseif draft and msg.field == "name" then
			draft.name = msg.value or ""
		elseif draft and msg.field == "email" then
			draft.email = msg.value or ""
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State): any
		local env = props.env or {}
		local page: { [any]: any } = { gap = "normal" }
		if state.page_problem then
			table.insert(page, ui.text { state.page_problem, tone = "danger", size = "small", wrap = true })
		end
		if env.pending_commit then
			table.insert(page, signing_request(env.pending_commit))
		end
		if env.in_file then
			local notice = use "notice"
			table.insert(
				page,
				notice {
					id = "in-file",
					tone = "warning",
					title = "This development build can't use the Keychain",
					text = "Agents can't get an SSH key or a GPG signing key here. Use a released version of Simple, or build one with `just signed-app`.",
				}
			)
			return ui.column(page)
		end
		local trouble = env.unread or env.unsaved
		if trouble then
			table.insert(
				page,
				ui.row {
					gap = "small",
					align = "center",
					ui.text { if env.unread then `The saved keys can't be read: {env.unread}` else `Your last change is not saved: {env.unsaved}`, tone = "warning", size = "small", wrap = true },
					ui.button { "Try again", small = true, variant = "outline", to = PROVIDER, msg = { retry = true } },
				}
			)
		end
		-- While the saved ones can't be read there may be some: no card says
		-- there is none.
		local ssh, signing = env.unread ~= nil or props.hosts == false, env.unread ~= nil
		for _, var in env.vars or {} do
			if var.ssh then
				ssh = true
				table.insert(page, ssh_card(state, props, var))
			end
		end
		if not ssh then
			table.insert(page, no_ssh_card(state))
		end
		for _, var in env.vars or {} do
			if var.gpg then
				signing = true
				table.insert(page, signing_card(state, props, var))
			end
		end
		if not signing then
			table.insert(page, no_signing_card(state, props))
		end
		table.insert(
			page,
			ui.text {
				if env.open_keyring
					then "Simple never hands out the private keys, but on Linux any program you run, agents too, can read the unlocked keyring and copy them."
					else "Simple keeps the private keys in the Keychain and never hands them out.",
				size = "small",
				tone = "muted",
				wrap = true,
			}
		)
		return ui.column(page)
	end,
}
