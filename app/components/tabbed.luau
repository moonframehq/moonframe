-- A tab bar that keeps its own tabs: how many there are, which is selected,
-- and what each shows. A tab is data, never a file: a kind (a component or
-- mod that offers itself with a `tab` entry, listed in `app.kinds`) and the
-- props it was opened with. The + button opens a menu of kinds; each tab's
-- content is that component, or an instance of that mod, with its props.
-- A tab can also hold a split tree of panes: split via `{ split = "row" | "column" }`,
-- drag a tab onto any edge of the workspace to combine them into a split, or
-- hold Cmd (Ctrl on Linux/Windows) and drag any pane to swap, re-split, move
-- into another tab, or drop onto + to tear off into a new tab.
-- The tabs are saved and come back at the next launch; a terminal tab
-- starts a fresh shell in its folder, a browser tab reopens its page.
-- It is published on the topic `tabs/<id>` as it starts and at every change,
-- as { count, selected, title, tab } where `tab` is the selected tab's record.
-- With `show = "bar"` it draws only its strip (in a title bar, say) and a mod
-- draws the content from that topic with `tab-view` or `split-tree`; what the
-- content reports comes back on `tabs/<id>/report`, or straight to the strip
-- for what a shell does, which can name a command. A report with `exited = true`
-- (its shell ended, Ctrl-D in a terminal) closes that pane (and its tab when
-- it was the last pane). A terminal's tab is named after its shell's folder or
-- title, and a long command ending in a tab not on show, or a program's notice,
-- posts a notification. A tab not on show has a spinner while a command runs in
-- it, and a dot once it needs the user or a command ended there, until it is
-- shown.
-- Another mod opens a tab by publishing on `tabs/<id>/open`
-- { n, kind, props, title, id? }: a tab of that kind showing the same `path` is
-- selected instead of opened twice. `n` numbers the requests, so one heard
-- again (as a topic is, when the bar loads) opens nothing.

local tabs_strip = use "tabs"
local menu = use "menu"
local tab_view = use "tab-view"

type Pane = {
	id: string,
	-- "component:terminal" or "mod:explorer", as in `app.kinds`.
	kind: string,
	-- Set once the content reports one, such as a page's title.
	title: string?,
	-- The folder its shell is in, as far as the shell says.
	folder: string?,
	-- A command runs in its shell, as far as the shell says.
	running: boolean?,
	-- What happened while it was not on show: "blocked" or "done".
	attention: string?,
	props: { [string]: any },
}

type SplitNode = {
	id: string,
	kind: string,
	a: SplitNode?,
	b: SplitNode?,
}

type Tab = {
	id: string,
	kind: string,
	title: string?,
	folder: string?,
	running: boolean?,
	attention: string?,
	props: { [string]: any },
	-- Populated only when a tab holds 2+ split panes.
	root: SplitNode?,
	panes: { [string]: Pane }?,
	focus: string?,
	zoom: string?,
}

type Drop = {
	target: string,
	zone: string,
	area: Area?,
}

type State = {
	tabs: { Tab },
	selected: string?,
	-- Numbers new tabs' and panes' ids.
	next: number,
	-- The + menu is open.
	menu: boolean,
	-- The last `tabs/<id>/open` request handled, by its `n`.
	opened: number?,
	-- Last tabs whose shell exited in a row, each replaced by a new one.
	respawned: number?,
	-- Transient drag hover state (cleared on init/drop/carry_end).
	over_tab: string?,
	drop: Drop?,
}

type Props = {
	id: string?,
	-- The kind of the first tab, and of a new tab when nothing is open.
	start: string?,
	-- Kinds the + menu offers, by `kind`; all of `app.kinds` when unset.
	offer: { string }?,
	-- The strip's look, as `tabs` takes it; else the stylesheet's
	-- `looks.tabs`, else "classic".
	variant: string?,
	-- "bar" draws only the strip; the content is drawn elsewhere, from the
	-- `tabs/<id>` topic. "both" (the default) draws it under the strip.
	show: string?,
	-- Optional mod (e.g. `"editor"`) receiving the full selected tab directly
	-- so split panes and pane props never land on the shared `tabs/<id>` topic.
	viewer: string?,
}

-- What a tab's content reports. A browser sends its page; a shell sends
-- `exited`, or an `event` ("folder" with `path`, "title", "started",
-- "notice" with `body`, "finished" with `status` and `took_ms`).
type Report = {
	tab_report: string,
	exited: boolean?,
	event: string?,
	path: string?,
	title: string?,
	body: string?,
	status: number?,
	took_ms: number?,
	url: string?,
	loading: boolean?,
	back: boolean?,
	forward: boolean?,
}

-- A shell that dies as it starts must not be started again without end.
local MOST_RESPAWNED = 3
local MAX_PANES_PER_TAB = 8

local function bar_scope(props: Props?): string
	return `tabs:{(props and props.id) or "main"}`
end

local function coord(value: any): number
	return if type(value) == "number" and value == value then value else 0.5
end

