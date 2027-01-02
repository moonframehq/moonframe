-- Signing in to one service, whichever way it takes: the browser, a code
-- entered on its site, a pasted token or API key, a name and password, or
-- another program's sign-in. It draws where the sign-in stands (`auth`,
-- published by the provider that keeps it) and sends that provider what
-- the user did, so the mod drawing it only says which service it is.
--
-- What is typed into a secret field stays in this module's memory: never in
-- its state, which Moonframe saves to disk, and gone once it is sent.

local avatar = use "avatar"
local loading = use "loading"

type Field = {
	id: string,
	label: string?,
	placeholder: string?,
	secret: boolean?,
	optional: boolean?,
}

type Method = {
	id: string?,
	-- "browser", "device", "token", "fields" or "cli".
	kind: string,
	label: string?,
	icon: string?,
	about: string?,
	help: { label: string, url: string }?,
	placeholder: string?,
	fields: { Field }?,
}

type Props = {
	id: string?,
	name: string,
	icon: string?,
	about: string?,
	auth: any,
	methods: { Method }?,
	to: string?,
	account: string?,
	binding: string?,
	done: any,
	dismiss: any,
}

type State = {
	-- The method whose form is open, when not the first.
	method: string?,
	values: { [string]: string },
	-- Which secret fields hold something; their text is in `secrets`.
	typed: { [string]: boolean },
	-- Part of the fields' ids: a new one empties them.
	form: number,
	-- Why the provider refused, for what its `auth.error` does not say.
	error: string?,
}

local secrets: { [string]: string } = {}

local ICONS = { browser = "globe", device = "key-round", token = "key-round", fields = "log-in", cli = "terminal" }

local function method_id(method: Method): string
	return method.id or method.kind
end

local function fields_of(method: Method): { Field }
	if method.kind == "token" then
		return { { id = "token", placeholder = method.placeholder or "Paste it here", secret = true } }
	elseif method.kind == "fields" then
		return method.fields or {}
	end
	return {}
end

local function has_form(method: Method): boolean
	return method.kind == "token" or method.kind == "fields"
end

local function find(props: Props, id: string?): Method?
	for _, method in props.methods or {} do
		if method_id(method) == id then
			return method
		end
	end
	return nil
end

-- The form drawn: the one picked, else the first method's, if it has one.
local function open_form(props: Props, state: State): Method?
	local method = find(props, state.method) or (props.methods or {})[1]
	return if method and has_form(method) then method else nil
end

local function filled(method: Method, state: State): boolean
	for _, field in fields_of(method) do
		local has = if field.secret then state.typed[field.id] == true else string.match(state.values[field.id] or "", "%S") ~= nil
		if not field.optional and not has then
			return false
		end
	end
	return true
end

-- Forgets every secret typed, on screen too.
local function clear(state: State)
	secrets = {}
	state.typed = {}
	state.form += 1
end

local function label_of(method: Method, name: string): string
	if method.label then
		return method.label
	elseif method.kind == "token" then
		return "Use an API key"
	elseif method.kind == "fields" then
		return "Use a password"
	elseif method.kind == "device" then
		return "Sign in with a code"
	end
	return `Sign in with {name}`
end

