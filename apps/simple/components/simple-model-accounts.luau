-- Review one destination at a time. No credentials are read by this component.
-- Its parent owns the live snapshot, operation ticket and host capability.
local review: any = nil
local roles = {
	{ id = "compaction", label = "Conversation summaries", data = "older messages, tool inputs and results" },
	{ id = "vision", label = "Image analysis", data = "the images in your prompt" },
	{ id = "titles", label = "Chat titles", data = "up to 1,000 characters from the first assistant reply" },
}

local function small(text: string): Element
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function tell(message: any): { any }
	return { { to = "parent", msg = message } }
end

local function find(items: any, field: string, value: string): any
	for _, item in items do
		if item[field] == value then
			return item
		end
	end
	return nil
end

local function destination(props: any, choice: string?): any
	if not choice then
		return nil
	end
	for _, provider in props.providers do
		if provider.enabled and provider.ready then
			local model = find(provider.models, "choice", choice)
			if model and model.enabled and (model.status == "untested" or model.status == "supported") then
				return { alias = provider.alias, endpoint = provider.endpoint, model = model.id, choice = choice }
			end
		end
	end
	return nil
end

local function update(state: any, msg: any, props: any): (any, { any }?)
	if msg == "back" then
		if review or state.role then
			if review then
				review = nil
			else
				state.role = nil
			end
			state.filter, state.limit = "", 16
			return state, nil
		end
		return state, tell("back")
	elseif review then
		if msg == "approve" then
			local request = review.request
			review = nil
			return state, tell { approved = request, scope = props.scope }
		elseif type(msg) == "table" and msg.field == "alias" and review.request.op == "import" then
			review.request.alias = msg.value or ""
		end
		return state, nil
	elseif type(msg) ~= "table" then
		return nil, nil
	end
	if props.page == "computers" and msg.computer then
		local host = props.hosts[msg.computer]
		if host then
			review = { host = host, request = { op = "connect", index = msg.computer } }
		end
	elseif props.page == "imports" and msg.source then
		local source = props.imports[msg.source]
		local preset = source and find(props.catalog, "kind", source.kind)
		if preset and preset.available then
			review = {
				source = source, preset = preset,
				request = { op = "import", alias = preset.name, source = source.source, kind = source.kind, audience = source.audience },
			}
		end
	elseif msg.field == "filter" then
		state.filter, state.limit = msg.value or "", 16
	elseif msg.more then
		state.limit += 16
	elseif props.page == "auxiliary" then
		if msg.role and find(roles, "id", msg.role) then
			state.role, state.limit, state.filter = msg.role, 16, ""
		elseif msg.clear and find(roles, "id", msg.clear) and props.auxiliary[msg.clear] then
			return state, tell { approved = { op = "auxiliary", role = msg.clear }, scope = props.scope }
		elseif state.role and msg.choice then
			local target = destination(props, msg.choice)
			if target then
				review = {
					target = target, role = find(roles, "id", state.role),
					request = { op = "auxiliary", role = state.role, choice = msg.choice },
				}
			end
		end
	end
	return state, nil
end

local function confirm(props: any): Element
	local host, source, target = review.host, review.source, review.target
	local label = if host then "Manage this computer" elseif source then "Import and check" else "Save preference"
	local details: Element
	if host then
		details = ui.column {
			gap = "normal",
			ui.text { "Manage providers over SSH?", weight = "semibold" },
			ui.text { `{host.label} · {host.target}`, wrap = true },
			small("From this computer to the Simple profile on the selected host."),
			ui.text { "Only continue if you trust this computer. It can receive keys and sign-in codes you enter here and store credentials. Your existing local credentials stay here.", wrap = true },
			small("Switching discards unsaved edits. Access ends when you switch back or close Models."),
		}
	elseif source then
		details = ui.column {
			gap = "normal",
			ui.text { `Import into {review.preset.name}?`, weight = "semibold", wrap = true },
			small("Read from this computer"), ui.text { source.label, wrap = true },
			small("Send to"), ui.text { source.audience, wrap = true },
			small("New account name · Simple profile on this computer"),
			ui.input { id = "import-name", value = review.request.alias, change = { field = "alias" } },
			ui.text { "Simple will copy the credential into this profile’s credential store and use it at the endpoint above to check available models.", wrap = true },
			source.source == "codex-cli" and small("Refreshing this account may rotate its token. You may need to sign in again in the Codex CLI."),
		}
	else
		details = ui.column {
			gap = "normal",
			ui.text { review.role.label, weight = "semibold" },
			small(`{props.computer} · Simple profile`),
			ui.text { `{target.alias} · {target.model}`, weight = "medium", wrap = true },
			ui.text { target.endpoint, wrap = true },
			ui.text { `Save this preference? Moltis will ask before sending {review.role.data} to this model. The provider may retain data and charge for requests.`, wrap = true },
		}
	end
	return ui.column {
		class = "review", shrink = false,
		details,
		ui.row {
			ui.button { "Back", variant = "ghost", msg = "back" }, ui.spacer(),
			ui.button { label, variant = "primary", msg = "approve", disabled = source ~= nil and not string.match(review.request.alias, "%S") },
		},
	}
