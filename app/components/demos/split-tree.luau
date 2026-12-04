-- Interactive split tree: hold Cmd (Ctrl on Linux/Windows) and drag any pane
-- from anywhere inside it — or drag a pane's header directly — onto another
-- pane's edge to re-split or onto its center to swap.
local split_tree = use "split-tree"
local pane_frame = use "pane-frame"

type Leaf = { id: string, kind: string, title: string, icon: string, status: string?, lines: { string } }
type Node = { id: string, kind: string, a: Node?, b: Node?, title: string?, icon: string?, status: string?, lines: { string }? }
type Drop = { target: string, zone: string }

type State = {
	root: Node,
	focus: string,
	zoom: string?,
	drop: Drop?,
	made: number,
	note: string?,
}

local function zone_at(x: number, y: number): string
	local edge = 0.28
	local dl, dr, dt, db = x, 1 - x, y, 1 - y
	local best = math.min(dl, dr, dt, db)
	if best >= edge then
		return "center"
	elseif best == dl then
		return "left"
	elseif best == dr then
		return "right"
	elseif best == dt then
		return "top"
	end
	return "bottom"
end

local function find_leaf(node: Node, id: string): Node?
	if node.kind ~= "row" and node.kind ~= "column" then
		return if node.id == id then node else nil
	end
	return (if node.a then find_leaf(node.a, id) else nil) or (if node.b then find_leaf(node.b, id) else nil)
end

local function replace(node: Node, id: string, swap: (Node) -> Node?): Node?
	if node.kind ~= "row" and node.kind ~= "column" then
		return if node.id == id then swap(node) else node
	end
	local a = if node.a then replace(node.a, id, swap) else nil
	local b = if node.b then replace(node.b, id, swap) else nil
	if not a then
		return b
	elseif not b then
		return a
	end
	return { id = node.id, kind = node.kind, a = a, b = b }
end

local function collect_leaves(node: Node, into: { Node })
	if node.kind ~= "row" and node.kind ~= "column" then
		table.insert(into, node)
	else
		if node.a then
			collect_leaves(node.a, into)
		end
		if node.b then
			collect_leaves(node.b, into)
		end
	end
end

local function move_pane(state: State, source_id: string, target_id: string, zone: string)
	if source_id == target_id then
		return
	end
	local source = find_leaf(state.root, source_id)
	local target = find_leaf(state.root, target_id)
	if not source or not target then
		return
	end
	if zone == "center" then
		local function swap_both(node: Node): Node
			if node.kind ~= "row" and node.kind ~= "column" then
				if node.id == source_id then
					return target
				elseif node.id == target_id then
					return source
				end
				return node
			end
			return {
				id = node.id,
				kind = node.kind,
				a = if node.a then swap_both(node.a) else nil,
				b = if node.b then swap_both(node.b) else nil,
			}
		end
		state.root = swap_both(state.root)
	else
		local without = replace(state.root, source_id, function()
			return nil
		end)
		if not without then
			return
		end
		state.made += 1
		local split_kind = if zone == "left" or zone == "right" then "row" else "column"
		local first = if zone == "left" or zone == "top" then source else target
		local second = if zone == "left" or zone == "top" then target else source
		local next_root = replace(without, target_id, function()
			return { id = `s{state.made}`, kind = split_kind, a = first, b = second }
		end)
		if next_root then
			state.root = next_root
		end
	end
	state.focus = source_id
	state.zoom = nil
	state.note = `Moved {source.title or source_id} → {zone} of {target.title or target_id}`
end

local function initial(): State
	return {
		root = {
			id = "s1",
			kind = "row",
			a = {
				id = "p1",
				kind = "leaf",
				title = "zsh ~",
				icon = "square-terminal",
				lines = { "Last login: Thu Dec 3", "~/moonframe ›" },
			},
			b = {
				id = "s2",
				kind = "column",
				a = {
					id = "p2",
					kind = "leaf",
					title = "claude",
					icon = "agent-claude",
					status = "working",
					lines = { "Adding Cmd-drag to split-tree…", "Running cargo test" },
				},
				b = {
					id = "p3",
					kind = "leaf",
					title = "cargo test",
					icon = "terminal",
					status = "done",
					lines = { "test result: ok. 536 passed" },
				},
			},
		},
		focus = "p1",
		zoom = nil,
		drop = nil,
		made = 3,
		note = "Hold ⌘ and drag any pane (or drag its header) to swap or re-split.",
	}
