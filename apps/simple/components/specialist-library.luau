-- Opened explicitly from the local composer. Only the reviewed instructions
-- selected by the user leave this component, and only as editable draft text.
local dialog = use "dialog"
local segmented = use "segmented"
local labels: any = use "chat-picks" {}

-- Component state is restored on relaunch. Keep the private file previews and
-- the unsaved editor in memory only, independently for each open composer.
local panels: { [string]: any } = {}

local function request(state: any, action: string, data: any?): { any }
	local msg = if data then table.clone(data) else {}
	state.ticket = string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
	state.problem = nil
	msg.library, msg.ticket = action, state.ticket
	return { { to = "provider:agent_skill", msg = msg } }
end

local function path(row: any): string
	if row.local_file then return `Simple / {row.key}.md` end
	return if row.skill then `~/{row.source}/{row.key}/SKILL.md` else `~/{row.source}/{row.key}.md`
end

local function choice(row: any, chat: any, current: string?): (any, string?)
	if row.skill or (row.agent == "" and row.model == "") then return nil, nil end
	local agent = if row.agent == "" then current else row.agent
	if not agent or not chat or not table.find(chat.agents or {}, agent) then
		return nil, "Preferred agent unavailable. Add the instructions alone or edit the specialist."
	end
	local control = chat.controls and chat.controls[agent]
	local name = labels.agent_label(agent, control and control.name)
	if row.model == "" then return { agent = agent, label = name }, nil end
	local model = control and control.model
	if model and model.send == "setting" then
		for _, item in model.choices or {} do
			if item.id == row.model then
				return { agent = agent, label = `{name} · {item.name}`, setting = model.id, value = item.id }, nil
			end
		end
	end
	return nil, `{name} does not offer {row.model}. You can add the instructions alone.`
end

local function step(state: any, msg: any, props: any): (any, { any }?)
	local id = props.id
	if msg == "close" then
		panels[id] = nil
		return {}, { { to = "shell", msg = "tools-closed" } }
	elseif msg == "open" then
		panels[id] = { items = {}, query = "" }
		state.tab = "all"
		local sends = request(state, "list")
		table.insert(sends, { to = "app:grow", msg = { width = 680, height = 560 } })
		table.insert(sends, { to = "shell", msg = "tools-open" })
		return state, sends
	end
	local panel = panels[id]
	if not panel then return nil, nil end
	if type(msg) == "table" and msg.ticket then
		if msg.ticket ~= state.ticket then return nil, nil end
		state.ticket, state.problem = nil, msg.problem
		if msg.items then
			panel.items, panel.truncated = msg.items, msg.truncated
			panel.item, panel.edit, panel.delete = nil, nil, nil
			panel.limit, panel.query, state.tab = nil, "", "all"
		elseif msg.item then
			panel.item = msg.item
		end
	elseif state.ticket then
		return nil, nil
	elseif msg == "refresh" then
		return state, request(state, "list")
	elseif msg == "back" then
		panel.item, panel.edit, panel.delete, state.problem = nil, nil, nil, nil
	elseif msg == "more" then
		panel.limit = (panel.limit or 24) + 24
	elseif msg == "create" then
		panel.edit = { name = "", key = "", description = "", agent = "", model = "", body = "", source = "Simple" }
	elseif msg == "edit" then
		panel.edit = table.clone(panel.item)
	elseif msg == "delete" then
		panel.delete = true
	elseif msg == "confirm" and panel.delete then
		return state, request(state, "delete", panel.item)
	elseif msg == "save" and panel.edit then
		return state, request(state, "save", panel.edit)
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif msg.agent_choice and panel.edit then
		if panel.edit.agent ~= msg.agent_choice then
			panel.edit.agent, panel.edit.model = msg.agent_choice, ""
		end
	elseif msg.field and panel.edit then
		panel.edit[msg.field] = msg.value or ""
		if msg.field == "name" and not panel.edit.revision and not panel.edit.custom then
			local slug = string.lower(msg.value or "")
			panel.edit.key = string.gsub(string.gsub(string.gsub(slug, "[^a-z0-9]+", "-"), "^%-", ""), "%-$", "")
		elseif msg.field == "key" then
			panel.edit.custom = true
		end
	elseif msg.select then
		state.tab, panel.limit = msg.select, nil
	elseif msg.msg == "query" then
		panel.query, panel.limit = msg.value or "", nil
	elseif msg.read then
		return state, request(state, "read", { key = msg.read, source = msg.source })
	elseif msg.use and panel.item then
		local item = panel.item
		local text = if item.skill then `Use the {item.name} skill ({path(item)}) for this task.`
			else `Act as {item.name} for this conversation.\n\n{item.body}`
		local send = { to = "parent", msg = { library_draft = { text = text .. "\n\n", by = item.name }, preference = msg.preference } }
		panels[id] = nil
		return {}, { send, { to = "shell", msg = "tools-closed" } }
	end
	state.version = (state.version or 0) + 1
	return state, nil
