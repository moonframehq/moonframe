-- The helper owns the catalog, validation, credentials and model choices.
-- Keep the snapshot, draft and short-lived login challenge in this instance
-- only. Moonframe persists component state, including across app restarts.
local snapshot: any = nil
local draft: any = nil
local login: any = nil
local tuning: any = nil
local remote: any = nil
local hosts: any = {}
local scope = ""
local MAX_FALLBACKS = 8 -- sheprd_chat_protocol::providers::MAX_FALLBACKS

local function send(request: any): { any }
	request.remote = remote
	return { { to = "provider:chat", msg = { models = request } } }
end

local function ask(state: any, request: any): { any }
	local ticket = string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
	request.ticket = ticket
	if request.authorize then
		remote.token = ticket
	end
	if request.op ~= "snapshot" then
		request.revision = snapshot.revision
	end
	state.ticket, state.busy = ticket, request.op
	state.localAction = request.action and request.action.kind
	state.searchBackend = if state.localAction == "search" then request.action.backend else nil
	state.confirm, state.problem, state.progress, state.notice = nil, nil, nil, nil
	return send(request)
end

local function cancel(state: any): { any }
	local ticket = state.ticket
	state.ticket, state.busy, state.progress = nil, nil, nil
	login = nil
	return if ticket then send { op = "cancel", ticket = ticket } else {}
end

local function close(state: any): { any }
	local messages = if remote then send { op = "close", ticket = remote.token } else cancel(state)
	remote, snapshot, draft, login, tuning, scope, hosts = nil, nil, nil, nil, nil, "", {}
	return messages
end

local function switch(state: any, host: any?): (any, { any })
	local messages = close(state)
	if host then
		remote = { id = host.id, target = host.target }
	end
	local fresh: any = { filter = "", form = state.form + 1, limit = 16 }
	for _, item in ask(fresh, { op = "snapshot", authorize = if host then true else nil }) do
		table.insert(messages, item)
	end
	return fresh, messages
end

local function find(list: any, key: string, value: string?): any
	for _, item in list do
		if item[key] == value then
			return item
		end
	end
	return nil
end

local function edit(state: any, kind: string, provider: any?)
	local preset = find(snapshot.catalog, "kind", kind)
	if not preset or not preset.available then
		state.problem = "This provider is unavailable in this build."
		return
	end
	draft = {
		id = provider and provider.id, kind = kind, auth = preset.auth, name = preset.name,
		oauth = preset.supports_oauth, preset = preset.endpoint,
		alias = if provider then provider.alias else preset.name,
		endpoint = if provider then provider.endpoint else preset.endpoint,
		kept = provider and provider.has_key and provider.endpoint,
		key = "", manual = if provider then table.concat(provider.manual or {}, ", ") else "",
	}
	state.form += 1
	state.menu, state.problem, state.notice = nil, nil, nil
end

local function submit(state: any, op: string): { any }?
	local models: { string } = {}
	for word in string.gmatch(draft.manual, "[^,%s]+") do
		table.insert(models, word)
	end
	local alias, endpoint = draft.alias, draft.endpoint
	if not string.match(alias, "%S") or not string.match(endpoint, "^https?://[^/]+") or string.find(endpoint, "[@?#%s]") then
		state.problem = "Enter a name and an HTTP or HTTPS base URL without credentials, a query or a fragment."
		return nil
	end
	local signing = op == "oauth" or op == "oauth_manual"
	if signing and endpoint ~= draft.preset then
		state.problem = "Sign-in requires the original provider endpoint."
		return nil
	end
	local key = if not signing and string.match(draft.key, "%S") then draft.key else nil
	if not signing and draft.auth == "api-key" and not key and draft.kept ~= endpoint then
		state.problem = "Enter an API key for this endpoint."
		return nil
	end
	local request = {
		id = draft.id, kind = draft.kind, alias = alias, endpoint = endpoint,
		key = key, models = if #models > 0 then models else nil,
	}
	if op ~= "test" then
		draft.key = ""
		state.form += 1
	end
	return ask(state, { op = op, draft = request })
end

