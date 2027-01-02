local watch = use "history-watch"

local function note(text: string, tone: any?): Element
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end

local function back(): Element
	return ui.button { "Back", variant = "ghost", small = true, icon = "arrow-left", msg = "back" }
end

local function field(f: any, key: string, label: string, hint: string, rows: number?): Element
	return ui.column {
		gap = "small", shrink = false,
		ui.text { label, weight = "medium", size = "small" },
		ui.input {
			id = key, private = true, value = f[key], placeholder = hint, change = { field = key },
			multiline = rows ~= nil, rows = rows, max_rows = if rows then rows + 5 else nil,
		},
	}
end

local function connections(app: any): { [string]: boolean }
	local out: { [string]: boolean } = {}
	for _, account in (app.accounts and app.accounts.services) or {} do
		out[`account:{account.id}`] = account.auth and account.auth.status == "signed_in" or false
	end
	for _, server in (app.mcp and app.mcp.servers) or {} do
		out[`mcp:{server.name}`] = server.enabled == true and server.state == "ready"
	end
	return out
end

local function chip(label: string, selected: boolean, msg: any): Element
	return ui.button { label, small = true, variant = if selected then "primary" else "outline", msg = msg }
end

local function editor(state: any, props: any, app: any): Element
	local f = state.form
	local agents: { Element } = {}
	local models: { Element } = {}
	local saved: { Element } = {}
	local accounts: { Element } = {}
	local service = app.chat or {}
	for _, id in service.agents or {} do
		table.insert(agents, chip(id, id == f.agent, { agent_choice = id }))
	end
	local control = (service.controls or {})[f.agent]
	for i, choice in (control and control.model and control.model.choices) or {} do
		if i > 8 then break end
		table.insert(models, chip(choice.name or choice.id, choice.id == f.model, { model_choice = choice.id }))
	end
	for name, ready in connections(app) do
		if ready then table.insert(accounts, chip(name, false, { connection = name })) end
	end
	for _, ui_entry in props.saved or {} do
		local active = state.seed and state.seed.id == ui_entry.id and state.seed.created == ui_entry.created
		local seed = { id = ui_entry.id, created = ui_entry.created }
		table.insert(saved, chip(ui_entry.name, active == true, { seed = seed }))
	end
	return ui.column {
		shrink = false, gap = "normal",
		state.source == "draft" and note("Based on your latest plain prompt. Remove personal details before saving. This copy survives deleting the chat."),
		state.source == "import" and note("Review all instructions and defaults. Imported workflows can ask an agent to act with your access.", "warning"),
		field(f, "title", "Name", "Weekly planning"),
		field(f, "instructions", "Instructions", "Summarize {{project}} for {{audience=the team}}.", 5),
		note("Use {{name}} for a required input or {{name=default}} for a default. Keep secrets out of workflows."),
		field(f, "agent", "Preferred agent ID", "Use my default"),
		#agents > 0 and ui.row { wrap = true, gap = "small", table.unpack(agents) },
		field(f, "model", "Preferred model ID", "Use the agent’s model"),
		#models > 0 and ui.row { wrap = true, gap = "small", table.unpack(models) },
		field(f, "connections", "Required connections", "account:github, mcp:calendar"),
		#accounts > 0 and ui.row { wrap = true, gap = "small", table.unpack(accounts) },
		ui.text { "Start from a saved UI", weight = "medium", size = "small" },
		ui.row { wrap = true, gap = "small", chip("None", not state.seed, { seed = false }), table.unpack(saved) },
		note("New chats get a copy of the latest saved UI and its state. The link stays on this computer."),
		field(f, "fields", "Required JSON fields", "summary, actions   ·   Leave blank for text"),
		field(f, "retries", "CLI retries for invalid answers", "0–3"),
		note("Only the CLI checks the result and retries. Chats and schedules request the format once."),
		ui.row { align = "center", back(), ui.spacer(), ui.button { "Save workflow", variant = "primary", msg = "save" } },
	}
end

local function run(state: any): Element
	local item = state.item
	local fields: { Element } = {}
	local spec = item.spec
	for _, slot in state.slots or {} do
		table.insert(fields, ui.column {
			shrink = false, gap = "small",
			ui.text { slot.name, size = "small", weight = "medium" },
			ui.input { id = `value-{slot.name}`, placeholder = "Required", private = true, value = state.values[slot.name], change = { param = slot.name } },
		})
	end
	return ui.column {
		shrink = false, gap = "normal",
		ui.text { spec.title, size = "large", weight = "semibold", wrap = true },
		ui.text { spec.instructions, wrap = true },
		note(`CLI ID · {item.id}`),
		ui.row { wrap = true, gap = "small",
			ui.button { "Edit", small = true, variant = "outline", msg = "edit" },
			ui.button { "Share", small = true, variant = "outline", msg = "share" },
			ui.button { "Copy ID", small = true, variant = "ghost", copy = item.id },
			ui.button { "Delete", small = true, variant = "ghost", msg = "delete", asks = "Delete this workflow? Existing schedules keep their own copies." },
		},
		#fields > 0 and ui.column { shrink = false, gap = "normal", table.unpack(fields) },
		ui.row { align = "center", back(), ui.spacer(), ui.button { "Review run", variant = "primary", msg = "preview" } },
	}
end

