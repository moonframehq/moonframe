-- One stateful owner per terminal-workspace and starting folder. The host
-- keeps a hidden terminal running. Closing detaches it, so keep it reachable
-- until the shell actually exits. Never send text or listen to commands.

local frame = use "pane-frame"
local tabs = use "tabs"

type Props = {
	id: string,
	workspace: string,
	cwd: string,
	backend: TerminalBackend,
	engine: TerminalEngine,
}

type Pane = {
	id: string,
	row: boolean?,
	a: Pane?,
	b: Pane?,
	sizes: { number }?,
}

type Tab = { id: string, title: string, root: Pane, focus: string }
type Close = { tab: string, pane: string? }
type State = {
	tabs: { Tab },
	closed: { Tab },
	selected: string?,
	next: number,
	pending: Close?,
	rename: string?,
}

-- Matches PER_MOD in moonframe/src/terminal/sessions.rs. A detached shell
-- occupies its slot too. Count leaves, even in a tab that isn't on screen.
local LIMIT = 8

local function count(node: Pane): number
	if not node.a or not node.b then
		return 1
	end
	return count(node.a) + count(node.b)
end

local function full(state: State): boolean
	local total = 0
	for _, group in { state.tabs, state.closed } do
		for _, tab in group do
			total += count(tab.root)
		end
	end
	return total >= LIMIT
end

local function find(node: Pane, id: string): Pane?
	if node.id == id then
		return node
	end
	if not node.a or not node.b then
		return nil
	end
	return find(node.a, id) or find(node.b, id)
end

local function tab_of(state: State, id: string?): Tab?
	for _, tab in state.tabs do
		if tab.id == id then
			return tab
		end
	end
	return nil
end

local function show(state: State, tab: Tab)
	state.pending, state.rename = nil, nil
	state.selected = tab.id
end

local function add(state: State)
	if full(state) then
		return
	end
	local n = state.next
	state.next += 1
	local id = `p{n}`
	local tab: Tab = { id = `t{n}`, title = `Shell {n}`, root = { id = id }, focus = id }
	table.insert(state.tabs, tab)
	show(state, tab)
end

local function split(state: State, tab: Tab, id: string, row: boolean)
	local node = find(tab.root, id)
	if not node or node.a or full(state) then
		return
	end
	-- Keep the old shell's identity on the first side. Only the new one
	-- appears this frame, so the host gives it keyboard focus.
	local n = state.next
	state.next += 1
	node.id, node.row = `s{n}`, row
	node.a, node.b = { id = id }, { id = `p{n}` }
	tab.focus = `p{n}`
	show(state, tab)
end

-- Collapse the split that lost a child. Other dividers keep their sizes.
local function without(node: Pane, id: string): Pane?
	if node.id == id then
		return nil
	end
	if not node.a or not node.b then
		return node
	end
	local a = without(node.a, id)
	if not a then
		return node.b
	end
	local b = without(node.b, id)
	if not b then
		return a
	end
	node.a, node.b = a, b
	return node
end

local function first(node: Pane): string
	return if node.a then first(node.a) else node.id
end

-- A confirmed close moves a tab (or a pane as a new tab) to Reopen.
-- Only an exit from the host removes a shell for good.
local function remove(state: State, group: { Tab }, index: number, pane: string?, detach: boolean)
	local tab = group[index]
	if state.pending and state.pending.tab == tab.id then
		state.pending = nil
	end
	if pane and tab.root.id ~= pane then
		local root = without(tab.root, pane)
		if not root then
			return
		end
		tab.root = root
		if tab.focus == pane then
			tab.focus = first(root)
		end
		if detach then
			table.insert(state.closed, {
				id = `t{state.next}`, title = `Pane {string.sub(pane, 2)}`, root = { id = pane }, focus = pane,
			})
			state.next += 1
		end
		return
	end
	table.remove(group, index)
	if state.selected == tab.id then
		state.rename = nil
		local next_tab = group[index] or group[index - 1]
		state.selected = if next_tab then next_tab.id else nil
	end
	if detach then
		table.insert(state.closed, tab)
	end
end

local function exited(state: State, id: string)
	for _, group in { state.tabs, state.closed } do
		for index, tab in group do
			local node = find(tab.root, id)
			if node and not node.a then
				remove(state, group, index, id, false)
				return
			end
		end
	end
end

local function update(state: State, msg: any)
	if msg == "add" then
		add(state)
		return
	end
	if msg == "reopen" then
		local tab = table.remove(state.closed)
		if tab then
			table.insert(state.tabs, tab)
			show(state, tab)
		end
		return
	end
	if msg == "cancel" then
		state.pending, state.rename = nil, nil
		return
	end
	if type(msg) ~= "table" then
		return
	end
	if msg.exited == true and type(msg.shell) == "string" then
		exited(state, msg.shell)
		return
	end
	if msg.select then
		local tab = tab_of(state, msg.select)
		if tab then
			show(state, tab)
		end
		return
	end
	if msg.close then
		local tab = tab_of(state, msg.close)
		if not tab then
			return
		end
		if msg.pane then
			local leaf = find(tab.root, msg.pane)
			if not leaf or leaf.a then
				return
			end
		end
		state.rename = nil
		state.pending = { tab = tab.id, pane = msg.pane }
		return
	end
	if msg.detach then
		local pending = state.pending
		if not pending or pending.tab ~= msg.detach or pending.pane ~= msg.pane then
			return
		end
		for index, tab in state.tabs do
			if tab.id == pending.tab then
				remove(state, state.tabs, index, pending.pane, true)
				return
			end
		end
		return
	end

	local tab = tab_of(state, state.selected)
	if not tab then
		return
	end
	if msg.focus then
		local node = find(tab.root, msg.focus)
		if node and not node.a then
			tab.focus = node.id
		end
	elseif msg.split == "right" or msg.split == "down" then
		split(state, tab, msg.pane, msg.split == "right")
	elseif msg.resize and type(msg.sizes) == "table" then
		local node = find(tab.root, msg.resize)
		local a, b = msg.sizes[1], msg.sizes[2]
		if node and node.a and type(a) == "number" and type(b) == "number" and a > 0 and b > 0 then
			node.sizes = { a, b }
		end
	elseif msg.rename == tab.id then
		state.pending = nil
		state.rename = tab.title
	elseif msg.name == tab.id and state.rename and type(msg.value) == "string" then
		local past = utf8.offset(msg.value, 65)
		state.rename = if past then string.sub(msg.value, 1, past - 1) else msg.value
	elseif msg.save == tab.id and state.rename then
		local name = string.match(state.rename, "^%s*(.-)%s*$")
		if name and name ~= "" then
			tab.title = name
		end
		state.rename = nil
	end
