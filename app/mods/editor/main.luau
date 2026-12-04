-- The main area: the content of the tab selected in the title bar's tab
-- strip (`tabbed { id = "main", show = "bar" }` in main.luau). It hears the
-- strip on the `tabs/main` topic, draws that tab (single pane or split tree)
-- with `tab-view`, and sends what each pane reports (a browser's page) back
-- on `tabs/main/report`. What a shell does goes straight to the strip instead:
-- a command line can hold a secret, and a topic is open to every mod and saved.
-- Hold Cmd (Ctrl on Linux/Windows) and drag any pane — including terminals —
-- to swap, re-split across 5 drop zones, move into another tab, or drop onto
-- + to tear off into a new tab; drag any tab from the strip onto an edge of
-- the workspace to split it alongside the current pane.
-- A markdown file chosen in the explorer opens in a tab of its own (asked
-- for on `tabs/main/open`), with the project it is in (`root`), so the tab
-- keeps that file when the project moves; a link in one opens the file it
-- names in the same project, or a browser tab for a web address.
local tab_view = use "tab-view"

type Drop = {
	target: string,
	zone: string,
}

type State = {
	-- The selected tab, as the strip publishes it.
	tab: any,
	-- How many tabs are open in the main strip.
	count: number,
	-- The shell's layout menu choices: { tabs?, layout? }, on `looks`.
	looks: any,
	-- Numbers the tabs it asks the strip for.
	asked: number,
	-- Transient drop preview while a pane or tab hovers over a pane.
	drop: Drop?,
}

-- The strip `main.luau` draws, by its full name, and the drag scope they share.
local STRIP = "shell/tabbed#main"
local SCOPE = "tabs:main"
local MAX_PANES_PER_TAB = 8

local function zone_at(x: number, y: number, allow_center: boolean): string
	local dl, dr, dt, db = x, 1 - x, y, 1 - y
	local best = math.min(dl, dr, dt, db)
	if allow_center and best >= 0.28 then
		return "center"
	end
	return if best == dl then "left" elseif best == dr then "right" elseif best == dt then "top" else "bottom"
end

local function leaf_count(node: any): number
	if not node then
		return 0
	end
	if node.kind ~= "row" and node.kind ~= "column" then
		return 1
	end
	return leaf_count(node.a) + leaf_count(node.b)
end

-- Flattens associative same-axis splits into a canonical signature string so
-- no-op drops (moving a pane onto the adjacent edge it already occupies) never
-- show a misleading drop cue.
local function layout_key(node: any): string
	if not node then
		return ""
	end
	if node.kind ~= "row" and node.kind ~= "column" then
		return node.id or ""
	end
	local parts: { string } = {}
	local function collect(n: any)
		if n and n.kind == node.kind then
			collect(n.a)
			collect(n.b)
		elseif n then
			table.insert(parts, layout_key(n))
		end
	end
	collect(node)
	return `{node.kind}({table.concat(parts, ",")})`
end

local function would_move_change(root: any, source_id: string, target_id: string, zone: string): boolean
	if not root or source_id == target_id then
		return false
	end
	if zone == "center" then
		return true
	end
	local function remove(n: any): any
		if not n then
			return nil
		end
		if n.kind ~= "row" and n.kind ~= "column" then
			return if n.id == source_id then nil else n
		end
		local a, b = remove(n.a), remove(n.b)
		if not a then
			return b
		elseif not b then
			return a
		end
		return { kind = n.kind, a = a, b = b }
	end
	local dir = if zone == "top" or zone == "bottom" then "column" else "row"
	local before = zone == "left" or zone == "top"
	local inserted = { id = source_id, kind = "leaf" }
	local function insert(n: any): any
		if not n then
			return nil
		end
		if n.kind ~= "row" and n.kind ~= "column" then
			if n.id == target_id then
				return { kind = dir, a = if before then inserted else n, b = if before then n else inserted }
			end
			return n
		end
		return { kind = n.kind, a = insert(n.a), b = insert(n.b) }
	end
	local without = remove(root)
	local after = without and insert(without)
	return after ~= nil and layout_key(root) ~= layout_key(after)
end

-- Files that open in the markdown editor.
local function is_markdown(path: string): boolean
	local lower = string.lower(path)
	return string.match(lower, "%.md$") ~= nil
		or string.match(lower, "%.markdown$") ~= nil
		or string.match(lower, "%.mdx$") ~= nil
end

-- The file a relative link in `from` names, from the project's root, or nil
-- when it climbs out of it.
local function resolve(from: string, link: string): string?
	local parts = {}
	for part in string.gmatch(string.match(from, "^(.*)/") or "", "[^/]+") do
		table.insert(parts, part)
	end
	if string.sub(link, 1, 1) == "/" then
		parts = {}
	end
	for part in string.gmatch(link, "[^/]+") do
		if part == ".." then
			if #parts == 0 then
				return nil
			end
			table.remove(parts)
		elseif part ~= "." then
			table.insert(parts, part)
		end
	end
	return if #parts > 0 then table.concat(parts, "/") else nil
end

-- Asks the main strip for a tab.
local function ask(state: State, kind: string, props: { [string]: any }, title: string?)
	state.asked += 1
	return state, { { to = "topic:tabs/main/open", msg = { n = state.asked, kind = kind, props = props, title = title } } }
end

local function scoped_carry(msg: any): any
	if msg.other_window then
		return nil
	end
	local carried = msg.carry
	if type(carried) ~= "table" or carried.scope ~= SCOPE then
		return nil
	end
	return carried
end

return mod {
	region = "main",
	subscribe = { "tabs/main", "looks" },

	init = function(previous: State?): State
		return {
			tab = previous and previous.tab,
			count = previous and previous.count or 0,
			looks = previous and previous.looks,
			asked = previous and previous.asked or 0,
			drop = nil,
		}
	end,

	update = function(state: State, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.topic == "tabs/main" then
			state.tab = msg.value and msg.value.tab
			state.count = msg.value and msg.value.count or 0
			state.drop = nil
		elseif msg.topic == "looks" then
			state.looks = msg.value
		elseif msg.tab_report then
			local to = if msg.event then STRIP else "topic:tabs/main/report"
			return state, { { to = to, msg = msg } }
		elseif msg.action == "pane_drop" then
			local carried = scoped_carry(msg)
			local target_id = msg.target
			if msg.phase == "leave" then
				if state.drop and state.drop.target == target_id then
					state.drop = nil
				end
			elseif msg.phase == "over" then
				local zone: string? = nil
				if carried and type(target_id) == "string" and state.tab ~= nil then
					if carried.kind == "tab" and type(carried.tab) == "string" then
						local current_panes = if state.tab.root then leaf_count(state.tab.root) else 1
						local incoming_panes = if type(carried.panes) == "number" then carried.panes else 1
						if state.tab.id ~= carried.tab and current_panes + incoming_panes <= MAX_PANES_PER_TAB then
							zone = zone_at(msg.x or 0.5, msg.y or 0.5, false)
						end
					elseif type(carried.pane) == "string" then
						local candidate = zone_at(msg.x or 0.5, msg.y or 0.5, true)
						if would_move_change(state.tab.root, carried.pane, target_id, candidate) then
							zone = candidate
						end
					end
				end
				if not zone then
					state.drop = nil
				elseif not state.drop or state.drop.target ~= target_id or state.drop.zone ~= zone then
					state.drop = { target = target_id, zone = zone }
				end
			elseif msg.phase == "drop" then
				state.drop = nil
				if carried and type(target_id) == "string" and state.tab ~= nil then
					if carried.kind == "tab" and type(carried.tab) == "string" then
						local zone = zone_at(msg.x or 0.5, msg.y or 0.5, false)
						return state, {
							{ to = STRIP, msg = { tab_into_pane = { source_tab = carried.tab, target = target_id, zone = zone } } },
						}
					elseif type(carried.pane) == "string" then
						local zone = zone_at(msg.x or 0.5, msg.y or 0.5, true)
						if would_move_change(state.tab.root, carried.pane, target_id, zone) then
							return state, {
								{ to = STRIP, msg = { pane_move = { source = carried.pane, target = target_id, zone = zone } } },
							}
						end
					end
				end
			end
		elseif msg.action == "carry_end" then
			state.drop = nil
			return state, { { to = STRIP, msg = { action = "carry_end" } } }
		elseif type(msg.split) == "string" or type(msg.close_pane) == "string" or type(msg.focus_pane) == "string" or type(msg.zoom_pane) == "string" then
			return state, { { to = STRIP, msg = msg } }
		elseif type(msg.open) == "string" and is_markdown(msg.open) then
			-- From the explorer.
			local root = if type(msg.root) == "string" then msg.root else nil
			return ask(
				state,
				"component:markdown-editor",
				{ path = msg.open, root = root },
				string.match(msg.open, "([^/]+)$")
			)
		elseif type(msg.open_link) == "string" then
			-- A link in a markdown tab: a web page, or another file.
			local url: string = msg.open_link
			if string.match(url, "^https?://") then
				return ask(state, "component:browser", { url = url })
			end
			if string.match(url, "^%a[%w+.-]*:") or string.sub(url, 1, 1) == "#" then
				return -- mailto:, an anchor in the page: nothing to open here.
			end
			local path = resolve(msg.from or "", (string.gsub(url, "[?#].*$", "")))
			if path and is_markdown(path) then
				local root = if type(msg.root) == "string" then msg.root else nil
				return ask(
					state,
					"component:markdown-editor",
					{ path = path, root = root },
					string.match(path, "([^/]+)$")
				)
			end
		end
	end,

	view = function(state: State, app)
		-- As the shell decides: the title bar over the center (the layout
		-- menu's choice, or always for curved tabs) meets the card.
		local chosen = state.looks or {}
		local tabs = chosen.tabs or (app.looks and app.looks.tabs)
		local joined = tabs == "curved" or chosen.layout == "joined"
		local can_move = state.tab ~= nil and (state.tab.root ~= nil or (state.count or 0) > 1)
		local movable = can_move and app.modifiers.secondary
		local files = app.files

		local content = tab_view {
			tab = state.tab,
			kinds = app.kinds,
			scope = SCOPE,
			drop_target = state.drop and state.drop.target,
			drop_zone = state.drop and state.drop.zone,
			movable = movable,
			default_cwd = if files and files.available then files.cwd or files.path else nil,
			wait_cwd = files == nil,
		}

		local hint = movable and not state.drop and ui.row {
			float = { at = "bottom", inset = 22 },
			justify = "center",
			ui.row {
				class = "pane-move-hint",
				hug = true,
				align = "center",
				ui.text {
					if app.window.platform == "macos" then "⌘ Drag any pane to move" else "Ctrl Drag any pane to move",
					size = "small",
					weight = "medium",
					tone = "accent",
				},
			},
		}

		return ui.panel {
			-- The strip sits on the card: the selected tab runs on into it
			-- (`.tab-card-joined` in style.luau).
			class = if joined then "tab-card-joined" else nil,
			grow = true,
			gap = "none",
			padding = "none",
			content,
			hint,
		}
	end,
}
