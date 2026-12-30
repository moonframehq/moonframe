-- Render the public tree directly. Picking changes the destination of a
-- click. The input is read-only while picking, even if it held focus.
local checkbox = use "checkbox"
local segmented = use "segmented"

local fills: any = { muted = "secondary", tint = "accent/10" }

local function draw(node: any, props: any): Element
	local id, p = node.id, node.draw
	local picking = not props.interact
	local pick = if picking then { pick = id } else nil
	local action = pick or { action = id }
	local label = if picking then `Inspect {node.name}` else nil
	local value = props.values[id]
	local children: { Element } = {}
	local horizontal = p.flow == "row"
	if node.kind == "stack" then
		for _, child in node.children do
			if not child.blocker then table.insert(children, draw(child, props)) end
		end
		if #children == 0 then table.insert(children, ui.row { height = 14 }) end
	elseif node.kind == "text" then
		table.insert(children, ui.text {
			node.label, size = p.size, weight = p.weight, tone = p.tone, wrap = true,
		})
	elseif node.kind == "button" then
		table.insert(children, ui.button {
			node.label, variant = p.variant, msg = action, accessibility_label = label,
		})
	elseif node.kind == "toggle" then
		table.insert(children, checkbox { label = node.label, checked = value == true, msg = action })
	elseif node.kind == "input" then
		table.insert(children, ui.input {
			id = `field-{id}`, placeholder = node.label, value = if type(value) == "string" then value else "",
			change = if picking then nil else action, disabled = picking,
		})
	end
	-- Highlight without moving the selected node or its siblings.
	if props.selected == id then
		table.insert(children, ui.row {
			float = "fill", style = { border = "all", border_color = "accent", radius = 5, background = "accent/6" },
		})
	end
	local stack: (StackProps) -> Element = if horizontal then ui.row else ui.column
	return stack {
		key = id, msg = pick, accessibility_label = label, cursor = if picking then "pointer" else nil,
		wrap = horizontal, align = if horizontal then "center" else "stretch",
		style = { gap = p.gap or 0, padding = p.padding or 0, background = fills[p.fill], radius = 8 },
		table.unpack(children),
	}
end

return component {
	title = "Inspector Preview",
	category = "Simple",
	icon = "panel-top",
	description = "A width-controlled preview of a declared UI tree.",
	when = "Internal to ui-inspector.",
	props = {},
	styles = {
		[".inspect-page"] = { background = "card", radius = 10, shadow = "0 3px 14px #00000014" },
	},
	example = { preview = true },
	build = function(props: any)
		if props.preview then return ui.text "Inspector preview" end
		local options = {}
		for _, width in props.widths do
			table.insert(options, { label = tostring(width), msg = { width = width }, tooltip = `Preview at {width} pt` })
		end
		local root = props.root
		return ui.column {
			grow = not props.narrow, width = if props.narrow then nil else 0, shrink = false, style = { padding = 14, gap = 14, background = "secondary/50" },
			ui.row {
				wrap = true, align = "center", gap = "small",
				ui.text { if props.before then "Before" else "Preview", weight = "semibold" },
				ui.spacer(),
				props.events and segmented {
					small = true, selected = if props.interact then "Use" else "Pick",
					options = {
						{ label = "Pick", icon = "mouse-pointer-2", msg = { interact = false } },
						{ label = "Use", icon = "play", msg = { interact = true } },
					},
				},
			},
			ui.row {
				align = "center", gap = "small", wrap = true,
				segmented { options = options, selected = tostring(props.width), small = true },
				ui.text { "pt", tone = "muted", size = "small" },
			},
			ui.text {
				if props.interact then "Try the controls. Pick a layer to inspect it."
				else "Click a layer here or in the tree to inspect it.",
				tone = "muted", size = "small", wrap = true,
			},
			ui.column {
				grow = not props.narrow, scroll = if props.narrow then nil else "y",
				scroll_to = if props.narrow then nil else props.selected,
				ui.row {
					scroll = "x", shrink = false, style = { padding = { 12, 0 } },
					ui.spacer(),
					ui.column {
						width = props.width, shrink = false, class = "inspect-page",
						if root.blocker then ui.text { "Root hidden", tone = "muted" } else draw(root, props),
					},
					ui.spacer(),
				},
			},
		}
	end,
}
