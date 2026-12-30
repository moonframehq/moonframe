-- Stateless so even closures and virtual list rows run in the window's VM.
-- The window owns both the layout and each child's independent document.
local model: any = use "desktop-workspace-model" {}

type Pane = { id: string, title: string?, icon: IconName?, read: { string }?, view: (Element | ((context: any) -> Element))? }
type Props = {
	id: string, state: any, mac: boolean?, panes: { Pane }, render: ((context: any) -> Element)?,
	objects: { [string]: { revision: number, value: any } }?,
	actions: { [string]: { from: string, object: string, target: string } }?,
}

local function shortcuts(p: Props, id: string): Keys
	local keys: Keys = {
		-- keep-sorted start
		["secondary-alt-enter"] = { desktop = p.id, op = "zoom", pane = id },
		["secondary-alt-j"] = { desktop = p.id, op = "next", pane = id },
		["secondary-alt-k"] = { desktop = p.id, op = "previous", pane = id },
		["secondary-alt-s"] = { desktop = p.id, op = "split", pane = id },
		["secondary-alt-t"] = { desktop = p.id, op = "tile", pane = id },
		["secondary-alt-u"] = { desktop = p.id, op = "hide", pane = id },
		-- keep-sorted end
	}
	for i, pane in p.panes do
		keys[`secondary-alt-{i}`] = { desktop = p.id, op = "show", pane = pane.id }
	end
	return keys
end

local function toolbar(p: Props, d: any, keys: Keys, prefix: string): Element
	local tabs: { Element } = {}
	for i, pane in p.panes do
		local title = pane.title or pane.id
		local hidden = not table.find(d.open, pane.id)
		local label = if hidden then `Show {title}` else `Switch to {title}`
		table.insert(tabs, ui.row { key = pane.id, shrink = false,
			ui.button {
				title, icon = if hidden then "eye-off" else pane.icon,
				variant = if pane.id == d.focus then "primary" else "ghost", small = true,
				accessibility_label = label, tooltip = `{label}  {prefix}{i}`,
				msg = keys[`secondary-alt-{i}`],
			},
		})
	end
	return ui.row {
		align = "center", shrink = false, gap = "small", border = "bottom",
		style = { padding = { 7, 8 }, background = "sidebar" },
		ui.row { grow = true, width = 0, scroll = "x", scrollbar = false, scroll_to = d.focus, gap = "small", table.unpack(tabs) },
		not p.state.narrow and ui.button {
			label = "Split", icon = "columns-2", small = true, variant = if d.split and not p.state.maximized then "outline" else "ghost",
			accessibility_label = "Split", tooltip = `Split with first open pane  {prefix}S`, msg = keys["secondary-alt-s"],
		},
		not p.state.narrow and ui.button {
			label = "Tile", icon = "layout-grid", small = true, variant = if not d.split and not p.state.maximized then "outline" else "ghost",
			accessibility_label = "Tile", tooltip = `Tile all open panes  {prefix}T`, msg = keys["secondary-alt-t"],
		},
		ui.button {
			icon = "arrow-right", small = true, variant = "ghost", disabled = #d.open == 1,
			accessibility_label = "Next pane", tooltip = `Next pane  {prefix}J\nPrevious pane  {prefix}K`, msg = keys["secondary-alt-j"],
		},
	}
end

local function frame(p: Props, d: any, id: string, keys: Keys, prefix: string): Element
	local pane: Pane = d.byId[id]
	local title = pane.title or id
	local active = id == d.focus
	local zoom = if p.state.maximized then `Restore {title}` else `Maximize {title}`
	local objects, actions = {}, {}
	for _, name in pane.read or {} do
		local object = p.objects and p.objects[name]
		if object then objects[name] = object.value end
	end
	for name in p.actions or {} do actions[name] = model.offer(p, d, id, name) end
	local build = pane.view or p.render
	local body = if type(build) == "function" then build {
		id = id, focused = active, compact = d.compact == true,
		-- A field may already have the native caret before its first edit.
		keys = if active then keys else shortcuts(p, id), objects = objects, actions = actions,
	} elseif build then build else ui.text { "No view supplied", tone = "muted" }
	return ui.column {
		key = id, grow = true, gap = "none", style = { clip = true },
		ui.row {
			align = "center", shrink = false, gap = "small", border = "bottom",
			style = { padding = { 4, 8 }, background = if active then "secondary" else "card" },
			ui.row {
				align = "center", grow = true, gap = "small", height = 26,
				accessibility_label = `Focus {title}`, msg = { desktop = p.id, op = "show", pane = id },
				ui.column { width = 3, height = 15, style = { radius = 2, background = if active then "accent" else "border" } },
				ui.text { title, truncate = true, size = "small", weight = "semibold" },
			},
			(not d.compact or p.state.maximized) and ui.button {
				icon = if p.state.maximized then "minimize-2" else "maximize-2", small = true, variant = "ghost",
				accessibility_label = zoom, tooltip = if active then `{zoom}  {prefix}Enter` else zoom,
				msg = { desktop = p.id, op = "zoom", pane = id },
			},
			ui.button {
				icon = "minus", small = true, variant = "ghost", disabled = #d.open == 1,
				accessibility_label = `Hide {title}`, tooltip = if active then `Hide {title}  {prefix}U` else `Hide {title}`,
				msg = { desktop = p.id, op = "hide", pane = id },
			},
		},
		body,
	}