local function answer(state: any, msg: any): { any }?
	if not state.ticket or msg.ticket ~= state.ticket then
		return nil
	elseif msg.event == "progress" then
		state.progress = msg.message
		return nil
	elseif msg.event == "login" then
		login = msg
		state.progress = "Waiting for sign-in"
		return nil
	end
	local op = state.busy
	state.ticket, state.busy, state.progress = nil, nil, nil
	login = nil
	if msg.event == "error" then
		state.problem = msg.message
		if remote and (msg.code == "scope" or not snapshot) then
			state.menu, state.confirm, state.detail, state.accounts = nil, nil, nil, nil
			return close(state)
		end
		return nil
	elseif op == "test" then
		local preview = msg.snapshot.providers
		local provider = find(preview, "id", draft.id) or preview[#preview]
		local count = if provider then #provider.models else 0
		state.notice = `Found {count} model IDs. Save to use this provider. Model access is still untested.`
		return nil
	end
	if state.localModels then
		if state.searchBackend and msg.snapshot["local"] then
			msg.snapshot["local"].resultsFor = state.searchBackend
		end
		if op == "select" then
			msg.snapshot["local"] = snapshot["local"]
		end
		if not msg.snapshot.supports_local or not msg.snapshot["local"] then
			state.localModels = nil
			state.problem = "Local models are unavailable with this helper."
		end
	end
	snapshot, tuning, scope = msg.snapshot, nil, msg.ticket
	if op == "snapshot" then
		hosts = if remote then {} else msg.hosts or {}
	end
	if op == "select" then
		state.notice = "Default saved for new Lumen chats. Existing drafts keep their model."
	elseif op == "detect" or op == "refresh" or op == "sign_out" or op == "enable" or op == "remove" or op == "model" then
		state.notice = if op == "sign_out" then "Signed out. Choose an available model for your next message."
			else "Model list updated. Existing chats keep their selection."
	elseif op == "auxiliary" then
		state.notice = "Auxiliary model preference saved."
	elseif op == "tune" then
		state.notice = "Settings saved for new chats."
	elseif op == "import" or op == "save" or op == "oauth" or op == "oauth_manual" then
		state.notice = if not snapshot.default_choice then "Provider saved. Choose an enabled model to start chatting."
			elseif remote then `Connected. Select {remote.target} in a new chat and choose Lumen.`
			else "Connected. Choose Lumen in a new chat to use your model."
		state.filter = ""
	end
	draft = nil
	return nil
end

local function responses(): boolean
	return tuning.kind == "custom" and tuning.values.wire_api == "responses"
end

local function destinations(snapshot_value: any): any
	local by_choice: any = {}
	for _, provider in snapshot_value.providers do
		if provider.kind ~= "local-llm" and provider.enabled and provider.ready then
			for _, model in provider.models do
				if model.enabled and (model.status == "untested" or model.status == "supported") then
					by_choice[model.choice] = { provider = provider, model = model }
				end
			end
		end
	end
	return by_choice
end

local function edit_routes(state: any, msg: any)
	local choices = tuning.fallbacks
	if msg.route then
		local choice = msg.route
		if #choices < MAX_FALLBACKS and tuning.targets[choice] and choice ~= tuning.choice and not table.find(choices, choice) then
			table.insert(choices, choice)
		end
	elseif msg.drop then
		local index = table.find(choices, msg.drop)
		if index then
			table.remove(choices, index)
		end
	elseif msg.move then
		local index = table.find(choices, msg.move)
		if index then
			local to = index + (if msg.earlier then -1 else 1)
			if to >= 1 and to <= #choices then
				choices[index], choices[to] = choices[to], choices[index]
			end
		end
	end
	state.menu = nil
end

local function tune(state: any, msg: any): { any }?
	if tuning.review then
		if msg == "approve-routes" then
			local request = tuning.review
			tuning.review = nil
			request.confirmed = true
			return ask(state, request)
		elseif msg == "back" then
			tuning.review = nil
		end
		return nil
	elseif msg == "back" then
		tuning, state.menu = nil, nil
	elseif msg == "dismiss" then
		state.menu = nil
	elseif msg == "apply" then
		local values = table.clone(tuning.values)
		if tuning.context ~= "" then
			local n = tonumber(tuning.context)
			if not n or n % 1 ~= 0 or n < 1 or n > 10000000 then
				state.problem = "Enter a whole number of tokens between 1 and 10,000,000."
				return nil
			end
			values.context_window = n
		else
			values.context_window = nil
		end
		local request = { op = "tune", choice = tuning.choice, tuning = values }
		if #tuning.fallbacks > 0 then
			for _, choice in tuning.fallbacks do
				if not tuning.targets[choice] or not tuning.targets[tuning.choice] then
					state.problem = "A destination is unavailable. Remove it or reload the provider list."
					return nil
				end
			end
			values.fallbacks = table.clone(tuning.fallbacks)
			tuning.review = request
			state.menu = nil
			return nil
		end
		values.fallbacks = nil
		return ask(state, request)
	elseif type(msg) == "table" then
		if snapshot.supports_routing and (msg.route or msg.move or msg.drop) then
			edit_routes(state, msg)
		elseif msg.field == "context" then
			tuning.context = msg.value or ""
		elseif msg.toggle then
			if (msg.toggle == "stream_transport" or msg.toggle == "route") and not snapshot.supports_routing then
				return nil
			end
			state.menu = if state.menu == msg.toggle then nil else msg.toggle
		elseif state.menu and state.menu ~= "route" and msg.pick then
			local value: any = if msg.pick == "default" then nil else msg.pick
			if state.menu == "strict_tools" and value then
				value = value == "on"
			end
			if state.menu == "stream_transport" and value and value ~= "sse" and not responses() then
				state.problem = "WebSocket requires a Responses endpoint."
				return nil
			end
			tuning.values[state.menu] = value
			if not responses() and tuning.values.stream_transport ~= "sse" then
				tuning.values.stream_transport = nil
			end
			state.menu = nil
		end
	end
	return nil
end

local function accounts(state: any, msg: any): (any, { any }?)
	if msg == "back" then
		state.accounts = nil
		return state, nil
	elseif type(msg) ~= "table" or not msg.approved or msg.scope ~= scope then
		return nil, nil
	end
	local request = table.clone(msg.approved)
	if state.accounts == "computers" and request.op == "connect" and not remote then
		local host = hosts[request.index]
		if host then
			return switch(state, host)
		end
	elseif state.accounts == "imports" and request.op == "import" and not remote then
		for _, source in snapshot.imports or {} do
			if source.kind == request.kind and source.source == request.source and source.audience == request.audience then
				request.confirmed, request.consent = true, true
				state.accounts = nil
				return state, ask(state, request)
			end
		end
	elseif state.accounts == "auxiliary" and request.op == "auxiliary" and snapshot.auxiliary then
		request.confirmed, request.consent = true, request.choice ~= nil
		return state, ask(state, request)
	end
	return nil, nil
end

local function update(state: any, msg: any): (any, { any }?)
	if type(msg) == "table" and msg.event then
		return state, answer(state, msg)
	elseif msg == "this-computer" and remote then
		return switch(state, nil)
	elseif msg == "computers" and not remote and #hosts > 0 then
		local messages = cancel(state)
		if draft then
			draft.key = ""
			state.form += 1
		end
		state.accounts, state.problem, state.notice, state.menu = "computers", nil, nil, nil
		return state, messages
	elseif state.busy then
		if state.busy == "oauth_manual" and login and type(msg) == "table" and msg.code and msg.account == state.ticket then
			if #msg.code > 65536 then
				state.problem = "The callback URL is too long."
				return state, nil
			end
			login = nil
			state.progress, state.problem = "Completing sign-in…", nil
			return state, send { op = "callback", ticket = state.ticket, input = msg.code }
		elseif msg == "cancel" or (login and type(msg) == "table" and msg.cancel and msg.account == state.ticket) then
			if remote and not snapshot then
				return switch(state, nil)
			end
			local signing = login ~= nil
			local sends = cancel(state)
			if state.localModels then
				if state.localAction == "status" then
					state.localModels = nil
				else
					for _, refresh in ask(state, { op = "local", action = { kind = "status" } }) do
						table.insert(sends, refresh)
					end
				end
				state.notice = "Cancelled."
				return state, sends
			end
			if draft then
				draft.key = ""
				state.form += 1
			end
			state.problem = nil
			state.notice = if signing then "Sign-in cancelled." else "Cancelled. Reload to check for changes."
			return state, sends
		end
		return nil, nil
	elseif msg == "reload" then
		draft = nil
		return state, ask(state, { op = "snapshot" })
	elseif not snapshot then
		return nil, nil
	end
	state.problem, state.notice = nil, nil
	if state.accounts then
		return accounts(state, msg)
	elseif msg == "imports" and not remote and snapshot.imports and #snapshot.imports > 0 then
		state.accounts = "imports"
	elseif msg == "auxiliary" and snapshot.auxiliary then
		state.accounts = "auxiliary"
	elseif state.localModels then
		if msg == "back" then
			state.localModels = nil
			snapshot["local"] = nil
		elseif type(msg) == "table" and msg.localAction then
			if snapshot["local"] then snapshot["local"].resultsFor = nil end
			return state, ask(state, { op = "local", action = msg.localAction })
		elseif type(msg) == "table" and msg.localChoice then
			return state, ask(state, { op = "select", choice = msg.localChoice })
		end
		return state, nil
	elseif msg == "local-models" and snapshot.supports_local then
		state.localModels = true
		return state, ask(state, { op = "local", action = { kind = "status" } })
	elseif tuning then
		return state, tune(state, msg)
	elseif msg == "back" then
		draft, state.menu, state.confirm, state.detail = nil, nil, nil, nil
	elseif state.confirm then
		if msg == "confirm" then
			return state, ask(state, state.confirm)
		end
	elseif msg == "add" then
		edit(state, "custom")
	elseif msg == "menu" then
		state.menu = not state.menu
	elseif msg == "dismiss" then
		state.menu = nil
	elseif draft and (msg == "save" or msg == "test" or msg == "oauth" or msg == "oauth_manual") then
		return state, submit(state, msg)
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif msg.kind then
		edit(state, msg.kind)
	elseif msg.edit then
		local provider = find(snapshot.providers, "id", msg.edit)
		if provider then
			edit(state, provider.kind, provider)
		end
	elseif msg.field == "filter" then
		state.filter, state.limit = msg.value or "", 16
	elseif draft and msg.field then
		if msg.field == "endpoint" and msg.value ~= draft.endpoint then
			-- A key typed for one origin must never follow an edit to another.
			draft.key = ""
			state.form += 1
		end
		draft[msg.field] = msg.value or ""
	elseif msg.detail then
		state.detail = if state.detail == msg.detail then nil else msg.detail
		state.menu = nil
	elseif msg.more then
		state.limit += 16
	elseif msg.effort or msg.tune then
		for _, provider in snapshot.providers do
			local model = find(provider.models, "choice", state.detail)
			if model then
				state.menu = nil
				if msg.tune then
					local values: any = table.clone(model.tuning or {})
					local targets = if snapshot.supports_routing then destinations(snapshot) else {}
					local available = 0
					for choice in targets do
						if choice ~= model.choice then
							available += 1
						end
					end
					tuning = {
						kind = provider.kind, choice = model.choice, name = model.id, values = values,
						context = if values.context_window then tostring(values.context_window) else "",
						advertised = model.advertised_context, endpoint = provider.endpoint,
						fallbacks = table.clone(values.fallbacks or {}), targets = targets, available = available,
					}
					return state, nil
				end
				return state, ask(state, {
					op = "model", choice = model.choice, enabled = model.enabled, favorite = model.favorite,
					reasoning = if msg.effort == "default" then nil else msg.effort,
				})
			end
		end
	elseif msg.op == "detect" or msg.op == "remove" or msg.op == "sign_out" then
		local request = table.clone(msg)
		if msg.op == "detect" then
			request.billable = true
		end
		state.confirm = request
	elseif msg.op == "enable" or msg.op == "refresh" or msg.op == "model" or msg.op == "select" then
		return state, ask(state, table.clone(msg))
	end
	return state, nil
end

local function small(text: string): Element
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function editor(state: any): Element
	local dropdown = use "dropdown"
	local options = {}
	for _, preset in snapshot.catalog do
		if preset.kind == "local-llm" then
			continue
		end
		local can_sign_in = not remote or preset.kind == "openai-codex" or preset.kind == "github-copilot" or preset.kind == "kimi-code"
		table.insert(options, { id = preset.kind, label = preset.name, disabled = not preset.available or (preset.auth == "oauth" and not can_sign_in) })
	end
	local oauth = draft.auth == "oauth"
	local automatic = not remote or draft.kind == "github-copilot" or draft.kind == "kimi-code"
	local kept = draft.kept == draft.endpoint
	return ui.column {
		class = "model-card", shrink = false,
		ui.row {
			align = "center", gap = "small",
			ui.text { if draft.id then "Edit provider" else "Add provider", weight = "semibold" },
			ui.spacer(),
			if draft.id then small(draft.name) else dropdown {
				selected = draft.kind, options = options, event = "kind", align = "end",
				open = state.menu, toggle = "menu", dismiss = "dismiss", width = 244, max_height = 280,
			},
		},
		small("Name shown in the model picker"),
		ui.input { id = "provider-name", value = draft.alias, change = { field = "alias" } },
		small("Endpoint"),
		if oauth then ui.text { draft.endpoint, wrap = true } else ui.input {
			id = "provider-url", value = draft.endpoint, placeholder = "http://127.0.0.1:8000/v1",
			change = { field = "endpoint" },
		},
		not oauth and draft.auth ~= "local" and small(if draft.key ~= "" then "API key entered for this endpoint" elseif kept then "API key · Leave blank to keep the saved key" elseif draft.auth == "optional_key" then "API key · Optional" else "API key"),
		not oauth and draft.auth ~= "local" and ui.input {
			id = `provider-key-{state.form}`, value = "", placeholder = "Paste a key for this endpoint", secret = true, change = { field = "key" },
		},
		small("Additional model IDs · Optional, separated by commas"),
		ui.input { id = "provider-models", value = draft.manual, placeholder = "model-a, model-b", change = { field = "manual" } },
		remote and small(`Credentials entered here go to {remote.target} · Simple profile and the selected provider.`),
		small("Saving checks the model list first. Use Detect after saving to test individual models."),
		ui.row {
			gap = "small", align = "center",
			ui.button { "Back", variant = "ghost", msg = "back" },
			ui.spacer(),
			draft.kind == "openai-codex" and ui.button { "Sign in with paste-back", variant = "outline", msg = "oauth_manual" },
			not oauth and automatic and draft.oauth and draft.endpoint == draft.preset and ui.button { "Sign in", variant = "outline", msg = "oauth" },
			not oauth and ui.button { "Test connection", variant = "outline", msg = "test" },
			oauth and kept and ui.button { "Save", variant = "outline", msg = "save" },
			(not oauth or automatic) and ui.button { if oauth then "Sign in" else "Save", variant = "primary", msg = if oauth then "oauth" else "save" },
		},
	}
end

local function route_list(state: any): Element
	local rows: { Element } = {}
	local choices = tuning.fallbacks
	for index, choice in choices do
		local target = tuning.targets[choice]
		local name = if target then `{target.provider.alias} · {target.model.id}` else "Unavailable destination"
		table.insert(rows, ui.column {
			key = choice, gap = "small", shrink = false,
			ui.text { `{index}. {name}`, weight = "medium", wrap = true },
			target and ui.text { target.provider.endpoint, wrap = true, size = "small" },
			not tuning.review and ui.row {
				gap = "small",
				ui.button { "Earlier", small = true, variant = "outline", disabled = index == 1, msg = { move = choice, earlier = true } },
				ui.button { "Later", small = true, variant = "outline", disabled = index == #choices, msg = { move = choice } },
				ui.button { "Remove", small = true, variant = "ghost", msg = { drop = choice } },
			},
		})
	end
	if tuning.review then
		return ui.column { gap = "normal", table.unpack(rows) }
	end
	local options = {}
	-- A provider can advertise hundreds of models. Only build menu rows
	-- while the menu is visible.
	if state.menu == "route" then
		for _, provider in snapshot.providers do
			for _, model in provider.models do
				if tuning.targets[model.choice] and model.choice ~= tuning.choice and not table.find(choices, model.choice) then
					table.insert(options, { id = model.choice, label = `{model.id} · {provider.alias}`, detail = provider.endpoint })
				end
			end
		end
	end
	local dropdown = use "dropdown"
	if #choices >= MAX_FALLBACKS then
		table.insert(rows, small(`{MAX_FALLBACKS} fallback models selected.`))
	elseif tuning.available <= #choices then
		table.insert(rows, small("No other enabled models available."))
	else
		table.insert(rows, dropdown {
			placeholder = "Add a fallback", event = "route", options = options,
			open = state.menu == "route", toggle = { toggle = "route" }, dismiss = "dismiss", width = 340, max_height = 240,
		})
	end
	return ui.column {
		gap = "normal", shrink = false,
		ui.text { "Fallback models", weight = "medium" },
		small(if #choices > 0 then "Review these destinations in order before saving." else "Off. Optionally try another model if a request fails before any reply or tool action."),
		table.unpack(rows),
	}
end

local function review_routes(state: any): Element
	return ui.column {
		class = "model-card", shrink = false,
		ui.text { "Allow these fallback destinations?", weight = "semibold", wrap = true },
		small("Primary model"),
		ui.text { tuning.name, wrap = true }, small(tuning.endpoint),
		ui.text {
			"New chats with this model may send the conversation, files and tool data to the destinations below, in order. Each provider may retain that data and charge for requests.",
			wrap = true,
		},
		route_list(state),
		small("The chat will ask before first use and when the destinations change."),
		ui.row {
			ui.button { "Back", variant = "ghost", msg = "back" }, ui.spacer(),
			ui.button { "Allow these fallbacks", variant = "primary", msg = "approve-routes" },
		},
	}
end

local function advanced(state: any): Element
	local dropdown = use "dropdown"
	local function setting(label: string, field: string, choices: { { string } }): Element
		local options = { { id = "default", label = "Provider default" } }
		for _, item in choices do
			table.insert(options, { id = item[1], label = item[2] })
		end
		local selected = tuning.values[field]
		if type(selected) == "boolean" then
			selected = if selected then "on" else "off"
		end
		return ui.row {
			align = "center", gap = "normal", ui.text { label }, ui.spacer(),
			dropdown {
				options = options, selected = selected or "default", align = "end",
				open = state.menu == field, toggle = { toggle = field }, dismiss = "dismiss",
			},
		}
	end
	if tuning.review then
		return review_routes(state)
	end
	local transports = { { "sse", "Server-sent events" } }
	if responses() then
		table.insert(transports, { "websocket", "WebSocket" })
		table.insert(transports, { "auto", "Automatic" })
	end
	local context = if tuning.advertised then `Advertised · {tuning.advertised}` else "Provider default"
	return ui.column {
		class = "model-card", shrink = false,
		ui.text { tuning.name, weight = "semibold", wrap = true },
		small(tuning.endpoint),
		tuning.kind == "custom" and setting("Protocol", "wire_api", { { "chat-completions", "Chat Completions" }, { "responses", "Responses" } }),
		snapshot.supports_routing and setting("Streaming transport", "stream_transport", transports),
		setting("Tool calls", "tool_mode", { { "auto", "Automatic" }, { "native", "Native" }, { "text", "Text" }, { "off", "Off" } }),
		setting("Strict tool schemas", "strict_tools", { { "on", "On" }, { "off", "Off" } }),
		setting("Prompt cache", "cache_retention", { { "none", "Off" }, { "short", "Short" }, { "long", "Long" } }),
		tuning.kind ~= "github-copilot" and ui.row {
			align = "center", gap = "normal", ui.text { "Context window in tokens" },
			ui.input { id = "model-context", value = tuning.context, placeholder = context, grow = true, change = { field = "context" } },
		},
		snapshot.supports_routing and (if tuning.targets[tuning.choice] or #tuning.fallbacks > 0 then route_list(state)
			else small("Fallbacks require an enabled, available primary model.")),
		ui.row {
			ui.button { "Back", variant = "ghost", msg = "back" }, ui.spacer(),
			ui.button { if #tuning.fallbacks > 0 then "Review fallbacks" else "Apply settings", variant = "primary", msg = "apply" },
		},
	}
end

local function model_row(state: any, provider: any, model: any): Element
	local dropdown = use "dropdown"
	local current = model.choice == snapshot.default_choice
	local active = model.enabled and model.status ~= "unsupported" and provider.ready and provider.enabled
	local detail = model.choice == state.detail
	local routes = model.tuning and model.tuning.fallbacks
	local function change(enabled: boolean, favorite: boolean): any
		return { op = "model", choice = model.choice, enabled = enabled, favorite = favorite, reasoning = model.reasoning }
	end
	return ui.column {
		key = model.choice, shrink = false, gap = "small",
		ui.row {
			align = "center", gap = "small",
			ui.column {
				grow = true, gap = "none",
				ui.text { model.id, weight = "medium", truncate = true, tooltip = model.id },
				model.reason and small(model.reason),
				routes and #routes > 0 and small(if #routes == 1 then "1 fallback destination" else `{#routes} fallback destinations`),
				small((if model.favorite then "Favorite · " else "") .. (if model.enabled then model.status else "Disabled")),
			},
			if current then small("Default") elseif active then ui.button {
				"Use by default", small = true, variant = "outline", msg = { op = "select", choice = model.choice },
			} else nil,
			ui.button { if detail then "Less" else "More", small = true, variant = "ghost", msg = { detail = model.choice } },
		},
		detail and ui.row {
			gap = "small", align = "center",
			ui.button { if model.enabled then "Disable" else "Enable", small = true, variant = "outline", msg = change(not model.enabled, model.favorite) },
			ui.button { if model.favorite then "Unfavorite" else "Favorite", small = true, variant = "outline", msg = change(model.enabled, not model.favorite) },
			ui.button { "Test model", small = true, variant = "outline", disabled = not provider.ready or not provider.enabled, msg = { op = "detect", id = provider.id, model = model.id } },
		},
		detail and ui.row {
			gap = "small", align = "center", small("Reasoning"),
			dropdown {
				selected = model.reasoning or "default", event = "effort", open = state.menu, toggle = "menu", dismiss = "dismiss",
				options = {
					{ id = "default", label = "Provider default" }, { id = "minimal", label = "Minimal" },
					{ id = "low", label = "Low" }, { id = "medium", label = "Medium" }, { id = "high", label = "High" },
					{ id = "xhigh", label = "Extra high" }, { id = "max", label = "Maximum" },
				},
			},
			ui.spacer(),
			ui.button { "Advanced", variant = "outline", small = true, msg = { tune = true } },
		},
	}
end

local function provider_card(state: any, provider: any): Element
	local rows: { Element } = {}
	local count = 0
	local filter = string.lower(state.filter)
	for _, model in provider.models do
		if filter ~= "" and not string.find(string.lower(model.id), filter, 1, true) then
			continue
		end
		count += 1
		if count > state.limit then
			continue
		end
		table.insert(rows, model_row(state, provider, model))
	end
	local id = provider.id
	local status = if not provider.ready then "Sign in required" elseif provider.enabled then "Connected" else "Disabled"
	return ui.column {
		key = id, class = "model-card", shrink = false,
		ui.row {
			gap = "small", align = "center",
			ui.column { grow = true, ui.text { provider.alias, weight = "semibold", truncate = true } },
			small(status),
			ui.button { if provider.ready then "Edit" else "Sign in", small = true, variant = "outline", msg = { edit = id } },
		},
		small(provider.endpoint),
		ui.row {
			gap = "small",
			ui.button { "Refresh", small = true, variant = "outline", disabled = not provider.ready, msg = { op = "refresh", id = id } },
			ui.button { "Detect supported", small = true, variant = "outline", disabled = not provider.ready or not provider.enabled, msg = { op = "detect", id = id } },
			ui.button { if provider.enabled then "Disable" else "Enable", small = true, variant = "ghost", disabled = not provider.ready, msg = { op = "enable", id = id, enabled = not provider.enabled } },
		},
		ui.column { gap = "normal", table.unpack(rows) },
		count > #rows and ui.button { `Show more ({count - #rows} left)`, small = true, variant = "outline", msg = { more = true } },
		ui.row {
			gap = "small",
			provider.has_key and ui.button { "Sign out", small = true, variant = "ghost", msg = { op = "sign_out", id = id } },
			ui.button { "Remove", small = true, variant = "ghost", msg = { op = "remove", id = id } },
		},
	}
end

local function body(state: any): Element
	if state.accounts and snapshot and not state.busy then
		local account_page = use "simple-model-accounts"
		return account_page {
			id = if state.accounts == "computers" then "computers" else "accounts", page = state.accounts, scope = scope, hosts = hosts,
			computer = if remote then remote.target else "This computer",
			imports = if remote then nil else snapshot.imports, catalog = snapshot.catalog,
			providers = snapshot.providers, auxiliary = snapshot.auxiliary,
		}
	elseif state.localModels and snapshot then
		local local_models = use "simple-local-models"
		return local_models {
			id = "local", info = snapshot["local"], providers = snapshot.providers, selected = snapshot.default_choice,
			busy = state.busy, progress = state.progress, operation = state.localAction,
		}
	elseif login then
		local sign_in = use "sign-in"
		local manual = state.busy == "oauth_manual"
		return ui.column {
			class = "model-card",
			remote and small(`Send sign-in details to {remote.target} · Simple profile for {draft.endpoint}.`),
			small(`Finish within {login.expires_in} seconds.`),
			sign_in {
				id = state.ticket, name = draft.name,
				auth = { status = "pending", paste = manual, callback = manual, code = if not manual and login.code ~= "" then login.code else nil, url = login.url, manual = true },
			},
		}
	elseif state.busy then
		return ui.row {
			gap = "small", align = "center",
			ui.column { grow = true, ui.text { state.progress or "Checking providers…", wrap = true } },
			ui.button { "Cancel", variant = "ghost", msg = "cancel" },
		}
	elseif not snapshot then
		return ui.row { ui.button { "Reload", variant = "outline", msg = "reload" } }
	elseif state.confirm then
		local action = state.confirm
		local provider = find(snapshot.providers, "id", action.id)
		local detect = action.op == "detect"
		local verb = if detect then "Run tests" elseif action.op == "remove" then "Remove" else "Sign out"
		local what = if action.model then action.model else "all models"
		return ui.column {
			class = "model-card",
			ui.text { if detect then `Test {what} on {provider.alias}?` else `{verb} · {provider.alias}?`, weight = "semibold", wrap = true },
			small(provider.endpoint),
			small(if detect then "This sends requests to the provider and may incur charges." else "Chats using this provider may stop working."),
			ui.row { gap = "small", ui.button { "Cancel", variant = "ghost", msg = "back" }, ui.button { verb, variant = "primary", msg = "confirm" } },
		}
	elseif tuning then
		return advanced(state)
	elseif draft then
		return editor(state)
	end
	local rows: { Element } = {}
	local selected = nil
	for _, provider in snapshot.providers do
		local current = snapshot.default_choice and find(provider.models, "choice", snapshot.default_choice)
		if current and provider.enabled and provider.ready and current.enabled then
			selected = `{provider.alias} · {current.id}\n{provider.endpoint}`
		end
		if provider.kind ~= "local-llm" then
			table.insert(rows, provider_card(state, provider))
		end
	end
	return ui.column {
		gap = "normal",
		ui.row {
			align = "center", gap = "small",
			ui.button { "Add provider", icon = "plus", variant = "primary", msg = "add" },
			snapshot.supports_local and ui.button { "Local models", variant = "outline", msg = "local-models" },
			ui.spacer(),
			ui.button { "Reload", variant = "ghost", msg = "reload" },
		},
		(snapshot.auxiliary or (not remote and snapshot.imports and #snapshot.imports > 0)) and ui.row {
			gap = "small", align = "center",
			not remote and snapshot.imports and #snapshot.imports > 0 and ui.button { "Import account", variant = "outline", msg = "imports" },
			snapshot.auxiliary and ui.button { "Auxiliary models", variant = "outline", msg = "auxiliary" },
		},
		selected and small(`Default · {selected}`),
		not selected and #snapshot.providers > 0 and small("Enable a provider and choose a default model before starting a new chat."),
		if #rows == 0 then small("Add an online service or enter a local OpenAI-compatible endpoint.") else ui.input {
			id = "filter-models", value = state.filter, placeholder = "Find a model", change = { field = "filter" },
		},
		table.unpack(rows),
	}
end

return component {
	title = "Models",
	category = "Simple",
	icon = "bot",
	description = "Connect providers and choose a default model for Lumen on this computer.",
	when = "Simple's guarded Models settings page.",
	props = {},
	styles = {
		[".model-card"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = 16, gap = 10 },
	},
	example = {},

	init = function()
		remote, snapshot, draft, login, tuning, scope, hosts = nil, nil, nil, nil, nil, "", {}
		local state: any = { filter = "", form = 0, limit = 16 }
		return state, ask(state, { op = "snapshot" })
	end,
	leave = function(state: any)
		return close(state)
	end,
	update = update,
	build = function(_, state: any)
		return ui.column {
			gap = "normal", shrink = false,
			ui.row {
				align = "center", gap = "small",
				ui.text { "Lumen", weight = "semibold", size = "title" }, ui.spacer(),
				if remote then ui.button { "This computer", variant = "outline", small = true, msg = "this-computer" }
				elseif #hosts > 0 and state.accounts ~= "computers" then ui.button { "Switch computer", variant = "outline", small = true, msg = "computers" }
				else nil,
			},
			if remote then ui.text { `SSH · {remote.target} · Simple profile`, weight = "medium", wrap = true }
			else small("This computer · Simple profile. The default applies to new Lumen chats."),
			state.problem and ui.text { state.problem, tone = "danger", wrap = true },
			state.notice and small(state.notice),
			body(state),
		}
	end,
}