end

local function choice_rows(rows: { Element }, state: any, props: any)
	table.insert(rows, ui.input { id = "aux-filter", value = state.filter, placeholder = "Find a model", change = { field = "filter" } })
	local count = 0
	for _, provider in props.providers do
		if not provider.ready or not provider.enabled then
			continue
		end
		for _, model in provider.models do
			if not model.enabled or (model.status ~= "untested" and model.status ~= "supported") then
				continue
			end
			local name = `{provider.alias} · {model.id}`
			if not string.find(string.lower(name), string.lower(state.filter), 1, true) then
				continue
			end
			count += 1
			if count > state.limit then
				continue
			end
			table.insert(rows, ui.row {
				gap = "small", align = "center",
				ui.column { grow = true, ui.text { name, wrap = true }, small(provider.endpoint) },
				ui.button { "Review", variant = "outline", small = true, msg = { choice = model.choice } },
			})
		end
	end
	if count == 0 then
		table.insert(rows, small("No matching enabled models."))
	elseif count > state.limit then
		table.insert(rows, ui.button { "Show more", variant = "outline", msg = { more = true } })
	end
end

return component {
	title = "Model accounts", category = "Simple", icon = "bot",
	description = "Review a credential source, computer or auxiliary model.",
	when = "On the guarded Models page.",
	props = {
		page = "Review type", scope = "Current snapshot ticket", computer = "Active computer",
		hosts = "Saved SSH targets", imports = "Import sources", catalog = "Provider presets",
		providers = "Configured providers", auxiliary = "Auxiliary preferences",
	},
	styles = {
		[".review"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = 16, gap = 12 },
	},
	example = { page = "auxiliary", auxiliary = {}, providers = {}, computer = "This computer" },
	init = function()
		review = nil
		return { limit = 16, filter = "" }
	end,
	leave = function()
		review = nil
		return nil
	end,
	update = update,
	build = function(props: any, state: any)
		if review then
			return confirm(props)
		end
		local rows: { Element } = {}
		local title = "Auxiliary models"
		if props.page == "computers" then
			title = "Saved SSH computers"
			table.insert(rows, small("Choose a saved Sheprd host to review access. Simple checks its SSH host key before connecting."))
			for index, host in props.hosts do
				table.insert(rows, ui.row {
					gap = "small", align = "center",
					ui.column { grow = true, ui.text { host.label, wrap = true }, small(host.target) },
					ui.button { "Review", variant = "outline", msg = { computer = index } },
				})
			end
		elseif props.page == "imports" then
			title = "Import account"
			table.insert(rows, small("These sources are supported on this computer. Nothing is read until you confirm."))
			local count = 0
			local filter = string.lower(state.filter)
			if #props.imports > 5 then
				table.insert(rows, ui.input { id = "source-filter", value = state.filter, placeholder = "Find a provider or source", change = { field = "filter" } })
			end
			for index, source in props.imports do
				local preset = find(props.catalog, "kind", source.kind)
				if not preset or not preset.available or not string.find(string.lower(preset.name .. " " .. source.label), filter, 1, true) then
					continue
				end
				count += 1
				if count <= state.limit then
					table.insert(rows, ui.row {
						gap = "small", align = "center",
						ui.column { grow = true, ui.text { preset.name, weight = "medium" }, small(source.label) },
						ui.button { "Review", variant = "outline", msg = { source = index } },
					})
				end
			end
			if count == 0 then
				table.insert(rows, small("No matching import sources."))
			elseif count > state.limit then
				table.insert(rows, ui.button { "Show more", variant = "outline", msg = { more = true } })
			end
		elseif state.role then
			title = find(roles, "id", state.role).label
			choice_rows(rows, state, props)
		else
			table.insert(rows, small("Optional preferences for Moltis. Each task can use a different model."))
			for _, role in roles do
				local choice = props.auxiliary[role.id]
				local target = destination(props, choice)
				table.insert(rows, ui.row {
					gap = "small", align = "center",
					ui.column {
						grow = true, ui.text { role.label, weight = "medium" },
						small(if target then `{target.alias} · {target.model}` elseif choice then "Unavailable" else "Not set"),
						target and small(target.endpoint),
					},
					choice and ui.button { "Clear", variant = "ghost", small = true, msg = { clear = role.id } },
					ui.button { "Choose", variant = "outline", small = true, msg = { role = role.id } },
				})
			end
		end
		return ui.column {
			class = "review", shrink = false,
			ui.row { gap = "small", align = "center", ui.button { "Back", variant = "ghost", msg = "back" }, ui.text { title, weight = "semibold" } },
			table.unpack(rows),
		}
	end,
}
