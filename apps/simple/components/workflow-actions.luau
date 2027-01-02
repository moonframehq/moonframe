-- The library only asks the provider for data. Launch choices are made by
-- the user on the preview, never as a side effect of an imported document.
local function request(state: any, op: string, fields: any?): (any, { any })
	local r = fields or {}
	r.op, state.busy, state.error = op, op, nil
	return state, { { to = "provider:chat", msg = { workflow = r } } }
end

local function start(state: any, source: any): (any, { any })
	if source.draft then return request(state, "draft", { chat = source.chat }) end
	return request(state, "list")
end

local function edit(item: any, source: string?): any
	local spec = item.spec
	return {
		page = "edit", source = source, id = item.id, revision = item.revision, seed = item.seed,
		form = {
			title = spec.title or "", instructions = spec.instructions or "",
			agent = spec.agent or "", model = spec.model or "",
			connections = table.concat(spec.connections or {}, ", "),
			fields = table.concat(spec.fields or {}, ", "), retries = tostring(spec.retries or 0),
		},
	}
end

local function split(names: string): { string }?
	local out = {}
	for part in string.gmatch(names, "[^,]+") do
		local name = string.match(part, "^%s*(.-)%s*$") or ""
		if name ~= "" then table.insert(out, name) end
	end
	return if #out > 0 then out else nil
end

local function update(state: any, msg: any, props: any): (any?, { any }?)
	if msg == "close" then return { page = "closed" }, { { to = "parent", msg = { workflow_close = true } } } end
	if type(msg) == "table" and msg.workflow_reply then
		local op, data = msg.workflow_reply, msg.data
		if state.busy ~= op then return nil, nil end
		state.busy, state.error = nil, msg.error
		if msg.error then return state, nil end
		if op == "open" then
			local item = data.item
			local values: any = {}
			for _, field in data.parameters or {} do values[field.name] = field.default or "" end
			return { page = "run", item = item, values = values, slots = data.parameters }, nil
		elseif op == "import" or op == "draft" then
			return edit(data, op), nil
		elseif op == "prepare" then
			state.page, state.prompt = "preview", data.prompt
		elseif op == "share" then
			state.page, state.text = "share", data.text
		elseif op == "schedule" then
			return {}, { { to = "parent", msg = { workflow_close = true } } }
		else
			return { page = "list", items = data.items }, nil
		end
		return state, nil
	end
	if state.busy then return nil, nil end
	state.error = nil
	local item = state.item or {}
	local key = { id = item.id, revision = item.revision }
	if msg == "back" then
		if state.page == "preview" or state.page == "share" then
			state.page, state.prompt, state.text, state.arming = "run", nil, nil, nil
			return state, nil
		end
		return request({ page = "list", items = {} }, "list")
	elseif msg == "new" then
		return edit({ spec = {} }), nil
	elseif msg == "edit" then
		return edit(item), nil
	elseif msg == "import" then
		return { page = "import", form = { text = "" } }, nil
	elseif msg == "review" then
		return request(state, "import", { text = state.form.text })
	elseif msg == "save" then
		local f = state.form
		local retries = tonumber(f.retries)
		if not retries or retries % 1 ~= 0 or retries < 0 or retries > 3 then
			state.error = "Choose 0 to 3 retries."
			return state, nil
		end
		local spec = {
			version = 1, title = f.title, instructions = f.instructions, agent = f.agent, model = f.model,
			fields = split(f.fields), connections = split(f.connections), retries = retries,
		}
		return request(state, "save", { spec = spec, id = state.id, revision = state.revision, seed = state.seed })
	elseif msg == "delete" or msg == "share" then
		return request(state, msg, key)
	elseif msg == "preview" then
		return request(state, "prepare", { id = key.id, revision = key.revision, values = state.values })
	elseif msg == "connections" then
		return state, { { to = "app:window", msg = { open = "settings-connections" } } }
	elseif msg == "schedule" and props.schedules and state.prompt then
		state.arming = true
		return state, { { to = "parent", msg = { activity = "schedules" } } }
	elseif msg == "mounted" and props.scheduling and state.arming then
		state.arming = nil
		return request(state, "schedule", { id = key.id, revision = key.revision, values = state.values, chat = props.current })
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif msg.launch and state.page == "preview" then
		return {}, { { to = "parent", msg = { workflow_run = msg.launch } } }
	elseif msg.open then
		return request(state, "open", { id = msg.open })
	elseif msg.param then
		state.values[msg.param] = msg.value or ""
	elseif msg.field then
		state.form[msg.field] = msg.value or ""
	elseif msg.seed ~= nil then
		state.seed = msg.seed or nil
	elseif msg.agent_choice then
		state.form.agent, state.form.model = msg.agent_choice, ""
	elseif msg.model_choice then
		state.form.model = msg.model_choice
	elseif msg.connection then
		local names = split(state.form.connections) or {}
		local i = table.find(names, msg.connection)
		if i then table.remove(names, i) else table.insert(names, msg.connection) end
		state.form.connections = table.concat(names, ", ")
	end
	return state, nil
end

return component {
	title = "Workflow Library Actions",
	category = "Simple",
	icon = "workflow",
	description = "Edits a workflow draft and requests previews from the chat provider.",
	when = "Workflow Library only.",
	props = { ["data"] = "return library actions" },
	example = {},
	build = function(props: any): any
		return if props.data then { update = update, start = start } else ui.row {}
	end,
}