return component {
	title = "Sign-in",
	category = "Accounts",
	icon = "key-round",
	description = "Signing in to one service in any of the ways it takes (browser, device code, API key, name and password, a CLI's sign-in): the form, the wait, what went wrong, then who is signed in and Sign out.",
	when = "Connecting an account: a mail server, a model provider, a forge. Put it in a `dialog`, a settings page, or under an `account-row`. The provider at `to` keeps the sign-in and publishes `auth`; the mod drawing this must be one it takes sign-ins from. For GitHub and GitLab use `forge-sign-in`.",
	props = {
		["id"] = "the instance's id, one per service; default \"sign-in\"",
		["name"] = "the service, as the user knows it",
		["icon"] = "icon name shown while signed out and once signed in without a picture",
		["about"] = "what signing in is for, in a sentence",
		["auth"] = "where it stands: { status = checking | signed_out | pending | verifying | signed_in | expired, login?, detail?, picture?, error?, code?, url?, complete_url?, manual?, paste?, fixed? }; nil reads as checking. While pending, `manual` says the page is the user's to open, and `paste` that it may give a code to paste here. `detail` says how it is signed in, `fixed` that it can't sign out here",
		["methods"] = "the ways in, the best first: { kind = browser | device | token | fields | cli, id?, label?, icon?, about?, help = { label, url }?, placeholder?, fields = { { id, label, placeholder?, secret?, optional? } }? }",
		["to"] = "the provider that signs in (`provider:<name>`); without it the drawing mod hears the messages, with `account = id`",
		["binding"] = "an optional opaque identifier for the credential destination, echoed to the provider",
		["account"] = "which service this is, for a provider that signs in to several: goes with each message to `to`",
		["done"] = "sent to the drawing mod, with `login`, once signed in",
		["dismiss"] = "sent to the drawing mod by a \"Not now\" button; without it there is none",
	},
	styles = {
		[".sign-in"] = { gap = 14 },
		[".sign-in-code"] = { size = "headline", weight = "semibold", font = "mono" },
		[".sign-in-muted"] = { color = "muted-foreground", size = "small" },
		[".sign-in-label"] = { size = "small", weight = "medium" },
		[".sign-in-error"] = { color = "danger", size = "small" },
		[".sign-in-link"] = { color = "accent", size = "small" },
	},
	example = {
		id = "example",
		name = "Fastmail",
		icon = "mail",
		about = "Lets this app read and send your mail.",
		auth = { status = "signed_out" },
		methods = {
			{ kind = "browser" },
			{ kind = "token", help = { label = "Get a token", url = "https://app.fastmail.com/settings/security/tokens" } },
		},
	},
	usage = [[local sign_in = use "sign-in"

sign_in {
	id = "fastmail",
	name = "Fastmail",
	icon = "mail",
	about = "Lets this app read and send your mail.",
	auth = app.mail and app.mail.auth,
	to = "provider:mail",
	done = "signed-in",
	methods = {
		{ kind = "browser" },
		{ kind = "token", help = { label = "Get a token", url = "https://app.fastmail.com/settings/security/tokens" } },
	},
}

-- What the provider hears, answering each with { reply, action, ok, login | message | error }:
--   { sign_in = true, method = "browser" }                      a browser or device sign-in
--   { token = "..." }                                           a pasted token or key
--   { sign_in = true, method = "fields", fields = { ... } }     a form
--   { code = "..." }                                            the code its page gave, with `auth.paste`
--   { use_cli = true }   { cancel = true }   { sign_out = true }]],

	init = function(previous: State?)
		-- What was typed as a secret did not outlive the last run.
		local state: State = previous or { values = {}, typed = {}, form = 0 }
		state.error = nil
		clear(state)
		return state
	end,

	update = function(state: State, msg: any, props: Props)
		if type(msg) ~= "table" then
			return nil
		end
		local function tell(what: any): (State, { any })
			if props.to then
				what.account = props.account
				what.binding = props.binding
				return state, { { to = props.to, msg = what } }
			end
			what.account = props.id or "sign-in"
			return state, { { to = "parent", msg = what } }
		end
		if msg.field then
			local value = tostring(msg.value or "")
			if msg.secret then
				secrets[msg.field] = value
				state.typed[msg.field] = string.match(value, "%S") ~= nil
			else
				state.values[msg.field] = value
			end
			return state
		elseif msg.open then
			state.method = msg.open
			state.error = nil
			clear(state)
			return state
		elseif msg.back then
			state.method = nil
			state.error = nil
			clear(state)
			return state
		elseif msg.send then
			local method = open_form(props, state)
			if method == nil or not filled(method, state) then
				return nil
			end
			local values: { [string]: string } = {}
			for _, field in fields_of(method) do
				values[field.id] = if field.secret then secrets[field.id] or "" else state.values[field.id] or ""
			end
			state.error = nil
			clear(state)
			if method.kind == "token" then
				return tell({ token = values.token })
			end
			return tell({ sign_in = true, method = method_id(method), fields = values })
		elseif msg.paste then
			local code = secrets.code or ""
			state.error = nil
			clear(state)
			if not string.match(code, "%S") then
				return state
			end
			return tell({ code = code })
		elseif msg.start then
			local method = find(props, msg.start)
			state.error = nil
			if method == nil then
				return nil
			elseif method.kind == "cli" then
				return tell({ use_cli = true })
			end
			return tell({ sign_in = true, method = method_id(method) })
		elseif msg.stop then
			state.error = nil
			clear(state)
			return tell({ cancel = true })
		elseif msg.leave then
			state.error = nil
			return tell({ sign_out = true })
		elseif msg.reply ~= nil then
			-- (Cancelling answers the sign-in it ended as failed, then itself
			-- as done, which clears that.)
			if not msg.ok then
				state.error = msg.error
				return state
			end
			state.error = nil
			if msg.pending or msg.action == "sign_out" or msg.action == "cancel" then
				return state
			end
			state.method = nil
			state.values = {}
			clear(state)
			if props.done ~= nil then
				local told = if type(props.done) == "table" then table.clone(props.done) else { msg = props.done }
				told.login = msg.login
				return state, { { to = "parent", msg = told } }
			end
			return state
		end
		return nil
	end,

	build = function(props: Props, kept: any)
		local state: State = kept
		local auth = props.auth or { status = "checking" }
		local status = auth.status
		local name = props.name
		local problem = auth.error or state.error
		local error_text = problem and ui.text { problem, class = "sign-in-error", wrap = true }

		if status == "checking" or status == "verifying" then
			return ui.column { class = "sign-in", loading { text = if status == "verifying" then `Signing in to {name}…` else "Checking the sign-in…" } }
		end

		if status == "signed_in" then
			return ui.column {
				class = "sign-in",
				ui.row {
					gap = "normal",
					align = "center",
					if auth.picture or not props.icon
						then avatar { name = auth.login or name, src = auth.picture, size = "large", shape = "circle" }
						else ui.icon { name = props.icon :: any, size = "title" },
					ui.column {
						grow = true,
						gap = "none",
						ui.text { if auth.login then `Signed in as {auth.login}` else `Signed in to {name}`, weight = "medium", truncate = true },
						auth.detail and ui.text { auth.detail, class = "sign-in-muted", wrap = true },
					},
					ui.button { "Sign out", variant = "outline", small = true, disabled = auth.fixed == true, msg = { leave = true } },
				},
				error_text,
			}
		end

		if status == "pending" then
			local page = auth.complete_url or auth.url
			return ui.column {
				class = "sign-in",
				if auth.code
					then ui.column {
						gap = "small",
						ui.text { `Enter this code on {auth.host or name}:`, wrap = true },
						ui.row {
							gap = "normal",
							align = "center",
							ui.text { auth.code, class = "sign-in-code" },
							ui.button { "Copy", icon = "copy", variant = "ghost", small = true, copy = auth.code },
						},
					}
					else ui.text {
						if auth.manual then `Open the page, sign in to {name}, then come back here.` else `Finish signing in to {name} in your browser, then come back here.`,
						wrap = true,
					},
				auth.paste and ui.column {
					gap = "small",
					ui.text {
						if auth.callback then "Paste the full callback URL from your browser’s address bar, even if the page can’t load."
						else "If the page gives you a code, paste it here:",
						class = "sign-in-label", wrap = true,
					},
					ui.row {
						gap = "small",
						align = "center",
						ui.input {
							id = `code-{state.form}`,
							value = "",
							placeholder = if auth.callback then "Callback URL" else "Code",
							secret = true,
							grow = true,
							change = { field = "code", secret = true },
							submit = { paste = true },
						},
						ui.button { "Continue", disabled = not state.typed.code, msg = { paste = true } },
					},
				},
				loading { text = "Waiting for you to approve it…" },
				error_text,
				ui.row {
					align = "center",
					ui.button { "Cancel", variant = "ghost", msg = { stop = true } },
					ui.spacer(),
					page and ui.button {
						if auth.code then `Open {auth.host or name}` elseif auth.manual then "Open the page" else "Open the page again",
						icon = "external-link",
						variant = if auth.code or auth.manual then "primary" else "outline",
						to = "app:open",
						msg = page,
					},
				},
			}
		end

		local form = open_form(props, state)
		local rows: { any } = {}
		if status == "expired" then
			table.insert(rows, ui.text { `Your sign-in to {name} ran out. Sign in again to go on.`, wrap = true })
		elseif props.about then
			table.insert(rows, ui.text { props.about, wrap = true })
		end

		if form then
			if form.about then
				table.insert(rows, ui.text { form.about, class = "sign-in-muted", wrap = true })
			end
			local ready = filled(form, state)
			for index, field in fields_of(form) do
				table.insert(rows, ui.column {
					gap = "small",
					field.label and ui.text { field.label, class = "sign-in-label" },
					ui.input {
						id = `{method_id(form)}-{field.id}-{state.form}`,
						value = if field.secret then "" else state.values[field.id] or "",
						placeholder = field.placeholder,
						secret = field.secret == true,
						focus = index == 1 and state.method ~= nil,
						change = { field = field.id, secret = field.secret == true },
						submit = { send = true },
					},
				})
			end
			table.insert(rows, ui.row {
				gap = "small",
				align = "center",
				form.help and ui.button { form.help.label, icon = "external-link", variant = "ghost", small = true, to = "app:open", msg = form.help.url },
				ui.spacer(),
				state.method and ui.button { "Back", variant = "ghost", msg = { back = true } },
				not state.method and props.dismiss ~= nil and ui.button { "Not now", variant = "ghost", to = "parent", msg = props.dismiss },
				ui.button { "Sign in", variant = "primary", disabled = not ready, msg = { send = true } },
			})
		end
		if not state.method then
			-- The other ways in; the first is the one to take.
			for index, method in props.methods or {} do
				if method ~= form then
					local id = method_id(method)
					table.insert(rows, ui.column {
						gap = "small",
						ui.button {
							label_of(method, name),
							icon = (method.icon or ICONS[method.kind]) :: any,
							variant = if index == 1 then "primary" else "outline",
							msg = if has_form(method) then { open = id } else { start = id },
						},
						method.about and not has_form(method) and ui.text { method.about, class = "sign-in-muted", wrap = true },
					})
				end
			end
			if not form and props.dismiss ~= nil then
				table.insert(rows, ui.row { ui.spacer(), ui.button { "Not now", variant = "ghost", to = "parent", msg = props.dismiss } })
			end
		end
		table.insert(rows, error_text)
		return ui.column { class = "sign-in", table.unpack(rows) }
	end,
}
