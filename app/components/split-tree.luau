-- A binary tree of resizable split panes (`row` / `column` splits down to
-- leaves), with built-in modifier-gated drag-and-drop (Cmd on macOS, Ctrl
-- elsewhere) so users can move panes from anywhere inside a pane — including
-- over a live terminal, chat or editor — without fighting text selection.
-- Drop near an edge (left/right/top/bottom) to re-split, or on the center to
-- swap; `drop_target` + `drop_zone` draws the live translucent target highlight.

export type TreeNode = {
	id: string,
	-- `"row"` (horizontal split) or `"column"` (vertical split); anything else
	-- is treated as a leaf pane.
	kind: string?,
	title: string?,
	a: TreeNode?,
	b: TreeNode?,
}

type Props = {
	root: TreeNode,
	-- Rendered elements by leaf id (plain table, works in previews and mods).
	panes: { [string]: any }?,
	-- Optional builder callback called per leaf when `panes` does not hold it.
	render: ((leaf: TreeNode) -> any)?,
	-- Optional compact drag chip label by leaf id (falls back to `leaf.title` or `leaf.id`).
	labels: { [string]: string }?,
	zoomed: string?,
	min_width: number?,
	min_height: number?,
	divider: boolean?,
	-- Modifier that arms whole-pane drag: `"secondary"` (default: Cmd on macOS,
	-- Ctrl elsewhere), `"cmd"`, `"alt"`, `"ctrl"`, `"shift"`, or `false` to disable.
	carry_on: (string | boolean)?,
	-- Message sent when a pane drag ends (`drop`, `outside` or `cancel`).
	carry_end: any,
	-- Message key (string) or table template sent by each leaf's `accept`,
	-- with `target = leaf.id` merged in; or a function `(leaf) -> msg`.
	accept: any,
	-- Optional scope tag included in each carried payload (`{ pane = leaf.id, scope = scope }`)
	-- so targets can reject drops from other trees or workspaces.
	scope: string?,
	-- Active drop preview: either a leaf id + zone (`left`, `right`, `top`, `bottom`, `center`),
	-- or a tree-wide normalized `drop_area` rectangle showing the exact post-drop bounds.
	drop_target: string?,
	drop_zone: string?,
	drop_area: Area?,
	-- Subtle frame highlight while the move modifier is held (e.g. `app.modifiers.secondary`).
	movable: boolean?,
	to: string?,
	height: number?,
}

local DROP_AREAS: { [string]: Area } = {
	left = { left = 0, top = 0, width = 0.5, height = 1 },
	right = { left = 0.5, top = 0, width = 0.5, height = 1 },
	top = { left = 0, top = 0, width = 1, height = 0.5 },
	bottom = { left = 0, top = 0.5, width = 1, height = 0.5 },
	center = { left = 0, top = 0, width = 1, height = 1 },
}

local function find_leaf(node: TreeNode, id: string): TreeNode?
	if node.kind ~= "row" and node.kind ~= "column" then
		return if node.id == id then node else nil
	end
	local left = if node.a then find_leaf(node.a, id) else nil
	if left then
		return left
	end
	return if node.b then find_leaf(node.b, id) else nil
end

local function accept_for(spec: any, leaf: TreeNode, scope: string?): any
	if spec == nil then
		return nil
	end
	if type(spec) == "function" then
		local make: (TreeNode) -> any = spec
		return make(leaf)
	end
	if type(spec) == "table" then
		local copy = table.clone(spec)
		copy.target = leaf.id
		if scope ~= nil and copy.scope == nil then
			copy.scope = scope
		end
		return copy
	end
	return { action = spec, target = leaf.id, scope = scope }
end

