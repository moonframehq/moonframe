-- Replies are private to this instance and window. Read only while open.
local form = use "workflow-form"
local actions: any = use "workflow-actions" { data = true }

-- The component state can be restored. Keep private data only for the
-- lifetime of this dialog. A late provider reply belongs to its own opening.
local panels: { [string]: any } = {}
local function keep(key: string, turn: number, panel: any, sends: any): (any, any)
	if not panel then return nil, sends end
	panels[key] = panel
	for _, send in sends or {} do
		if send.to == "provider:chat" then send.msg.workflow.ticket = key end
	end
	return { key = key, turn = turn }, sends
end

return component {
	title = "Workflow Library",
	category = "Simple",
	icon = "workflow",
	guarded = true,
	description = "Save, review and run reusable instructions in Simple.",
	when = "Only the guarded Simple shell opens this dialog.",
	props = {
		["source"] = "a chat to take a plain prompt from, or the library",
		["current"] = "the chat shown, for a schedule",
		["window"] = "available space",
		["saved"] = "saved UIs available to copy",
		["schedules"] = "the Schedules activity is available",
		["scheduling"] = "the activity is mounted",
	},
	styles = {
		[".workflow-dialog"] = { background = "background", border = "all", border_color = "border", radius = 14, shadow = "0 24px 48px -12px #00000055", padding = 0 },
		[".workflow-head"] = { border = "bottom", border_color = "border", padding = { 12, 18 }, gap = 10 },
		[".workflow-body"] = { padding = 18, gap = 14 },
	},
	example = { window = { width = 700, height = 640 } },

	init = function(_: any, props: any)
		local key = string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
		local state: any = { page = "list", items = {} }
		if props.window and props.window.platform == "windows" then
			return keep(key, 0, { page = "unsupported", error = "Workflows currently require macOS or Linux." }, nil)
		end
		if not props.source then return keep(key, 0, state, nil) end
		return keep(key, 0, actions.start(state, props.source))
	end,
	leave = function(slot: any)
		panels[slot.key] = nil
		return {}
	end,
	update = function(slot: any, msg: any, props: any)
		if type(msg) == "table" and msg.workflow_reply and msg.ticket ~= slot.key then return end
		local panel = panels[slot.key]
		if not panel then return end
		return keep(slot.key, slot.turn + 1, actions.update(panel, msg, props))
	end,
	build = function(props: any, slot: any, app: any)
		local state = panels[slot.key] or { page = "list" }
		local window = props.window or {}
		return ui.overlay {
			open = true, dismiss = "close", class = "workflow-dialog",
			width = math.clamp((window.width or 680) - 36, 260, 640),
			content = ui.column {
				gap = "none", keys = { escape = "close" },
				ui.row {
					class = "workflow-head", shrink = false, align = "center",
					ui.icon { name = "workflow", tone = "accent" },
					ui.text { "Workflows", weight = "semibold", size = "large" },
					ui.spacer(),
					state.busy and ui.icon { name = "loader-circle", spin = true, size = "small" },
					state.page == "list" and ui.button { "Import", small = true, variant = "ghost", msg = "import" },
					state.page == "list" and ui.button { "New", small = true, icon = "plus", variant = "primary", msg = "new" },
					ui.button { icon = "x", small = true, variant = "ghost", tooltip = "Close", msg = "close" },
				},
				ui.column {
					key = state.page, class = "workflow-body", scroll = true, max_height = math.clamp((window.height or 680) - 130, 150, 680),
					state.error and ui.text { state.error, tone = "danger", wrap = true },
					form { state = state, props = props, app = app or {} },
				},
			},
		}
	end,
}