end

local SCOPE = "demo:split-tree"

return mod<<State>> {
	init = function(previous)
		return previous or initial()
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.action == "pane_drop" then
			local carried = msg.carry
			local foreign = msg.other_window
				or (msg.from ~= nil and msg.from ~= SCOPE)
				or type(carried) ~= "table"
				or carried.scope ~= SCOPE
			local source_id = if not foreign then carried.pane else nil
			local target_id = msg.target
			if msg.phase == "leave" then
				if state.drop and state.drop.target == target_id then
					state.drop = nil
				end
			elseif msg.phase == "over" then
				if source_id and source_id ~= target_id then
					state.drop = { target = target_id, zone = zone_at(msg.x or 0.5, msg.y or 0.5) }
				else
					state.drop = nil
				end
			elseif msg.phase == "drop" then
				state.drop = nil
				if source_id and target_id then
					move_pane(state, source_id, target_id, zone_at(msg.x or 0.5, msg.y or 0.5))
				end
			end
		elseif msg.action == "carry_end" then
			state.drop = nil
			if msg.phase == "outside" then
				state.note = "Dropped outside panes — ready to float or tear off into a new tab."
			elseif msg.phase == "cancel" then
				state.note = "Move cancelled."
			end
		elseif msg.focus then
			state.focus = msg.focus
		elseif msg.zoom then
			state.zoom = if state.zoom == msg.zoom then nil else msg.zoom
			state.focus = msg.zoom
		elseif msg.split and msg.at then
			local leaves = {}
			collect_leaves(state.root, leaves)
			if #leaves < 6 then
				state.made += 1
				local id = `p{state.made}`
				local leaf: Node = {
					id = id,
					kind = "leaf",
					title = `zsh #{state.made}`,
					icon = "square-terminal",
					lines = { `~/moonframe ({id}) ›` },
				}
				state.made += 1
				local next_root = replace(state.root, msg.at, function(existing)
					return { id = `s{state.made}`, kind = msg.split, a = existing, b = leaf }
				end)
				if next_root then
					state.root = next_root
					state.focus = id
					state.zoom = nil
				end
			end
		elseif msg.close then
			local leaves = {}
			collect_leaves(state.root, leaves)
			if #leaves > 1 then
				local next_root = replace(state.root, msg.close, function()
					return nil
				end)
				if next_root then
					state.root = next_root
					state.zoom = nil
					if state.focus == msg.close then
						local remaining = {}
						collect_leaves(next_root, remaining)
						state.focus = remaining[1].id
					end
				end
			end
		end
	end,

	view = function(state, app)
		local movable = app.modifiers.secondary
		local leaves = {}
		collect_leaves(state.root, leaves)
		local panes: { [string]: any } = {}
		for _, leaf in leaves do
			local lines: { Element } = {}
			for i, line in leaf.lines or {} do
				lines[i] = ui.text { line, size = "small", tone = if i == 1 then "normal" else "muted" }
			end
			panes[leaf.id] = pane_frame {
				title = leaf.title or leaf.id,
				icon = leaf.icon,
				status = leaf.status,
				focused = state.focus == leaf.id,
				zoomed = state.zoom == leaf.id,
				movable = movable,
				carry = { pane = leaf.id, scope = SCOPE },
				carry_label = leaf.title or leaf.id,
				carry_end = { action = "carry_end" },
				focus = { focus = leaf.id },
				split_right = { split = "row", at = leaf.id },
				split_down = { split = "column", at = leaf.id },
				zoom = { zoom = leaf.id },
				close = if #leaves > 1 then { close = leaf.id } else nil,
				table.unpack(lines),
			}
		end
		return ui.column {
			gap = "small",
			ui.row {
				align = "center",
				justify = "between",
				ui.text { state.note or "", size = "small", tone = "muted" },
				movable and ui.badge { "⌘ Move mode", tone = "accent" },
			},
			split_tree {
				height = 340,
				root = state.root,
				panes = panes,
				zoomed = state.zoom,
				carry_on = "secondary",
				carry_end = { action = "carry_end" },
				accept = "pane_drop",
				scope = SCOPE,
				drop_target = state.drop and state.drop.target,
				drop_zone = state.drop and state.drop.zone,
				movable = movable,
			},
		}
	end,
}