end

local function hint(text: string): Element
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function catalog(panel: any, tab: string): Element
	local rows: { Element } = {}
	local query = string.lower(panel.query)
	local limit = panel.limit or 24
	for _, row in panel.items do
		if tab ~= "all" and row.skill ~= (tab == "skills") then continue end
		local terms = string.lower(`{row.name} {row.description} {row.source}`)
		if not string.find(terms, query, 1, true) then continue end
		if #rows >= limit then
			table.insert(rows, ui.button { "Show more", msg = "more", variant = "outline" })
			break
		end
		table.insert(rows, ui.row {
			class = "specialist-row", align = "center", msg = { read = row.key, source = row.source },
			ui.icon { name = if row.skill then "book-open" else "bot", tone = "muted" },
			ui.column { grow = true, gap = "small",
				ui.text { row.name, weight = "medium", truncate = true },
				if row.description ~= "" then ui.text { row.description, size = "small", lines = 2, wrap = true } else nil,
				hint(path(row)),
			},
			ui.icon { name = "chevron-right", size = "small", tone = "muted" },
		})
	end
	return ui.column { gap = "normal",
		ui.row { align = "center", gap = "small",
			segmented { selected = tab, options = { { id = "all", label = "All" }, { id = "agents", label = "Specialists" }, { id = "skills", label = "Skills" } } },
			ui.spacer(),
			ui.button { icon = "refresh-cw", variant = "ghost", small = true, tooltip = "Refresh library", msg = "refresh" },
			ui.button { "New specialist", icon = "plus", small = true, variant = "outline", msg = "create" },
		},
		ui.input { id = "find-specialist", placeholder = "Search names, descriptions and sources", focus = true, value = panel.query, change = "query" },
		if #rows == 0 then hint(if query ~= "" then "No matches." else "Create a specialist or install a skill in ~/.agents/skills to see it here.") else nil,
		if panel.truncated then hint("Showing the first 512 files.") else nil,
		ui.column { gap = "small", table.unpack(rows) },
	}
end

local function preferences(edit: any, chat: any, current: string?): Element
	local agents: { Element } = {}
	local models: { Element } = {}
	local function button(label: string, msg: any, selected: boolean): Element
		return ui.button { label, small = true, variant = if selected then "primary" else "outline", msg = msg }
	end
	local installed = (chat and chat.agents) or {}
	for _, id in installed do
		local control = chat.controls and chat.controls[id]
		table.insert(agents, button(labels.agent_label(id, control and control.name), { agent_choice = id }, id == edit.agent))
	end
	local id = if edit.agent ~= "" then edit.agent else current
	local control = chat and chat.controls and id and chat.controls[id]
	local model = control and control.model
	if model and model.send == "setting" then
		for i, item in model.choices or {} do
			if i > 8 then break end
			table.insert(models, button(item.name or item.id, { field = "model", value = item.id }, item.id == edit.model))
		end
	end
	return ui.column { gap = "small",
		hint("Optional. Leave both blank to use the current selection."),
		if #agents > 0 then ui.row { wrap = true, gap = "small", table.unpack(agents) } else nil,
		if #models > 0 then ui.row { wrap = true, gap = "small", table.unpack(models) } else nil,
	}