local function preview(state: any, props: any, app: any): Element
	local spec, seed = state.item.spec, state.item.seed
	local service = app.chat or {}
	local agent = if spec.agent ~= "" then spec.agent else service.preferred_agent or service.default
	local run: any = { prompt = state.prompt, agent = agent }
	local issues, missing = {}, {}
	if not agent or not table.find(service.agents or {}, agent) then table.insert(issues, "Choose an installed agent.") end
	if spec.model ~= "" then
		local controls = (service.controls or {})[agent]
		local model = controls and controls.model
		for _, choice in (model and model.choices) or {} do
			if choice.id == spec.model then run.model = { id = model.id, choice = choice.id } end
		end
		if not run.model then table.insert(issues, "The selected model is unavailable. Edit the workflow.") end
	end
	if seed then
		for _, saved in props.saved or {} do
			if seed.id == saved.id and seed.created == saved.created then
				run.seed = { id = seed.id, created = seed.created, name = saved.name }
			end
		end
		if not run.seed then table.insert(issues, "Saved UI missing or replaced. Link it again.") end
	end
	local available = connections(app)
	for _, name in spec.connections or {} do
		if not available[name] then table.insert(missing, name) end
		local server = string.match(name, "^mcp:(.+)$")
		if server then
			run.servers = run.servers or {}
			run.servers[server] = true
		end
	end
	return ui.column {
		shrink = false, gap = "normal",
		ui.text { "Review the prompt", size = "large", weight = "semibold" },
		ui.text { state.prompt, wrap = true },
		note(`New chat · {agent or "No agent"} · {if spec.model ~= "" then spec.model else "Default model"}{if run.seed then " · " .. run.seed.name else ""}`),
		#spec.connections > 0 and note(`Requires {table.concat(spec.connections, ", ")}. Normal permission requests still apply.`),
		#issues > 0 and note(table.concat(issues, "\n"), "warning"),
		#missing > 0 and note(`Connect first · {table.concat(missing, ", ")}`, "warning"),
		#missing > 0 and ui.button { "Connections…", small = true, variant = "outline", msg = "connections" },
		props.schedules and note("Schedule replaces any unfinished schedule draft with this prompt. Choose a chat there. It keeps its own agent, tools and UI. Later edits won’t update the schedule."),
		state.arming and props.scheduling and watch { id = "schedule", msg = "mounted" },
		ui.row { wrap = true, align = "center", back(), ui.spacer(),
			props.schedules and ui.button { "Schedule…", icon = "calendar-clock", variant = "outline", disabled = #missing > 0, msg = "schedule" },
			ui.button { "Run in new chat", icon = "play", variant = "primary", disabled = #issues > 0 or #missing > 0, msg = { launch = run } },
		},
	}
end

local function library(state: any): Element
	local rows: { Element } = {}
	for _, item in state.items or {} do
		local detail = if item.agent ~= "" then item.agent else "Default agent"
		if item.model ~= "" then detail ..= ` · {item.model}` end
		if item.linked then detail ..= " · Saved UI" end
		if item.checks > 0 then detail ..= " · JSON" end
		table.insert(rows, ui.row {
			key = item.id, class = "workflow-row", align = "center", shrink = false, msg = { open = item.id },
			ui.icon { name = "workflow", tone = "muted" },
			ui.column { grow = true, gap = "none", ui.text { item.title, weight = "medium", truncate = true }, note(detail) },
			ui.icon { name = "chevron-right", tone = "muted", size = "small" },
		})
	end
	if #rows == 0 and not state.busy then
		return ui.column {
			align = "center", padding = "large", shrink = false,
			ui.text { "Reuse a prompt", size = "large", weight = "semibold" },
			note("Choose New, import JSON or use Save as Workflow from a chat’s Share menu."),
		}
	end
	return ui.column { shrink = false, gap = "small", table.unpack(rows) }
end

return component {
	title = "Workflow Form",
	category = "Simple",
	icon = "workflow",
	description = "Library rows, workflow instructions, run inputs and preview.",
	when = "The guarded Workflow Library only.",
	props = { ["state"] = "dialog page", ["props"] = "available UIs and scheduler", ["app"] = "agents and connected services" },
	styles = {
		[".workflow-row"] = { padding = 12, gap = 12, radius = 10, border = "all", border_color = "border" },
		[".workflow-row:hover"] = { background = "list-hover" },
	},
	example = { state = { page = "list", items = {} } },
	build = function(p: any)
		local s = p.state
		if s.page == "unsupported" then return ui.row {} end
		if s.page == "edit" then return editor(s, p.props, p.app) end
		if s.page == "run" then return run(s) end
		if s.page == "preview" then return preview(s, p.props, p.app) end
		if s.page == "share" then
			return ui.column {
				shrink = false,
				note("Check for private details. This includes instructions, defaults and connection names. Your UI, chat history and run inputs stay local.", "warning"),
				ui.text { s.text, wrap = true },
				ui.row { back(), ui.spacer(), ui.button { "Copy workflow JSON", copy = s.text, variant = "primary" } },
			}
		end
		if s.page == "import" then
			return ui.column {
				shrink = false,
				field(s.form, "text", "Paste Simple workflow JSON", "Version 1", 9),
				ui.row { back(), ui.spacer(), ui.button { "Review import", msg = "review", variant = "primary" } },
			}
		end
		return library(s)
	end,
}
