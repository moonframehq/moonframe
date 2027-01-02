-- Transfer one reviewed workflow alongside a saved UI. An imported workflow
-- gets its own local ID. No incoming code runs with the recipient's accounts.
-- A component's regular state may be saved to disk. Keep the reviewed
-- instructions, the library listing and the recipient's file in memory.
local function private(def: any): any
	local init, step, build = def.init, def.update, def.build
	local dialogs: { [string]: any } = {}
	def.init = function()
		local key = string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
		dialogs[key] = init()
		return { key = key, turn = 0 }
	end
	def.leave = function(slot: any)
		dialogs[slot.key] = nil
		return {}
	end
	def.update = function(slot: any, msg: any, props: any): (any?, { any }?)
		local panel = dialogs[slot.key]
		if not panel then return nil, nil end
		local nextPanel, sends = step(panel, msg, props)
		if not nextPanel then return nil, sends end
		dialogs[slot.key] = nextPanel
		return { key = slot.key, turn = slot.turn + 1 }, sends
	end
	def.build = function(props: any, slot: any, app: any)
		return build(props, dialogs[slot.key] or init(), app)
	end
	return def
end

local function hears(msg: any): boolean
	return msg == "attach" or msg == "include" or msg == "detach"
		or (type(msg) == "table" and (msg.workflow_reply ~= nil or msg.preview_workflow ~= nil))
end

local function update(pack: any, msg: any): { any }?
	if type(msg) == "table" and msg.workflow_reply then
		if pack.busy ~= msg.workflow_reply then return nil end
		pack.busy, pack.error = nil, msg.error
		if msg.data then
			pack.items, pack.preview = msg.data.items, msg.data.text
		end
		return nil
	end
	if pack.busy then return nil end
	if msg == "include" and pack.preview then
		pack.included, pack.preview = pack.preview, nil
		return nil
	end
	local request: any = { op = "list" }
	if type(msg) == "table" and msg.preview_workflow then
		request = { op = "share", id = msg.preview_workflow, revision = msg.revision }
		pack.title = msg.title
	end
	pack.busy, pack.error = request.op, nil
	return { { to = "provider:chat", msg = { workflow = request } } }
end

local function preview(text: string): Element
	return ui.column { max_height = 182, scroll = true, shrink = false, ui.text { text, wrap = true, size = "small" } }
end

local function sender(pack: any): Element
	if not pack then
		return ui.button { "Attach a workflow…", icon = "workflow", small = true, variant = "outline", msg = "attach" }
	end
	local rows: { Element } = {}
	if pack.busy then
		table.insert(rows, ui.text { "Loading workflows…", tone = "muted" })
	elseif pack.preview then
		table.insert(rows, ui.text { "Check for private information in instructions, defaults and connection names. Older versions of Simple may reject this file.", tone = "warning", wrap = true, size = "small" })
		table.insert(rows, preview(pack.preview))
		table.insert(rows, ui.button { "Include this workflow", variant = "primary", small = true, msg = "include" })
	elseif not pack.included and not pack.error then
		for _, item in pack.items or {} do
			table.insert(rows, ui.button { item.title, variant = "outline", small = true, msg = { preview_workflow = item.id, revision = item.revision, title = item.title } })
		end
		if #rows == 0 then table.insert(rows, ui.text { "Save a workflow first.", tone = "muted" }) end
	end
	return ui.column { gap = "small",
		ui.row { align = "center",
			ui.column { grow = true, ui.text { if pack.included then pack.title else "Choose a workflow", weight = "medium", truncate = true } },
			ui.button { if pack.included then "Remove" else "Cancel", small = true, variant = "ghost", msg = "detach" },
		},
		pack.error and ui.text { pack.error, tone = "danger", wrap = true },
		ui.column { gap = "small", table.unpack(rows) },
	}
end

local function receiver(state: any, supported: boolean?): Element
	local text = state.about.attachment
	return ui.column { gap = "small",
		ui.text { "A workflow is attached. Opening the UI leaves it inactive.", size = "small", wrap = true },
		ui.button { if state.review then "Hide workflow" else "Review workflow…", small = true, variant = "outline", msg = "review" },
		if state.review then ui.column { gap = "small",
			preview(text),
			ui.text { "Import saves a separate workflow without running it or granting access.", size = "small", wrap = true, tone = "warning" },
			if state.imported then ui.text { "Saved to Workflows", tone = "success" }
			elseif supported then ui.button { "Import workflow", variant = "outline", small = true, msg = "import-workflow", disabled = state.importing }
			else ui.button { "Copy workflow JSON", small = true, copy = text },
		} else nil,
	}
end

return component {
	title = "Workflow Attachment", category = "Simple", icon = "workflow",
	description = "The optional workflow in the Share Saved UI and Open Copy dialogs.",
	when = "Private helpers for Simple’s guarded file dialogs.",
	props = {}, example = { preview = true },
	build = function(props: any): any
		if props.preview then return sender(nil) end
		return { private = private, hears = hears, update = update, sender = sender, receiver = receiver }
	end,
}
