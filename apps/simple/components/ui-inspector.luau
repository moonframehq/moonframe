-- A generated window supplies the same public tree for picking and using.
-- No access to other windows, application state, source or native inspection.
local model: any = use "ui-inspector-model" {}
local preview = use "ui-inspector-preview"
local segmented = use "segmented"

type Props = {
	id: string,
	title: string?,
	root: any,
	selected: string?,
	width: number?,
	events: boolean?,
	values: { [string]: any }?,
}

local icons: any = { stack = "layers", text = "type", input = "text-cursor-input", button = "mouse-pointer-2", toggle = "square-check" }

-- A frozen list row can be reused by the host. Picking a different layer
-- changes only the two selection marks, even on a long tree.
local function freeze(row: any): any
	if table.isfrozen(row) then return row end
	table.freeze(row)
	for _, value in row do
		if type(value) == "table" then freeze(value) end
	end
	return row
end

local function layers(m: any, compact: boolean): Element
	local count = #m.order
	return ui.column {
		width = if compact then nil else 200, shrink = false,
		style = { padding = 10, gap = 6 },
		ui.row {
			align = "center", style = { padding = 5 },
			ui.text { "Layers", weight = "semibold" }, ui.spacer(),
			ui.text { tostring(count), size = "small", tone = "muted" },
		},
		ui.list {
			id = "layers", count = count, row_height = 32, grow = not compact,
			height = if compact then math.min(count * 32, 160) else nil, scroll_to = table.find(m.order, m.selected),
			row = function(i: number)
				local node = m.order[i]
				local selected, hidden = node == m.selected, node.blocker ~= nil
				local deps = { node.id, node.name, node.kind, node.depth, selected, hidden }
				return ui.memo(`layer-{i}`, deps, function()
					return freeze(ui.row {
						class = "inspect-layer", align = "center", selected = selected, height = 32,
						msg = { pick = node.id }, accessibility_label = `Layer {node.name}`,
						style = { padding = { 0, 6, 0, 7 + node.depth * 11 }, gap = 7 },
						ui.icon { name = icons[node.kind], size = "small" },
						ui.text { node.name, truncate = true, tone = if hidden then "muted" else nil },
						ui.spacer(),
						hidden and ui.icon { name = "eye-off", tone = "muted", size = "small" },
					})
				end)
			end,
		},
	}
end