end

local function editor(edit: any, chat: any, current: string?): Element
	local function field(key: string, label: string, example: string): Element
		return ui.column { grow = key ~= "body" and key ~= "description", gap = "small",
			ui.text { label, weight = "medium", size = "small" },
			ui.input { id = `specialist-{key}`, value = edit[key], placeholder = example, change = { field = key },
				multiline = key == "body", rows = if key == "body" then 5 else nil, private = true },
		}
	end
	return ui.column { gap = "normal",
		ui.row { gap = "normal", field("name", "Name", "Code reviewer"), if not edit.revision then field("key", "File ID", "code-reviewer") else nil },
		field("description", "Description", "Review changes for regressions"),
		field("body", "Instructions", "Describe what this specialist should do and how to report the result."),
		ui.row { gap = "normal", field("agent", "Preferred agent ID", "Current agent"), field("model", "Preferred model ID", "Current model") },
		preferences(edit, chat, current),
	}
end

local function sheet(state: any, panel: any, props: any, app: any): Element
	local title = "Skills and specialists"
	local content: Element
	local buttons: { any } = {}
	local item = panel.item
	if state.ticket then
		content = hint("Loading library…")
	elseif panel.edit then
		title = if panel.edit.revision then "Edit specialist" else "New specialist"
		content = editor(panel.edit, app.chat, props.agent)
		buttons = { { label = "Cancel", msg = "back" }, { label = "Save", msg = "save", variant = "primary" } }
	elseif panel.delete then
		title = `Delete {item.name}?`
		content = hint("This removes the Markdown file from Simple. Existing chats keep their messages.")
		buttons = { { label = "Cancel", msg = "back" }, { label = "Delete", msg = "confirm", variant = "danger" } }
	elseif item then
		title = item.name
		local preference, problem = choice(item, app.chat, props.agent)
		content = ui.column { gap = "normal",
			hint(path(item)),
			ui.text { item.description, weight = "medium", wrap = true },
			preference and hint(`Use {preference.label} in this draft.`),
			problem and ui.text { problem, tone = "warning", wrap = true },
			hint(if item.skill then "Add a reference to this local skill. The agent will need access to its files." else "Review the instructions before adding them to your message."),
			ui.text { item.body, wrap = true },
		}
		table.insert(buttons, { label = "Back", msg = "back" })
		if item.local_file then
			table.insert(buttons, { label = "Edit", msg = "edit" })
			table.insert(buttons, { label = "Delete…", msg = "delete" })
		end
		table.insert(buttons, { label = if preference then "Apply and add to draft" else "Add to draft", variant = "primary", msg = { use = true, preference = preference } })
	else
		content = catalog(panel, state.tab)
	end
	return dialog {
		open = true, dismiss = "close", title = title, icon = "book-open", width = 580,
		height = math.clamp((app.window.height or 560) - 200, 160, 430), buttons = buttons,
		state.problem and ui.text { state.problem, tone = "danger", wrap = true },
		content,
	}
end

return component {
	title = "Specialist Library", category = "Simple", icon = "book-open", guarded = true,
	description = "Browse local skills and create reusable specialists for a new Simple chat.",
	when = "In a guarded local chat composer. Adds a reviewed draft to the parent.",
	props = { ["id"] = "one per composer", ["agent"] = "current local agent" },
	example = { id = "demo" },
	styles = {
		[".specialist-row"] = { padding = 10, gap = 12, radius = 8, border = "all", border_color = "border" },
		[".specialist-row:hover"] = { background = "list-hover", border_color = "accent" },
	},
	init = function() return {} end,
	leave = function(_: any, props: any)
		panels[props.id] = nil
		return {}
	end,
	update = step,
	build = function(props: any, state: any, app: any)
		local panel = state.tab and panels[props.id]
		return ui.row { gap = "none",
			ui.button { icon = "book-open", small = true, variant = "ghost", tooltip = "Skills and specialists", accessibility_label = "Skills and specialists", msg = "open" },
			if panel then sheet(state, panel, props, app) else nil,
		}
	end,
}