return component {
	title = "Split tree",
	category = "Layout",
	icon = "layout-grid",
	description = "Resizable binary split tree of panes with modifier-gated drag-to-move (Cmd-drag over any pane, including terminals) and 5-zone drop preview.",
	when = "A tiled workspace of movable panes — Ghostty terminals, agent chats, diffs, browsers — where users split, zoom and rearrange panes with Cmd-drag. For a fixed sidebar + main + inspector layout use `split-view`; for a single pane's chrome use `pane-frame`.",
	props = {
		["root"] = "binary tree `{ id, kind = 'row' | 'column' | 'leaf', a?, b?, title? }`",
		["panes"] = "map of leaf `id` -> element to draw inside each leaf",
		["render"] = "optional `(leaf) -> Element` builder for leaves not in `panes`",
		["labels"] = "optional map of leaf `id` -> compact drag chip text",
		["zoomed"] = "leaf `id` shown full-bleed instead of the full tree",
		["min_width"] = "minimum width in pixels for horizontal splits (default 160)",
		["min_height"] = "minimum height in pixels for vertical splits (default 90)",
		["divider"] = "false hides hairlines until hovered (default true)",
		["carry_on"] = "modifier key gating whole-pane drag (`secondary` default, `cmd`, `alt`, `ctrl`, `shift`, or `false`)",
		["carry_end"] = "msg sent when a pane drag finishes (`drop`, `outside`, `cancel`)",
		["accept"] = "string, table template, or `(leaf) -> msg` for each leaf's `accept` drop handler",
		["scope"] = "optional scope tag added to carried payloads so targets can ignore foreign drags",
		["drop_target"] = "leaf `id` currently hovered by a carried pane",
		["drop_zone"] = "highlighted zone on `drop_target`: `left`, `right`, `top`, `bottom`, or `center`",
		["drop_area"] = "optional tree-wide normalized `{ left, top, width, height }` drop preview overlay",
		["movable"] = "highlights leaves while the move modifier is held (`app.modifiers.secondary`)",
		["to"] = "mod to send `accept` and `carry_end` msgs to",
		["height"] = "fixed height in pixels; leave unset to grow",
	},
	styles = {
		[".split-tree-leaf"] = { border = "all", border_color = "background/0", radius = 8, gap = 0 },
		[".split-tree-movable"] = { border_color = "accent/45" },
		[".split-tree-drop"] = { background = "accent/16", border = "all", border_color = "accent", radius = 8 },
	},
	usage = [[local split_tree = use "split-tree"

split_tree {
	root = state.root,
	panes = panes,
	zoomed = state.zoom,
	carry_on = "secondary",
	accept = "pane_drop",
	drop_target = state.drop and state.drop.target,
	drop_zone = state.drop and state.drop.zone,
	movable = app.modifiers.secondary,
}]],
	example = {
		height = 240,
		root = {
			id = "s1",
			kind = "row",
			a = { id = "a", kind = "leaf", title = "zsh ~" },
			b = {
				id = "s2",
				kind = "column",
				a = { id = "b", kind = "leaf", title = "claude" },
				b = { id = "c", kind = "leaf", title = "cargo test" },
			},
		},
		panes = {
			a = ui.column { grow = true, padding = "normal", surface = "secondary", ui.text { "zsh ~", weight = "medium" }, ui.text { "Hold ⌘ and drag any pane", size = "small", tone = "muted" } },
			b = ui.column { grow = true, padding = "normal", surface = "secondary", ui.text { "claude", weight = "medium" }, ui.text { "Working on split-tree…", size = "small", tone = "muted" } },
			c = ui.column { grow = true, padding = "normal", surface = "secondary", ui.text { "cargo test", weight = "medium" }, ui.text { "ok. 536 passed", size = "small", tone = "success" } },
		},
	},

	build = function(props: Props)
		local min_w = props.min_width or 160
		local min_h = props.min_height or 90
		local divider = props.divider ~= false
		local carry_on: string? = if props.carry_on == false
			then nil
			elseif type(props.carry_on) == "string" then props.carry_on
			else "secondary"

		local function draw_leaf(leaf: TreeNode): Element
			local body = if props.panes and props.panes[leaf.id] ~= nil
				then props.panes[leaf.id]
				elseif props.render then props.render(leaf)
				else ui.column { grow = true }
			local label = if props.labels and props.labels[leaf.id]
				then props.labels[leaf.id]
				else (leaf.title or leaf.id)
			local area = if props.drop_area == nil and props.drop_target == leaf.id and props.drop_zone
				then DROP_AREAS[props.drop_zone]
				else nil
			local classes = if props.movable
				then { "split-tree-leaf", "split-tree-movable" }
				else "split-tree-leaf"
			local accept_msg = accept_for(props.accept, leaf, props.scope)
			local sends = accept_msg ~= nil or (carry_on ~= nil and props.carry_end ~= nil)
			local carried_data = if carry_on ~= nil
				then { pane = leaf.id, scope = props.scope }
				else nil
			return ui.column {
				class = classes,
				grow = true,
				gap = "none",
				carry = carried_data,
				carry_on = carry_on :: any,
				carry_label = if carry_on ~= nil then label else nil,
				carry_end = if carry_on ~= nil then props.carry_end else nil,
				accept = accept_msg,
				to = if sends then props.to else nil,
				body,
				area and ui.row { class = "split-tree-drop", area = area },
			}
		end

		local function draw(node: TreeNode): Element
			local a, b = node.a, node.b
			if node.kind == "row" and a and b then
				return ui.hsplit {
					id = node.id,
					divider = divider,
					ui.pane { min = min_w, draw(a) },
					ui.pane { min = min_w, draw(b) },
				}
			elseif node.kind == "column" and a and b then
				return ui.vsplit {
					id = node.id,
					divider = divider,
					ui.pane { min = min_h, draw(a) },
					ui.pane { min = min_h, draw(b) },
				}
			end
			return draw_leaf(node)
		end

		local target = if props.zoomed then find_leaf(props.root, props.zoomed) else nil
		local tree = draw(target or props.root)
		local overlay = props.drop_area and ui.row { class = "split-tree-drop", area = props.drop_area }
		if props.height then
			return ui.column { height = props.height, gap = "none", tree, overlay or false }
		end
		if overlay then
			return ui.column { grow = true, gap = "none", tree, overlay }
		end
		return tree
	end,
}