end

local function draw(props: Props, tab: Tab, node: Pane, limited: boolean): Element
	local a, b = node.a, node.b
	if a and b then
		local split_view: (SplitProps) -> Element = if node.row then ui.hsplit else ui.vsplit
		local min = if node.row then 170 else 100
		return split_view {
			id = `{props.id}-{node.id}`,
			resize = { resize = node.id },
			ui.pane { min = min, size = node.sizes and node.sizes[1], gap = "none", draw(props, tab, a, limited) },
			ui.pane { min = min, size = node.sizes and node.sizes[2], gap = "none", draw(props, tab, b, limited) },
		}
	end
	return frame {
		title = if tab.root == node then tab.title else `Pane {string.sub(node.id, 2)}`,
		focused = node.id == tab.focus, click_focus = true,
		focus = { focus = node.id },
		split_right = if limited then nil else { split = "right", pane = node.id },
		split_down = if limited then nil else { split = "down", pane = node.id },
		close = { close = tab.id, pane = node.id },
		ui.terminal {
			id = `{props.id}-{node.id}`, cwd = props.cwd, backend = props.backend, engine = props.engine,
			exit = { shell = node.id },
		},
	}
end

local function controls(state: State, selected: Tab?, limited: boolean): Element
	local strip = {}
	for _, tab in state.tabs do
		table.insert(strip, { id = tab.id, label = tab.title, tooltip = tab.title })
	end
	return ui.row {
		align = "center", gap = "none", shrink = false, style = { padding = 4 },
		ui.row {
			grow = true, scroll = "x", scroll_to = state.selected,
			tabs { tabs = strip, selected = state.selected, variant = "compact" },
		},
		selected and ui.button { icon = "pencil", tooltip = "Rename tab", small = true, variant = "ghost", msg = { rename = selected.id } },
		#state.closed > 0 and ui.button { "Reopen", icon = "undo-2", tooltip = "Reopen last closed shell or tab", small = true, variant = "ghost", msg = "reopen" },
		ui.button { icon = "plus", tooltip = "New terminal", small = true, variant = "ghost", disabled = limited, msg = "add" },
	}
end

local function prompt(state: State, selected: Tab?): Element?
	local pending = state.pending
	if pending then
		local target = tab_of(state, pending.tab)
		if not target then
			return nil
		end
		local what = if pending.pane then "this pane" else `“{target.title}”`
		return ui.column {
			gap = "small", shrink = false, padding = "small",
			ui.text { `Close {what}? Shells keep running. Use Reopen to return, or Ctrl-D at the prompt to exit.`, size = "small", wrap = true },
			ui.row {
				justify = "end", gap = "small",
				ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
				ui.button {
					if pending.pane then "Close pane" else "Close tab",
					small = true, variant = "outline", msg = { detach = pending.tab, pane = pending.pane },
				},
			},
		}
	end
	if not state.rename or not selected then
		return nil
	end
	return ui.row {
		gap = "small", shrink = false, padding = "small", align = "center",
		ui.input {
			id = "rename", placeholder = "Tab name", value = state.rename, grow = true, focus = true,
			change = { name = selected.id }, submit = { save = selected.id }, keys = { escape = "cancel" },
		},
		ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
		ui.button { "Save", small = true, variant = "primary", msg = { save = selected.id } },
	}
end

return component {
	title = "Terminal Sessions",
	category = "Simple",
	icon = "square-terminal",
	description = "The tabs and split shells of one terminal workspace.",
	when = "Inside terminal-workspace only. It assigns the stable instance id for this directory.",
	props = {
		["id"] = "instance for this workspace, folder and backend",
		["workspace"] = "the name in the window",
		["cwd"] = "directory for every new shell",
		["backend"] = "host terminal backend",
		["engine"] = "host terminal emulator",
	},
	example = { id = "example", workspace = "example", cwd = "~", backend = "auto", engine = "alacritty" },

	init = function(previous: State?)
		if previous then
			previous.rename, previous.pending = nil, nil
			return previous
		end
		local state: State = { tabs = {}, closed = {}, next = 1 }
		add(state)
		return state
	end,
	update = update,
	build = function(props: Props, state: State)
		local selected = tab_of(state, state.selected)
		local limited = full(state)
		return ui.column {
			grow = true, gap = "none",
			controls(state, selected, limited),
			prompt(state, selected),
			limited and ui.text { "Eight shells open. Exit one at its prompt to free a slot.", size = "small", tone = "muted", wrap = true },
			if selected then draw(props, selected, selected.root, limited)
				else ui.column {
					grow = true, gap = "small", align = "center", justify = "center",
					ui.text { "No open tabs", tone = "muted" },
					not limited and ui.button { "New terminal", small = true, msg = "add" },
				},
		}
	end,
}
