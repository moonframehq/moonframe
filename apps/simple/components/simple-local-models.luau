-- Only the parent Models page talks to the private helper. Opening this
-- page asks for status. Nothing here searches or loads weights on mount.
local form: any = nil
local query = ""
local resultsFor: string? = nil

local function small(text: string): Element
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function tell(msg: any): { any }
	return { { to = "parent", msg = msg } }
end

local function send(action: any): { any }
	return tell { localAction = action }
end

local function remembered(info: any, id: string): any
	for _, model in info.models do
		if model.id == id then
			return model
		end
	end
	return nil
end

local function choice_for(props: any, id: string): string?
	for _, provider in props.providers do
		if provider.kind == "local-llm" and provider.enabled and provider.ready then
			for _, item in provider.models do
				if item.id == id and item.enabled then
					return item.choice
				end
			end
		end
	end
	return nil
end

local function integer(value: string, max: number): number?
	local n = tonumber(value)
	return if n and n >= 0 and n <= max and n % 1 == 0 then n else nil
end

local function submit(state: any): { any }?
	local action = table.clone(form.action)
	if action.kind == "settings" then
		action.gpu_layers = integer(form.layers, 1024)
		action.idle_timeout_secs = integer(form.idle, 31536000)
		if not action.gpu_layers or (form.idle ~= "" and not action.idle_timeout_secs) then
			state.problem = "Use whole numbers from 0 to 1,024 for layers and 0 to 31,536,000 for seconds."
			return nil
		end
	else
		if form.file ~= nil then
			if not string.match(form.file, "%.gguf$") or string.find(form.file, "..", 1, true) or string.sub(form.file, 1, 1) == "/" then
				state.problem = "Enter the exact .gguf filename in the repository."
				return nil
			end
			action.filename = form.file
		end
		if action.kind == "search" then
			resultsFor = action.backend
		end
		action.consent = true
	end
	if action.kind ~= "search" then
		resultsFor = nil
	end
	form = nil
	return send(action)
end

local function update(state: any, msg: any, props: any): (any, { any }?)
	state.problem = nil
	if props.busy then
		if msg == "cancel" then
			resultsFor = nil
			return state, tell("cancel")
		end
		return nil, nil
	elseif msg == "back" then
		if form then
			form = nil
			return state, nil
		end
		return state, tell("back")
	elseif msg == "refresh" then
		form, resultsFor = nil, nil
		return state, send { kind = "status" }
	elseif form then
		if msg == "confirm" then
			return state, submit(state)
		elseif type(msg) == "table" and msg.field then
			form[msg.field] = msg.value or ""
		end
		return state, nil
	elseif not props.info then
		return nil, nil
	end
	local info = props.info
	if msg == "search" then
		local backend = state.backend or info.backends[1]
		if not backend or not string.match(query, "%S") then
			state.problem = "Enter a model name to search for."
			return state, nil
		end
		form = { action = { kind = "search", backend = backend, query = query } }
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif msg.field == "query" then
		query = msg.value or ""
	elseif msg.backend then
		state.backend = msg.backend
	elseif msg.suggestion then
		local item = info.suggestions[msg.suggestion]
		if item and table.find(info.backends, item.backend) then
			form = { name = item.name, action = { kind = "download", backend = item.backend, id = item.id } }
		end
	elseif msg.result then
		local item = info.results[msg.result]
		if item and resultsFor then
			form = {
				file = if resultsFor == "GGUF" then "" else nil,
				action = { kind = "download", backend = resultsFor, id = item.id },
			}
		end
	elseif msg.id then
		local item = remembered(info, msg.id)
		if not item or (item.state == "missing" and msg.kind ~= "remove") then
			return nil, nil
		elseif msg.kind == "select" then
			local choice = choice_for(props, item.id)
			return state, if choice then tell { localChoice = choice } else nil
		elseif msg.kind == "load" or msg.kind == "unload" then
			return state, send { kind = msg.kind, id = item.id }
		elseif msg.kind == "settings" or msg.kind == "remove" then
			form = {
				name = item.name, backend = item.backend,
				action = { kind = msg.kind, id = item.id }, layers = tostring(item.gpu_layers),
				idle = if item.idle_timeout_secs then tostring(item.idle_timeout_secs) else "",
			}
		end
	end
	return state, nil
end

local function confirm(): Element
	local action = form.action
	local setting = action.kind == "settings"
	local remove = action.kind == "remove"
	local search = action.kind == "search"
	local label = if setting then "Save settings" elseif remove then "Remove model" elseif search then "Send search" else "Download model"
	return ui.column {
		class = "local-card", shrink = false,
		ui.text {
			if setting then form.name elseif remove then `Remove {form.name}?`
			elseif search then "Search Hugging Face?" else `Download {form.name or action.id}?`,
			weight = "semibold", wrap = true,
		},
		if setting then ui.column {
			gap = "small",
			small("Saving unloads the model so the next load uses these settings."),
			form.backend == "GGUF" and small("GPU layers"),
			form.backend == "GGUF" and ui.input { id = "layers", value = form.layers, change = { field = "layers" } },
			small("Unload after this many idle seconds. Leave blank for the default or enter 0 to keep it loaded."),
			ui.input { id = "idle", value = form.idle, placeholder = "Default", change = { field = "idle" } },
		} elseif remove then small("Remove this registration from Simple. Cached weights stay on disk. Chats using this model may stop working.")
		elseif search then ui.column {
			small(`Send this query to Hugging Face to find {action.backend} models. This does not download weights.`),
			ui.text { action.query, wrap = true },
		} else ui.column {
			gap = "small",
			ui.text { `Hugging Face · {action.backend} · {action.id}`, wrap = true },
			form.file ~= nil and small("Exact GGUF filename in this repository"),
			form.file ~= nil and ui.input { id = "filename", value = form.file, placeholder = "model-Q4_K_M.gguf", change = { field = "file" } },
			small("This uses your network and may take several gigabytes of disk space. The model stays unloaded until you load or use it."),
		},
		ui.row {
			ui.button { "Cancel", variant = "ghost", msg = "back" }, ui.spacer(),
			ui.button { label, variant = "primary", msg = "confirm" },
		},
	}