local function zone_at(x: number, y: number, allow_center: boolean): string
	local dl, dr, dt, db = x, 1 - x, y, 1 - y
	local best = math.min(dl, dr, dt, db)
	if allow_center and best >= 0.24 then return "center" end
	return if best == dl then "left" elseif best == dr then "right" elseif best == dt then "top" else "bottom"
end

local function find(list: { any }, key: string, value: any): (any, number?)
	for index, item in list do
		if item[key] == value then
			return item, index
		end
	end
	return nil, nil
end

local function leaf_ids(node: SplitNode, into: { string })
	if node.kind ~= "row" and node.kind ~= "column" then
		table.insert(into, node.id)
		return
	end
	if node.a then leaf_ids(node.a, into) end
	if node.b then leaf_ids(node.b, into) end
end

local function all_leaf_ids(tab: Tab): { string }
	if not tab.root then
		return { tab.id }
	end
	local ids = {}
	leaf_ids(tab.root, ids)
	return ids
end

local function replace_node(node: SplitNode, id: string, swap: (SplitNode) -> SplitNode?): SplitNode?
	if node.kind ~= "row" and node.kind ~= "column" then
		return if node.id == id then swap(node) else node
	end
	local a = node.a and replace_node(node.a, id, swap)
	local b = node.b and replace_node(node.b, id, swap)
	if not a then return b end
	if not b then return a end
	return { id = node.id, kind = node.kind, a = a, b = b }
end

local function clone_pane(source: any): Pane
	return {
		id = source.id, kind = source.kind, title = source.title, folder = source.folder,
		running = source.running, attention = source.attention,
		props = if type(source.props) == "table" then table.clone(source.props) else {},
	}
end

local function ensure_split(tab: Tab)
	if not (tab.root and tab.panes) then
		tab.panes, tab.root, tab.focus = { [tab.id] = clone_pane(tab) }, { id = tab.id, kind = "leaf" }, tab.id
	end
end

local function sync_tab_summary(tab: Tab)
	if not tab.root or not tab.panes then
		return
	end
	local focused = (tab.focus and tab.panes[tab.focus]) or nil
	if not focused then
		local ids = all_leaf_ids(tab)
		focused = ids[1] and tab.panes[ids[1]] or nil
		tab.focus = focused and focused.id or nil
	end
	if focused then
		tab.title, tab.folder, tab.kind = focused.title, focused.folder, focused.kind
	end
	local running, attention: string? = false, nil
	for _, pane in tab.panes do
		if pane.running then running = true end
		if pane.attention == "blocked" then
			attention = "blocked"
		elseif pane.attention == "done" and attention == nil then
			attention = "done"
		end
	end
	tab.running, tab.attention = if running then true else nil, attention
end

-- Collapses a 1-leaf split tree back into a plain single-pane tab, preserving
-- the surviving pane's id so its terminal/browser stays live.
local function normalize_tab(state: State, tab: Tab)
	if not tab.root or not tab.panes then
		return
	end
	local ids = all_leaf_ids(tab)
	if #ids <= 1 then
		local sole, old_id = ids[1] and tab.panes[ids[1]] or nil, tab.id
		if sole then
			tab.id, tab.kind, tab.title, tab.folder = sole.id, sole.kind, sole.title, sole.folder
			tab.running, tab.attention, tab.props = sole.running, sole.attention, sole.props
		end
		tab.root, tab.panes, tab.focus, tab.zoom = nil, nil, nil, nil
		if state.selected == old_id then state.selected = tab.id end
		return
	end
	local kept: { [string]: Pane } = {}
	for _, id in ids do
		if tab.panes[id] then kept[id] = tab.panes[id] end
	end
	tab.panes = kept
	if not tab.focus or not kept[tab.focus] then tab.focus = ids[1] end
	if tab.zoom and not kept[tab.zoom] then tab.zoom = nil end
	-- If the pane whose id this tab inherited was closed or torn off, re-key
	-- the remaining split tab to a surviving pane id so a detached tab never
	-- collides with it.
	if not kept[tab.id] and tab.focus then
		local old_id = tab.id
		tab.id = tab.focus
		if state.selected == old_id then state.selected = tab.id end
	end
	sync_tab_summary(tab)
end

-- Finds the tab and pane record owning `pane_id`.
local function find_pane(state: State, pane_id: string): (Tab?, Pane?, number?)
	for index, tab in state.tabs do
		if tab.panes and tab.panes[pane_id] then return tab, tab.panes[pane_id], index end
		if not tab.root and tab.id == pane_id then return tab, tab :: any, index end
	end
	return nil, nil, nil
end

-- Puts the tab `id` on show, clearing its attention dot.
local function show_tab(state: State, id: string?)
	state.selected = id
	local shown: Tab? = find(state.tabs, "id", id)
	if not shown then return end
	shown.attention = nil
	if shown.panes then
		for _, pane in shown.panes do pane.attention = nil end
	end
end

local function fresh_id(state: State, props: Props?, prefix: string?): string
	local id = if prefix then `{prefix}-{state.next}` else `{(props and props.id) or "main"}-{state.next}`
	state.next += 1
	return id
end