end

local function divide(p: Props, d: any, slot: number, children: { Element }): Element
	if #children == 1 then return children[1] end
	local saved = p.state[if d.split then "split" else "tile"]
	local record = saved and saved[tostring(slot)]
	local sizes = record and record.signature == d.signature and record.sizes
	local panes: { Element } = {}
	for i, child in children do
		table.insert(panes, ui.pane {
			gap = "none", min = if slot == 0 then 222 else 142,
			size = if sizes then sizes[i] else nil, child,
		})
	end
	local split: (SplitProps) -> Element = if slot == 0 then ui.hsplit else ui.vsplit
	return split {
		id = `{p.id}:{slot}:{d.signature}`,
		resize = { desktop = p.id, op = "resize", signature = d.signature, slot = slot },
		table.unpack(panes),
	}
end

return component {
	title = "Desktop Workspace", category = "Simple", icon = "panels-top-left",
	description = "One window with switchable, resizable live panes. Tile, split, maximize or hide them and pass selected data between views.",
	when = "Arrange independent views with their own state inside a generated window. See apps/simple/desktop.md.",
	props = {
		["id"] = "unique desktop id, 1–32 lowercase letters, digits, - or _",
		["state"] = "layout table owned by the window. Pass the same props to desktop-workspace-model.update(props, msg)",
		["mac"] = "show Mac shortcut hints",
		["panes"] = "one to six { id, title?, icon?, read?, view? } entries. view(context) builds only a visible pane",
		["render"] = "fallback builder with context.id, focused, compact, keys, objects and actions",
		["objects"] = "named { revision, value } objects. A builder receives values named by its read list",
		["actions"] = "named { from, object, target } routes. Use context.actions[name] as a button msg. update returns the accepted event",
	},
	usage = [[local desktop = use "desktop-workspace"
local model: any = use "desktop-workspace-model" {}
local function props(s: any)
	return { id = "desk", state = s.layout, panes = {
		{ id = "count", title = "Count", view = function() return ui.button { "Add", msg = "add" } end },
		{ id = "total", title = "Report", view = function() return ui.text(tostring(s.n)) end },
	} }
end
return mod<<any>> {
	init = function(previous) return previous or { layout = {}, n = 0 } end,
	update = function(s, msg)
		local p = props(s)
		if msg == "add" and model.focus(p, "count") then s.n += 1 else model.update(p, msg) end
	end,
	view = function(s) return desktop(props(s)) end,
}]],
	example = { id = "review", state = {}, panes = {
		{ id = "art", title = "Artwork", view = ui.text "Proof A" },
		{ id = "note", title = "Notes", view = ui.text "Keep the blue." },
	} },
	build = function(p: Props): Element
		local d = model.project(p)
		if d.error then return ui.text { d.error, tone = "warning" } end
		local keys = shortcuts(p, d.focus)
		local prefix = if p.mac then "⌘⌥" else "Ctrl+Alt+"
		local columns = {}
		for slot, column in d.columns do
			local children = {}
			for _, id in column do table.insert(children, frame(p, d, id, keys, prefix)) end
			table.insert(columns, divide(p, d, slot, children))
		end
		return ui.column {
			key = p.id, grow = true, gap = "none", keys = keys,
			toolbar(p, d, keys, prefix),
			divide(p, d, 0, columns),
			ui.column { float = "fill", scroll = "y", scrollbar = false, measure = { desktop = p.id, op = "measure" } },
		}
	end,
}
