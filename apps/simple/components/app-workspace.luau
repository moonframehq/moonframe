-- Compose the tree in the window's Luau VM so leaves can use closures (even
-- ui.list rows) and their buttons talk directly to the window. Only the last
-- selection or divider release per group needs to go in the window's state.

local tabs = use "tabs"

type Part = {
	id: string,
	row: { Part }?,
	column: { Part }?,
	tabs: { Part }?,
	selected: string?,
	title: string?,
	icon: string?,
	visible: boolean?,
	size: number?,
	min: number?,
	max: number?,
	fixed: boolean?,
	view: (Element | ((id: string) -> Element))?,
}

type Change = {
	workspace: string,
	tab: string?,
	panes: { string }?,
	sizes: { number }?,
	hidden: { [string]: number }?,
}

type Theme = {
	tabs: string?,
	divider: boolean?,
	frame: Style?,
	bar: Style?,
	pane: Style?,
}

type Props = {
	id: string,
	root: Part,
	state: { [string]: Change }?,
	render: ((id: string) -> Element)?,
	theme: Theme?,
	height: number?,
}

-- The host gives sizes in display order, including zero for hidden panes.
-- Reconcile by id so a revised layout can move or insert a pane.
local function sizes_by_id(change: Change?): { [string]: number }
	if not change or not change.panes or not change.sizes then
		return {}
	end
	local sizes = {}
	for index, id in change.panes do
		local size = change.sizes[index]
		if size and size > 0 then
			sizes[id] = size
		elseif change.hidden then
			sizes[id] = change.hidden[id]
		end
	end
	return sizes
end

return component {
	title = "App Workspace",
	category = "Simple",
	icon = "panels-top-left",
	description = "Resizable rows and columns of views, with independent tab strips anywhere in the tree. The window keeps selections and sizes.",
	when = "Compose a window from several tools, such as a navigator beside tabbed documents with results below. Use view functions for expensive leaves.",
	props = {
		["id"] = "stable workspace name, unique in the window. Use plain ids (letters, digits, _ or -) throughout",
		["root"] = "a node with id and one of row, column, tabs (each a list of nodes), or view (element or function(id) returning one). Give each group a unique id and siblings distinct ids. A split child takes size, min, max in pixels and fixed to keep size as the window grows. A tab takes title and icon, its group takes selected as the initial id. visible = false hides a node",
		["state"] = "the window's layout table. In update, for a table msg with msg.workspace, set state.layout[msg.workspace] = msg. All workspaces can share this table",
		["render"] = "function(id) returning the element for each visible leaf without a view. Give stateful child components their own stable ids",
		["theme"] = "only here. tabs is a tabs variant (default underline), divider = false hides split lines, frame, bar and pane are inline styles for the workspace, tab strips and leaf bodies",
		["height"] = "pixels, otherwise fills its parent",
	},
	usage = [[local workspace = use "app-workspace"
return mod {
	init = function(previous) return previous or { layout = {} } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.workspace then
			state.layout[msg.workspace] = msg
		end
	end,
	view = function(state)
		return workspace {
			id = "studio", state = state.layout,
			theme = { tabs = "compact", bar = { background = "sidebar", padding = 6 } },
			root = { id = "desk", row = {
				{ id = "files", size = 180, min = 120, fixed = true, view = ui.text "Files" },
				{ id = "tools", column = {
					{ id = "docs", tabs = {
						{ id = "draft", title = "Draft", view = ui.text "Chapter one" },
						{ id = "preview", title = "Preview", view = function() return ui.text "Preview of chapter one" end },
					} },
					{ id = "output", size = 120, view = ui.text "Ready" },
				} },
			} },
		}
	end,
}]],
	example = {
		id = "studio",
		height = 260,
		theme = { pane = { padding = 12 }, bar = { background = "sidebar" } },
		root = { id = "desk", row = {
			{ id = "files", size = 150, fixed = true, view = ui.text "Chapter one" },
			{ id = "docs", tabs = {
				{ id = "draft", title = "Draft", icon = "pencil", view = ui.text "It was a bright cold day." },
				{ id = "preview", title = "Preview", icon = "eye", view = ui.text "Chapter one" },
			} },
		} },
	},

	build = function(props: Props)
		local theme: Theme = props.theme or {}

		local function draw(part: Part): Element
			local key = `{props.id}:{part.id}`
			local saved = props.state and props.state[key]
			local panes = part.row or part.column
			if panes then
				local sizes = sizes_by_id(saved)
				local ids: { string } = {}
				local hidden: { [string]: number } = {}
				local children: { Element } = {}
				for index, child in panes do
					local visible = child.visible ~= false
					ids[index] = child.id
					if not visible and sizes[child.id] then
						hidden[child.id] = sizes[child.id]
					end
					children[index] = ui.pane {
						size = sizes[child.id] or child.size,
						reset = child.size,
						min = child.min or math.min(child.size or math.huge, child.max or math.huge, if part.row then 120 else 72),
						max = child.max,
						fixed = child.fixed,
						gap = "none",
						visible = visible,
						lazy = true,
						visible and draw(child),
					}
				end
				local split: (SplitProps) -> Element = if part.row then ui.hsplit else ui.vsplit
				return split {
					-- The native split caches sizes by position. Start it afresh
					-- on reorder, using the window's sizes by id above.
					id = `{key}:{table.concat(ids, ":")}`,
					divider = theme.divider,
					resize = { workspace = key, panes = ids, hidden = if next(hidden) then hidden else nil },
					table.unpack(children),
				}
			end
			if part.tabs then
				local strip = {}
				local selected: Part? = nil
				local fallback: Part? = nil
				for _, tab in part.tabs do
					if tab.visible == false then
						continue
					end
					if saved and tab.id == saved.tab then
						selected = tab
					end
					if not fallback or tab.id == part.selected then
						fallback = tab
					end
					table.insert(strip, {
						id = tab.id, label = tab.title or tab.id, icon = tab.icon,
						closable = false, msg = { workspace = key, tab = tab.id },
					})
				end
				selected = selected or fallback
				if not selected then
					return ui.column { grow = true }
				end
				return ui.column {
					grow = true, gap = "none",
					ui.row {
						shrink = false, scroll = "x", scroll_to = selected.id, style = theme.bar,
						tabs { tabs = strip, selected = selected.id, variant = theme.tabs or "underline" },
					},
					draw(selected),
				}
			end
			local view = part.view
			local body = if type(view) == "function" then view(part.id)
				elseif view then view
				elseif props.render then props.render(part.id)
				else nil
			return ui.column { key = part.id, grow = true, gap = "none", style = theme.pane, body }
		end

		return ui.column {
			key = props.id, grow = props.height == nil, height = props.height, gap = "none", style = theme.frame,
			props.root.visible ~= false and draw(props.root),
		}
	end,
}