local function open(state: State, props: Props, kind: string)
	local id = fresh_id(state, props, nil)
	table.insert(state.tabs, { id = id, kind = kind, props = {} })
	show_tab(state, id)
end

local function ensure_one(state: State, props: Props?)
	if props and props.start and #state.tabs == 0 then open(state, props, props.start) end
end

-- A tab another mod asked for: the open one of that kind, path and root
-- (the project a file is in), else a new one with those props.
local function open_asked(state: State, props: Props, asked: any)
	if type(asked) ~= "table" or type(asked.kind) ~= "string" or asked.n == state.opened then
		return false
	end
	state.opened = asked.n
	local wanted = type(asked.props) == "table" and asked.props or {}
	if wanted.path ~= nil then
		for _, tab in state.tabs do
			if tab.root and tab.panes then
				for id, pane in tab.panes do
					if pane.kind == asked.kind and pane.props.path == wanted.path and pane.props.root == wanted.root then
						tab.focus = id
						if tab.zoom and tab.zoom ~= id then tab.zoom = nil end
						sync_tab_summary(tab)
						show_tab(state, tab.id)
						return true
					end
				end
			elseif tab.kind == asked.kind and tab.props.path == wanted.path and tab.props.root == wanted.root then
				show_tab(state, tab.id)
				return true
			end
		end
	end
	open(state, props, asked.kind)
	local tab = state.tabs[#state.tabs]
	tab.props = table.clone(wanted)
	tab.title = asked.title
	-- The id it asked for, when no tab has it: what the app gives a tab
	-- `moonframe pane new` opens, to know its terminal.
	if type(asked.id) == "string" and asked.id ~= "" and not find(state.tabs, "id", asked.id) then
		tab.id = asked.id
		show_tab(state, asked.id)
	end
	return true
end

local function public_title(pane: any): string?
	if pane.kind == "component:terminal" or pane.kind == "component:ghostty-terminal" then return pane.folder end
	return pane.title
end

local function public_tab(tab: Tab?, private_viewer: boolean): any
	if not tab then return nil end
	local src: any = (tab.root and tab.panes and tab.focus and tab.panes[tab.focus]) or tab
	local out: { [string]: any } = { id = tab.id, kind = src.kind, title = public_title(src) }
	if private_viewer then return out end
	out.props = src.props
	if tab.root and tab.panes then
		local panes: { [string]: any } = {}
		for id, pane in tab.panes do
			panes[id] = { id = pane.id, kind = pane.kind, title = public_title(pane), props = pane.props }
		end
		out.root, out.panes, out.focus, out.zoom = tab.root, panes, tab.focus, tab.zoom
	end
	return out
end

-- Announces the selected tab: a trimmed public summary on `tabs/<id>`, plus
-- the full record directly to `props.viewer` when set so background panes and
-- pane props stay off the shared persisted topic.
local function reports(state: State, props: Props): { any }
	local selected = find(state.tabs, "id", state.selected)
	local viewer = if type(props.viewer) == "string" and props.viewer ~= "" then props.viewer else nil
	local pub = public_tab(selected, viewer ~= nil)
	local effects: { any } = {
		{ to = `topic:tabs/{props.id or "main"}`, msg = { count = #state.tabs, selected = state.selected, title = pub and pub.title, tab = pub, private = if viewer then true else nil } },
	}
	if viewer then
		table.insert(effects, { to = viewer, msg = { tabs_view = { count = #state.tabs, selected = state.selected, title = selected and selected.title, tab = selected } } })
	end
	return effects
end

-- Closes the tab `id`, selecting its neighbour if it was selected.
local function close(state: State, id: string)
	local _, index = find(state.tabs, "id", id)
	if index then
		table.remove(state.tabs, index)
		if state.selected == id then
			local neighbour = state.tabs[math.min(index, #state.tabs)]
			show_tab(state, neighbour and neighbour.id)
		end
	end
end

-- Wraps `target_id` inside `root` with `inserted` on `zone` ("left"|"right"|"top"|"bottom"|"center").
local function insert_split(state: State, props: Props, root: SplitNode, target_id: string, inserted: SplitNode, zone: string): SplitNode?
	local dir = if zone == "top" or zone == "bottom" then "column" else "row"
	local before = zone == "left" or zone == "top"
	local split_id = fresh_id(state, props, "s")
	return replace_node(root, target_id, function(existing)
		return { id = split_id, kind = dir, a = if before then inserted else existing, b = if before then existing else inserted }
	end)
end

-- Splits `at` (or the focused pane) of the selected tab into `dir` ("row" | "column").
local function split_pane(state: State, props: Props, dir: string, at: string?, kind_opt: string?): boolean
	if dir ~= "row" and dir ~= "column" then return false end
	local tab: Tab? = find(state.tabs, "id", state.selected)
	if not tab or #all_leaf_ids(tab) >= MAX_PANES_PER_TAB then return false end
	ensure_split(tab)
	local panes = tab.panes :: { [string]: Pane }
	local target_id = if type(at) == "string" and panes[at] then at else (tab.focus or tab.id)
	local base = panes[target_id]
	if not base then return false end
	local new_id = fresh_id(state, props, nil)
	local new_props: { [string]: any } = if base.props and base.props.cwd ~= nil then { cwd = base.props.cwd } else {}
	local kind = if type(kind_opt) == "string" and kind_opt ~= "" then kind_opt else (base.kind or props.start or "component:terminal")
	panes[new_id] = { id = new_id, kind = kind, props = new_props }
	local next_root = insert_split(state, props, tab.root :: SplitNode, target_id, { id = new_id, kind = "leaf" }, if dir == "row" then "right" else "bottom")
	if not next_root then return false end
	tab.root, tab.focus, tab.zoom = next_root, new_id, nil
	sync_tab_summary(tab)
	return true
end

-- Closes one pane inside its tab (collapsing to single-pane or closing the tab).
local function close_pane(state: State, pane_id: string): boolean
	local tab = find_pane(state, pane_id)
	if not tab then
		return false
	end
	if not tab.root or not tab.panes then
		close(state, tab.id)
		return true
	end
	local next_root = replace_node(tab.root, pane_id, function() return nil end)
	tab.panes[pane_id] = nil
	if not next_root then
		close(state, tab.id)
	else
		tab.root = next_root
		normalize_tab(state, tab)
	end
	return true
end

local function layout_key(node: SplitNode?): string
	if not node then return "" end
	if node.kind ~= "row" and node.kind ~= "column" then return node.id end
	return `{node.kind}({layout_key(node.a)},{layout_key(node.b)})`
end

local function is_two_leaf_root(node: SplitNode): boolean
	return (node.kind == "row" or node.kind == "column")
		and node.a ~= nil and node.a.kind ~= "row" and node.a.kind ~= "column"
		and node.b ~= nil and node.b.kind ~= "row" and node.b.kind ~= "column"
end

local function swap_leaves_node(node: SplitNode, a_id: string, b_id: string): SplitNode
	if node.kind ~= "row" and node.kind ~= "column" then
		return { id = if node.id == a_id then b_id elseif node.id == b_id then a_id else node.id, kind = "leaf" }
	end
	return { id = node.id, kind = node.kind, a = node.a and swap_leaves_node(node.a, a_id, b_id), b = node.b and swap_leaves_node(node.b, a_id, b_id) }
end

local function node_bounds(node: SplitNode?, id: string, x: number, y: number, w: number, h: number): Area?
	if not node then return nil end
	if node.kind ~= "row" and node.kind ~= "column" then
		return if node.id == id then { left = x, top = y, width = w, height = h } else nil
	end
	if node.kind == "row" then
		return node_bounds(node.a, id, x, y, w * 0.5, h) or node_bounds(node.b, id, x + w * 0.5, y, w * 0.5, h)
	end
	return node_bounds(node.a, id, x, y, w, h * 0.5) or node_bounds(node.b, id, x, y + h * 0.5, w, h * 0.5)
end

local function simulate_pane_move(root: SplitNode, source_id: string, target_id: string, zone: string): SplitNode?
	local without = replace_node(root, source_id, function() return nil end)
	if not without then return nil end
	local dir, before = if zone == "top" or zone == "bottom" then "column" else "row", zone == "left" or zone == "top"
	local inserted: SplitNode = { id = source_id, kind = "leaf" }
	return replace_node(without, target_id, function(existing)
		return { id = "", kind = dir, a = if before then inserted else existing, b = if before then existing else inserted }
	end)
end

local function resolve_pane_drop(root: SplitNode?, source_id: string, target_id: string, x: number, y: number): (string?, Area?)
	if not root or source_id == target_id then return nil, nil end
	local zone = zone_at(x, y, true)
	if zone == "center" then return "center", nil end
	local after = simulate_pane_move(root, source_id, target_id, zone)
	if not after then return nil, nil end
	local after_key = layout_key(after)
	if after_key == layout_key(root) or after_key == layout_key(swap_leaves_node(root, source_id, target_id)) then
		return "center", nil
	end
	-- Only use a tree-wide 50/50 preview when a 2-pane root collapses into a
	-- fresh split; deeper trees keep resized divider ratios, so leaf-local
	-- highlights stay aligned with the rendered pane bounds.
	return zone, if is_two_leaf_root(root) then node_bounds(after, source_id, 0, 0, 1, 1) else nil
end

local function would_move_change(root: SplitNode?, source_id: string, target_id: string, zone: string): boolean
	if not root or source_id == target_id then return false end
	if zone == "center" then return true end
	local after = simulate_pane_move(root, source_id, target_id, zone)
	return after ~= nil and layout_key(root) ~= layout_key(after)
end

-- Rearranges `source_id` onto `target_id`'s `zone` inside its tab.
local function move_pane(state: State, props: Props, source_id: string, target_id: string, zone: string): boolean
	if zone ~= "left" and zone ~= "right" and zone ~= "top" and zone ~= "bottom" and zone ~= "center" then return false end
	local tab = find_pane(state, source_id)
	if not tab or tab ~= find_pane(state, target_id) or not tab.root or not tab.panes then return false end
	if not tab.panes[source_id] or not tab.panes[target_id] or not would_move_change(tab.root, source_id, target_id, zone) then return false end
	if zone == "center" then
		tab.root = swap_leaves_node(tab.root, source_id, target_id)
	else
		local without = replace_node(tab.root, source_id, function() return nil end)
		local next_root = without and insert_split(state, props, without, target_id, { id = source_id, kind = "leaf" }, zone)
		if not next_root then return false end
		tab.root = next_root
	end
	tab.focus, tab.zoom = source_id, nil
	sync_tab_summary(tab)
	return true
end

-- Moves a pane into another tab (as a split) or into a brand-new tab (`dest == nil`).
local function move_pane_to_tab(state: State, props: Props, pane_id: string, dest_tab_id: string?): boolean
	local source_tab, pane = find_pane(state, pane_id)
	if not source_tab or not pane then return false end
	if dest_tab_id == nil then
		if not source_tab.root then return false end
		local moved = clone_pane(pane)
		close_pane(state, pane_id)
		table.insert(state.tabs, moved :: any)
		show_tab(state, moved.id)
		return true
	end
	local dest_tab: Tab? = if dest_tab_id ~= source_tab.id then find(state.tabs, "id", dest_tab_id) else nil
	if not dest_tab or #all_leaf_ids(dest_tab) >= MAX_PANES_PER_TAB then return false end
	local moved = clone_pane(pane)
	close_pane(state, pane_id)
	ensure_split(dest_tab)
	local panes = dest_tab.panes :: { [string]: Pane }
	panes[moved.id] = moved
	dest_tab.root = { id = fresh_id(state, props, "s"), kind = "row", a = dest_tab.root, b = { id = moved.id, kind = "leaf" } }
	dest_tab.focus, dest_tab.zoom = moved.id, nil
	sync_tab_summary(dest_tab)
	show_tab(state, dest_tab.id)
	return true
end

-- Merges a dragged tab from the strip into the selected tab beside `target_pane_id`.
local function merge_tab_into_pane(state: State, props: Props, source_tab_id: string, target_pane_id: string, zone: string): boolean
	if zone ~= "left" and zone ~= "right" and zone ~= "top" and zone ~= "bottom" then return false end
	local source_tab: Tab?, source_index = find(state.tabs, "id", source_tab_id)
	local dest_tab = find_pane(state, target_pane_id)
	if not source_tab or not source_index or not dest_tab or source_tab == dest_tab then return false end
	local source_ids = all_leaf_ids(source_tab)
	if #all_leaf_ids(dest_tab) + #source_ids > MAX_PANES_PER_TAB then return false end
	ensure_split(dest_tab)
	local dest_panes, source_root: SplitNode = dest_tab.panes :: { [string]: Pane }, { id = source_tab.id, kind = "leaf" }
	if source_tab.root and source_tab.panes then
		source_root = source_tab.root
		for id, pane in source_tab.panes do dest_panes[id] = clone_pane(pane) end
	else
		dest_panes[source_tab.id] = clone_pane(source_tab)
	end
	table.remove(state.tabs, source_index)
	local next_root = insert_split(state, props, dest_tab.root :: SplitNode, target_pane_id, source_root, zone)
	if not next_root then return false end
	dest_tab.root, dest_tab.focus, dest_tab.zoom = next_root, source_tab.focus or source_ids[1] or dest_tab.focus, nil
	sync_tab_summary(dest_tab)
	show_tab(state, dest_tab.id)
	return true
end

local function would_reorder_change(state: State, source_tab_id: string, target_tab_id: string, after: boolean): boolean
	if source_tab_id == target_tab_id then return false end
	local _, from_index = find(state.tabs, "id", source_tab_id)
	local _, to_index = find(state.tabs, "id", target_tab_id)
	if not from_index or not to_index then return false end
	local adj = if from_index < to_index then to_index - 1 else to_index
	return (if after then adj + 1 else adj) ~= from_index
end

-- Reorders `source_tab_id` before or after `target_tab_id` in the tab strip.
local function reorder_tab(state: State, source_tab_id: string, target_tab_id: string, after: boolean): boolean
	if not would_reorder_change(state, source_tab_id, target_tab_id, after) then return false end
	local source_tab, from_index = find(state.tabs, "id", source_tab_id)
	if not source_tab or not from_index then return false end
	table.remove(state.tabs, from_index)
	local _, next_index = find(state.tabs, "id", target_tab_id)
	table.insert(state.tabs, if not next_index then #state.tabs + 1 elseif after then next_index + 1 else next_index, source_tab)
	return true
end

-- A command ending in a tab not on show is news from this long on.
local LONG_COMMAND_MS = 10000

-- What fits a tab, and what `app:notify` takes. A shell's text can be longer
-- than either, whatever a program printed.
local MAX_TAB_TITLE = 60
local MAX_NOTICE_TITLE = 256
local MAX_NOTICE_BODY = 2048

-- `text` in `limit` bytes at most, cut between characters.
local function clip(text: string, limit: number): string
	if #text <= limit then
		return text
	end
	local at = limit + 1
	while at > 1 and bit32.band(string.byte(text, at), 0xC0) == 0x80 do
		at -= 1
	end
	return string.sub(text, 1, at - 1)
end

-- A notification about a tab or pane.
local function notification(id: string, title: string, body: string?)
	return {
		title = clip(title, MAX_NOTICE_TITLE),
		body = body and clip(body, MAX_NOTICE_BODY),
		id = id,
	}
end

-- The last part of a path, or the path when it is the root.
local function folder_name(path: string): string
	return string.match(path, "([^/]+)/*$") or path
end

-- What a pane's shell reported: whether the tab changed, and a notification
-- to post, if any.
local function keep_shell_event(state: State, tab: Tab, pane: Pane, msg: Report): (boolean, any)
	local hidden = tab.id ~= state.selected
	local title: string?
	if msg.event == "folder" then
		title = folder_name(msg.path :: string)
		pane.folder = title
	elseif msg.event == "title" and msg.title ~= "" then
		title = msg.title
	elseif msg.event == "started" then
		pane.running = true
		sync_tab_summary(tab)
		return hidden, nil
	elseif msg.event == "notice" then
		if hidden then
			pane.attention = "blocked"
			sync_tab_summary(tab)
		end
		return hidden, notification(pane.id, msg.title or pane.title or "Terminal", msg.body)
	elseif msg.event == "finished" then
		pane.running = nil
		if not hidden then
			sync_tab_summary(tab)
			return false, nil
		end
		pane.attention = "done"
		sync_tab_summary(tab)
		if (msg.took_ms :: number) < LONG_COMMAND_MS then
			return true, nil
		end
		local failed = msg.status ~= nil and msg.status ~= 0
		return true, notification(pane.id, if failed then "Command failed" else "Command finished", pane.folder)
	end
	title = title and clip(title, MAX_TAB_TITLE)
	if title and title ~= pane.title then
		pane.title = title
		sync_tab_summary(tab)
		return true, nil
	end
	return false, nil
end

-- Keeps what a tab's or pane's content reported: a browser's page and title,
-- what a shell does. A shell that exited closes its pane (and its tab when it
-- was the last pane). Returns whether anything changed, and a notification.
local function keep_report(state: State, props: Props, msg: Report): (boolean, any)
	local tab, pane = find_pane(state, msg.tab_report)
	if not tab or not pane then
		return false, nil
	end
	if msg.exited then
		close_pane(state, pane.id)
		if #state.tabs == 0 and (state.respawned or 0) < MOST_RESPAWNED then
			state.respawned = (state.respawned or 0) + 1
			ensure_one(state, props)
		end
		return true, nil
	end
	if msg.event then
		return keep_shell_event(state, tab, pane, msg)
	end
	pane.props.page = {
		url = msg.url,
		title = msg.title,
		loading = msg.loading,
		back = msg.back,
		forward = msg.forward,
	}
	if msg.title and msg.title ~= "" then
		pane.title = msg.title
	end
	sync_tab_summary(tab)
	return true, nil
end

-- What a tab's status dot says: nothing on the tab on show, which speaks for
-- itself, so a quick command there does not flicker.
local function status_of(state: State, tab: Tab): string?
	if tab.id == state.selected then return nil end
	return tab.attention or (if tab.running then "working" else nil)
end

-- What to do about a report: the bar announced again only if it changed, so
-- a prompt in an unchanged folder costs nothing.
local function report_effects(state: State, props: Props, changed: boolean, notice: any): { any }
	local effects = if changed then reports(state, props) else {}
	if notice then table.insert(effects, { to = "app:notify", msg = notice }) end
	return effects
end

-- Validates a carry/accept message belongs to this window and tab bar scope.
local function scoped_carry(msg: any, scope: string): any
	local carried = if msg.other_window then nil else msg.carry
	return if type(carried) == "table" and carried.scope == scope then carried else nil
end

return component {
	title = "Tabbed",
	category = "Navigation",
	icon = "gallery-vertical-end",
	description = "A tab bar that keeps its tabs and split panes, which are saved: + opens a menu of kinds, tabs drag to reorder or split into the workspace, and Cmd-dragging any pane swaps, re-splits, or moves it across tabs.",
	when = "Several terminals, browsers or tools in one place, opened, split, rearranged with Cmd-drag and remembered across launches. For a strip whose tabs the mod keeps itself use `tabs`.",
	props = {
		["id"] = "names this tab bar: its tabs are kept under it, and published on `tabs/<id>`",
		["start"] = "kind of the first tab, as `app.kinds` names it (\"component:terminal\"), and of a new one whenever the last closes: the bar is never left empty",
		["offer"] = "kinds the + menu offers; all of `app.kinds` when unset",
		["variant"] = "the strip's look, as `tabs` takes it; by default the stylesheet's `looks.tabs`, else \"classic\"",
		["show"] = "\"bar\" draws only the strip, its content drawn elsewhere from the `tabs/<id>` topic with `tab-view` or `split-tree`; \"both\" (default) draws the content under it",
		["viewer"] = "optional mod name (such as `editor`) receiving the full selected tab directly so split pane records and props stay off the shared `tabs/<id>` topic",
	},
	example = { id = "example", start = "component:terminal" },

	-- Reports for its tabs, from content drawn elsewhere.
	subscribe = { "tabs/*" },

	init = function(previous: State?, props: Props, restored: boolean)
		local state: State = previous or { tabs = {}, next = 1, menu = false }
		state.menu, state.respawned, state.over_tab, state.drop = false, nil, nil, nil
		if restored then
			for _, tab in state.tabs do
				tab.running, tab.attention = nil, nil
				if tab.panes then
					for _, pane in tab.panes do pane.running, pane.attention = nil, nil end
				end
			end
		end
		ensure_one(state, props)
		return state, reports(state, props or {})
	end,

	update = function(state: State, msg, props: Props)
		if msg == "add" then
			state.menu = not state.menu
			return
		elseif msg == "close_menu" then
			state.menu = false
			return
		elseif type(msg) ~= "table" then
			return
		end
		local scope = bar_scope(props)
		if msg.select then
			show_tab(state, msg.select)
			state.respawned = nil
		elseif msg.pick then
			open(state, props, msg.pick)
			state.menu, state.respawned = false, nil
		elseif msg.open then
			-- A tab of this kind, from a mod rather than the menu: the one
			-- already open if there is one, else a new one.
			local tab = find(state.tabs, "kind", msg.open)
			if tab then show_tab(state, tab.id) else open(state, props, msg.open) end
		elseif msg.close_kind then
			-- Every tab of a kind, from a mod about to go away (a mockup).
			local kept = {}
			for _, tab in state.tabs do
				if tab.kind ~= msg.close_kind then table.insert(kept, tab) end
			end
			if #kept == #state.tabs then return end
			local _, index = find(state.tabs, "id", state.selected)
			state.tabs = kept
			if not find(kept, "id", state.selected) then
				local neighbour = kept[math.min(index or 1, #kept)]
				show_tab(state, neighbour and neighbour.id)
			end
			ensure_one(state, props)
		elseif msg.close then
			close(state, msg.close)
			state.respawned = nil
			ensure_one(state, props)
		elseif type(msg.split) == "string" then
			if not split_pane(state, props, msg.split, msg.at, msg.kind) then return end
			state.respawned = nil
		elseif type(msg.close_pane) == "string" then
			if not close_pane(state, msg.close_pane) then return end
			state.respawned = nil
			ensure_one(state, props)
		elseif type(msg.focus_pane) == "string" then
			local tab = find_pane(state, msg.focus_pane)
			if not tab then return end
			tab.focus = msg.focus_pane
			sync_tab_summary(tab)
		elseif type(msg.zoom_pane) == "string" then
			local tab = find_pane(state, msg.zoom_pane)
			if not tab or not tab.root then return end
			tab.focus = msg.zoom_pane
			tab.zoom = if tab.zoom == msg.zoom_pane then nil else msg.zoom_pane
			sync_tab_summary(tab)
		elseif type(msg.pane_move) == "table" then
			local mv = msg.pane_move
			if type(mv.source) ~= "string" or type(mv.target) ~= "string" or type(mv.zone) ~= "string"
				or not move_pane(state, props, mv.source, mv.target, mv.zone) then return end
		elseif type(msg.tab_into_pane) == "table" then
			local mv = msg.tab_into_pane
			if type(mv.source_tab) ~= "string" or type(mv.target) ~= "string" or type(mv.zone) ~= "string"
				or not merge_tab_into_pane(state, props, mv.source_tab, mv.target, mv.zone) then return end
		elseif msg.action == "tab_drop" then
			local carried, dest, mx = scoped_carry(msg, scope), if type(msg.dest) == "string" then msg.dest else nil, coord(msg.x)
			if msg.phase == "leave" then
				if state.over_tab == (dest or "new") then state.over_tab = nil end
				return
			elseif msg.phase == "over" then
				local valid = false
				if carried and carried.kind == "tab" and type(carried.tab) == "string" and dest then
					valid = would_reorder_change(state, carried.tab, dest, mx >= 0.5)
				elseif carried and type(carried.pane) == "string" then
					local owner = find_pane(state, carried.pane)
					if owner then
						if dest then
							local dest_tab: Tab? = if dest ~= owner.id then find(state.tabs, "id", dest) else nil
							valid = dest_tab ~= nil and #all_leaf_ids(dest_tab) < MAX_PANES_PER_TAB
						else
							valid = owner.root ~= nil
						end
					end
				end
				local next_over = if valid then (dest or "new") else nil
				if state.over_tab ~= next_over then state.over_tab = next_over end
				return
			elseif msg.phase == "drop" then
				state.over_tab = nil
				local changed = if carried and carried.kind == "tab" and type(carried.tab) == "string" and dest
					then reorder_tab(state, carried.tab, dest, mx >= 0.5)
					elseif carried and type(carried.pane) == "string" then move_pane_to_tab(state, props, carried.pane, dest)
					else false
				if not changed then return end
			else
				return
			end
		elseif msg.action == "pane_drop" then
			local carried, target_id, mx, my = scoped_carry(msg, scope), msg.target, coord(msg.x), coord(msg.y)
			if msg.phase == "leave" then
				if state.drop and state.drop.target == target_id then state.drop = nil end
				return
			elseif msg.phase == "over" then
				local zone: string?, area: Area? = nil, nil
				if carried and type(target_id) == "string" then
					local target_tab = find_pane(state, target_id)
					if carried.kind == "tab" and type(carried.tab) == "string" then
						local source_tab: Tab? = find(state.tabs, "id", carried.tab)
						if target_tab and source_tab and target_tab.id ~= carried.tab
							and #all_leaf_ids(target_tab) + #all_leaf_ids(source_tab) <= MAX_PANES_PER_TAB then
							zone = zone_at(mx, my, false)
						end
					elseif type(carried.pane) == "string" and target_tab and target_tab == find_pane(state, carried.pane) then
						zone, area = resolve_pane_drop(target_tab.root, carried.pane, target_id, mx, my)
					end
				end
				local prev = state.drop
				local same = prev and prev.target == target_id and prev.zone == zone
					and (prev.area == nil) == (area == nil)
					and (not prev.area or not area or (prev.area.left == area.left and prev.area.top == area.top and prev.area.width == area.width and prev.area.height == area.height))
				if not zone then state.drop = nil elseif not same then state.drop = { target = target_id, zone = zone, area = area } end
				return
			elseif msg.phase == "drop" then
				state.drop = nil
				if not carried or type(target_id) ~= "string" then return end
				local target_tab, changed = find_pane(state, target_id), false
				if carried.kind == "tab" and type(carried.tab) == "string" then
					changed = merge_tab_into_pane(state, props, carried.tab, target_id, zone_at(mx, my, false))
				elseif type(carried.pane) == "string" and target_tab then
					local zone = resolve_pane_drop(target_tab.root, carried.pane, target_id, mx, my)
					changed = zone ~= nil and move_pane(state, props, carried.pane, target_id, zone)
				end
				if not changed then return end
			else
				return
			end
		elseif msg.action == "carry_end" then
			state.over_tab = nil
			state.drop = nil
			return
		elseif msg.tab_report then
			local changed, notice = keep_report(state, props, msg)
			local effects = report_effects(state, props, changed, notice)
			if #effects == 0 then return end
			return state, effects
		elseif msg.topic == `tabs/{props.id or "main"}/open` then
			if not open_asked(state, props, msg.value) then return end
		elseif msg.topic == `tabs/{props.id or "main"}/report` and type(msg.value) == "table" then
			local changed, notice = keep_report(state, props, msg.value)
			local effects = report_effects(state, props, changed, notice)
			if #effects == 0 then return end
			return state, effects
		else
			return
		end
		return state, reports(state, props)
	end,

	build = function(props: Props, kept: any, app)
		local state: State = kept
		local kinds: { any } = app and app.kinds or {}
		local scope = bar_scope(props)
		local offered = {}
		for _, kind in kinds do
			if not props.offer or table.find(props.offer, kind.kind) then
				table.insert(offered, { id = kind.kind, label = kind.title, icon = kind.icon })
			end
		end

		local strip = {}
		for _, tab in state.tabs do
			local kind = find(kinds, "kind", tab.kind)
			local label = tab.title or (kind and kind.title) or tab.kind
			local pane_count = #all_leaf_ids(tab)
			table.insert(strip, {
				id = tab.id,
				label = label,
				icon = kind and kind.icon,
				status = status_of(state, tab),
				badge = if pane_count > 1 then pane_count else nil,
				closable = true,
				carry = { kind = "tab", tab = tab.id, panes = pane_count, scope = scope },
				carry_label = label,
				carry_end = { action = "carry_end" },
				accept = { action = "tab_drop", dest = tab.id, scope = scope },
				drop_over = state.over_tab == tab.id,
			})
		end

		-- The + button opens the menu of kinds under itself, and accepts
		-- dropped panes to pop them out into a new tab.
		local bar = tabs_strip {
			tabs = strip,
			selected = state.selected,
			variant = props.variant or (app and app.looks and app.looks.tabs) or "classic",
			add = "add",
			add_accept = { action = "tab_drop", scope = scope },
			add_drop_over = state.over_tab == "new",
			-- The bar it is drawn in has its own line.
			in_bar = props.show == "bar",
			add_menu = { open = state.menu, dismiss = "close_menu", content = menu { items = offered } },
		}

		if props.show == "bar" then
			return bar
		end

		local selected: Tab? = find(state.tabs, "id", state.selected)
		local body
		if selected then
			body = tab_view {
				tab = selected,
				kinds = kinds,
				scope = scope,
				drop_target = state.drop and state.drop.target,
				drop_zone = state.drop and state.drop.zone,
				drop_area = state.drop and state.drop.area,
				movable = app and app.modifiers and app.modifiers.secondary == true or false,
			}
		else
			body = ui.column {
				grow = true,
				align = "center",
				justify = "center",
				gap = "small",
				ui.text { "No tabs open", tone = "muted" },
				ui.button { "New tab", msg = "add", small = true },
			}
		end

		return ui.column {
			grow = true,
			gap = "none",
			bar,
			ui.column { grow = true, gap = "none", body },
		}
	end,
}