end

local function memory(bytes: number): string
	if bytes <= 0 then
		return ""
	elseif bytes < 1024 then
		return ` · {bytes} bytes`
	elseif bytes < 1048576 then
		return string.format(" · %.1f KiB", bytes / 1024)
	elseif bytes < 1073741824 then
		return string.format(" · %.1f MiB", bytes / 1048576)
	end
	return string.format(" · %.1f GiB", bytes / 1073741824)
end

local function installed(props: any, model: any): Element
	local missing = model.state == "missing"
	local choice = not missing and choice_for(props, model.id)
	local load = model.state == "unloaded"
	local size = memory(model.bytes)
	return ui.column {
		key = choice or nil, class = "local-card", shrink = false,
		ui.row {
			align = "center", gap = "small",
			ui.column { grow = true, gap = "small",
				ui.text { model.name, weight = "semibold", wrap = true },
				small(`{model.backend}{size} · {model.state}`),
			},
			choice and (if props.selected == choice then small("Default") else ui.button {
				"Use by default", small = true, variant = "outline", msg = { kind = "select", id = model.id },
			}),
		},
		missing and small("Weights are missing. Remove this registration and download the model again."),
		ui.row {
			gap = "small",
			not missing and ui.button { if load then "Load" else "Unload", small = true, variant = "outline", msg = { kind = if load then "load" else "unload", id = model.id } },
			not missing and ui.button { "Settings", small = true, variant = "outline", msg = { kind = "settings", id = model.id } },
			ui.spacer(),
			ui.button { "Remove", small = true, variant = "ghost", msg = { kind = "remove", id = model.id } },
		},
	}
end

local function available(info: any, state: any): Element
	local backends: { Element } = {}
	local rows: { Element } = {}
	for _, backend in info.backends do
		table.insert(backends, ui.button {
			backend, small = true, variant = if backend == (state.backend or info.backends[1]) then "primary" else "outline",
			msg = { backend = backend },
		})
	end
	if resultsFor then
		table.insert(rows, small(if #info.results == 0 then "No matching models." else `Hugging Face · {resultsFor}`))
		for index, item in info.results do
			table.insert(rows, ui.row {
				align = "center", gap = "small",
				ui.column { grow = true, ui.text { item.id, wrap = true }, small(`{item.downloads} downloads · {item.likes} likes`) },
				ui.button { "Review", small = true, variant = "outline", msg = { result = index } },
			})
		end
	end
	for index, item in info.suggestions do
		if table.find(info.backends, item.backend) and not remembered(info, item.id) then
			table.insert(rows, ui.row {
				align = "center", gap = "small",
				ui.column { grow = true, ui.text { item.name, wrap = true }, small(item.backend) },
				ui.button { "Download", small = true, variant = "outline", msg = { suggestion = index } },
			})
		end
	end
	return ui.column {
		class = "local-card", shrink = false,
		ui.row { align = "center", gap = "small", ui.text { "Find a model", weight = "semibold" }, ui.spacer(), table.unpack(backends) },
		ui.row {
			align = "center", gap = "small",
			ui.input { id = "query", grow = true, placeholder = "Search Hugging Face", value = query, change = { field = "query" } },
			ui.button { "Search", variant = "outline", msg = "search" },
		},
		table.unpack(rows),
	}
end

return component {
	title = "Local models", category = "Simple", icon = "bot",
	description = "Manage models stored on this computer.",
	when = "Simple's guarded Models page when the helper offers local inference.",
	props = {
		info = "Local status from provider management", providers = "Configured providers", selected = "Default choice",
		busy = "Pending request", progress = "Helper progress", operation = "Local operation",
	},
	styles = {
		[".local-card"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = 16, gap = 10 },
	},
	example = {},
	init = function()
		form, query, resultsFor = nil, "", nil
		return {}
	end,
	leave = function()
		form, query, resultsFor = nil, "", nil
		return nil
	end,
	update = update,
	build = function(props: any, state: any)
		if props.busy then
			return ui.row {
				align = "center", gap = "small",
				ui.column { grow = true, ui.text { props.progress or (if props.operation == "download" then "Starting download…" else "Checking local models…"), wrap = true } },
				ui.button { "Cancel", variant = "ghost", msg = "cancel" },
			}
		end
		local info = props.info
		local rows: { Element } = {}
		if info and not form then
			table.insert(rows, small(`{info.total_ram_gb} GB RAM · Runs on this computer without a network fallback.`))
			if not props.selected and #props.providers > 0 then
				table.insert(rows, small("Choose a default model before starting a new chat."))
			end
			for _, model in info.models do
				table.insert(rows, installed(props, model))
			end
			table.insert(rows, if #info.backends > 0 then available(info, state) else small("No local inference backend is available on this computer."))
		end
		return ui.column {
			gap = "normal", shrink = false,
			not form and ui.row {
				align = "center", gap = "small",
				ui.button { "Back", variant = "ghost", msg = "back" },
				ui.text { "Local models", weight = "semibold" }, ui.spacer(),
				ui.button { "Refresh", variant = "outline", msg = "refresh" },
			},
			state.problem and ui.text { state.problem, tone = "danger", wrap = true },
			form and confirm(),
			table.unpack(rows),
		}
	end,
}