local function reason(m: any): Element
	local node = m.selected
	local path = {}
	local parent = node.parent
	while parent do
		table.insert(path, 1, parent.name)
		parent = parent.parent
	end
	local blocker = node.blocker
	local why
	if blocker and blocker ~= node then
		why = `Hidden by {blocker.name}. `
	elseif blocker then
		why = "Hidden. "
	else
		why = "Visible. "
	end
	local p = (blocker or node).draw
	if not p.visible then
		why ..= "Visibility is off."
	elseif blocker then
		why ..= `Preview is {m.width} pt wide. Needs at least {p.minimum} pt.`
	elseif p.minimum > 0 then
		why ..= `{m.width} pt meets the {p.minimum} pt minimum.`
	else
		why ..= "No minimum width."
	end
	local container = if node.kind == "stack" then node else node.parent
	local layout
	if container then
		local rule = container.draw
		local flow = if rule.flow == "row" then "wrapping row" else "column"
		layout = `{container.name} · {flow} · {rule.gap} pt gap · {rule.padding} pt padding`
	end
	return ui.column {
		style = { gap = 6 }, shrink = false,
		ui.text { if #path == 0 then "Root" else table.concat(path, "  /  "), size = "small", tone = "muted", wrap = true },
		ui.row {
			align = "center", gap = "small", ui.icon { name = icons[node.kind], tone = "accent" },
			ui.text { node.name, size = "large", weight = "semibold", truncate = true },
		},
		ui.text { `{node.kind}  ·  #{node.id}`, tone = "muted", size = "small" },
		ui.column {
			style = { background = if blocker then "warning/10" else "accent/8", radius = 8, padding = 10, gap = 6 },
			ui.text { why, size = "small", wrap = true },
			layout and ui.text { layout, size = "small", tone = "muted", wrap = true },
			blocker and blocker ~= node and ui.button {
				`Inspect {blocker.name}`, small = true, variant = "outline", msg = { pick = blocker.id },
			},
		},
	}
end

local function display(key: string, value: any): string
	if key == "visible" then return if value then "On" else "Off" end
	if key == "minimum" and value == 0 then return "None" end
	if type(value) == "number" then return `{value} pt` end
	return string.upper(string.sub(value, 1, 1)) .. string.sub(value, 2)
end

local function properties(node: any, before: boolean): Element
	local rows: { Element } = {}
	for _, field in node.fields do
		local key = field.key
		local choices: { Element } = {}
		for _, value in field.choices do
			local label = display(key, value)
			table.insert(choices, ui.row {
				class = "inspect-choice", selected = node.current[key] == value,
				msg = { edit = node.id, key = key, value = value }, accessibility_label = `{field.label} · {label}`,
				ui.text { if type(value) == "number" and label ~= "None" then tostring(value) else label, size = "small" },
			})
		end
		table.insert(rows, ui.column {
			style = { gap = 5 },
			ui.text {
				if type(field.choices[1]) == "number" then `{field.label} (pt)` else field.label,
				size = "small", weight = "medium",
			},
			ui.row { wrap = true, style = { gap = 4 }, table.unpack(choices) },
		})
	end
	return ui.column {
		shrink = false, style = { gap = 12 },
		ui.text { if before then "After properties" else "Properties", weight = "semibold" },
		table.unpack(rows),
	}
end

local function changes(m: any): Element
	local rows: { Element } = {}
	for _, change in m.changes do
		local node = m.nodes[change.id]
		local title = `{node.name} · {change.label}`
		local from, to = display(change.key, change.before), display(change.key, change.after)
		table.insert(rows, ui.row {
			align = "center", gap = "small",
			ui.column {
				grow = true, msg = { pick = node.id }, gap = "none", accessibility_label = `Review {title}`,
				ui.text { title, size = "small", truncate = true },
				ui.text { `{from} → {to}`, tone = "accent", size = "small" },
			},
			ui.button {
				icon = "undo-2", small = true, variant = "ghost", tooltip = `Revert {title}`,
				msg = { edit = node.id, key = change.key, revert = true },
			},
		})
	end
	return ui.column {
		shrink = false, gap = "small",
		ui.text { `Changes · {#rows}`, weight = "semibold" },
		#rows == 0 and ui.text { "Matches the original layout.", tone = "muted", size = "small" },
		table.unpack(rows),
	}
end

local function build(props: Props, state: any): Element
	local m = model.read(props, state)
	if m.problem then return ui.text { m.problem, tone = "danger", wrap = true } end
	local compact, narrow = state.compact == true, state.narrow == true
	local panel: (StackProps) -> Element = if narrow then ui.column else ui.row
	return ui.column {
		grow = true, gap = "none",
		ui.row {
			shrink = false, wrap = true, align = "center", style = { padding = 12, gap = 8, border = "bottom", border_color = "border" },
			ui.icon { name = "scan-eye", tone = "accent" },
			ui.text { props.title or "UI inspector", weight = "semibold", truncate = true },
			ui.spacer(),
			segmented {
				small = true, selected = if state.before then "Before" else "After",
				options = { { label = "Before", msg = { before = true } }, { label = "After", msg = { before = false } } },
			},
			ui.button {
				"Undo", icon = "undo-2", variant = "ghost", small = true, msg = { history = "undo" },
				disabled = #m.layout.past == 0,
			},
			ui.button {
				"Redo", icon = "redo-2", variant = "ghost", small = true, msg = { history = "redo" },
				disabled = #m.layout.future == 0,
			},
		},
		panel {
			grow = true, gap = "none", scroll = if narrow then "y" else nil,
			not compact and layers(m, false),
			preview {
				narrow = narrow, root = m.order[1], selected = m.selected.id,
				width = m.width, widths = model.widths, before = state.before,
				events = props.events, interact = props.events and state.interact,
				values = if type(props.values) == "table" then props.values else {},
			},
			ui.column {
				width = if narrow then nil else 284, scroll = if narrow then nil else "y",
				shrink = false, gap = "none",
				compact and layers(m, true),
				ui.column {
					shrink = false, style = { gap = 14, padding = 14 },
					reason(m), ui.divider(), properties(m.selected, state.before == true), ui.divider(), changes(m),
				},
			},
		},
		ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
	}
end

return component {
	title = "UI Inspector",
	category = "Simple",
	guarded = "alone",
	icon = "scan-eye",
	description = "Pick a layer in a working preview, explain visibility and edit layout with a reversible diff.",
	when = "For public UI models in generated Simple windows. See apps/simple/inspector.md for the schema and parent events.",
	props = {
		["id"] = "stable instance name for local edits and history",
		["title"] = "optional toolbar heading",
		["root"] = "declared tree of { id, name?, kind, visible?, minimum? }. A stack has children, flow, gap, padding and fill. Leaves have label and kind text, input, toggle or button.",
		["selected"] = "initial layer id, defaults to the root",
		["width"] = "initial preview width in points, 220, 280 (default), 360 or 440",
		["events"] = "true enables Use mode to send { inspector, action, kind, value? } only to the parent",
		["values"] = "public input strings and toggle booleans keyed by layer id, controlled by the parent",
	},
	styles = {
		[".inspect-layer"] = { radius = 6, size = "small" },
		[".inspect-layer:hover"] = { background = "list-hover" },
		[".inspect-layer:selected"] = { background = "accent/12", color = "accent", weight = "medium" },
		[".inspect-choice"] = { radius = 6, padding = { 4, 8 }, background = "secondary/60" },
		[".inspect-choice:hover"] = { background = "secondary" },
		[".inspect-choice:selected"] = { background = "accent/14", color = "accent", weight = "medium" },
	},
	example = {
		id = "sample", selected = "date",
		root = { id = "card", kind = "stack", padding = 12, children = {
			{ id = "event", kind = "text", label = "Field notes", size = "title" },
			{ id = "date", kind = "text", label = "Friday", minimum = 320 },
		} },
	},
	init = function(previous: any)
		local state = previous or {}
		state.interact, state.before, state.compact, state.narrow = false, false, false, false
		return state
	end,
	update = model.update,
	build = build,
}
