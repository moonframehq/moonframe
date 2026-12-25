-- Cabinet's catalog panel: typed recursive search, storage treemap and recent
-- changes over one opt-in local index (providers/catalog). The shell mounts it
-- as `ui.mount "catalog"`, sends { view = "search" | "storage" | "history",
-- path = <current folder> } or "close", and gets { go = path } sent to the
-- browser here. Nothing is scanned until the user indexes a folder.

local setup = use "catalog-setup"
local chips = use "catalog-chips"
local results = use "catalog-results"
local treemap = use "catalog-treemap"
local history = use "catalog-history"
local python_missing = use "cabinet-python-missing"

local PROVIDER = "provider:catalog"
local PAGE = 100

type State = {
	active: boolean,
	view: string,
	path: string,
	query: string,
	seq: number,
	limit: number,
	everywhere: boolean,
	focus: string,
	sel: string?,
	table_mode: boolean,
	since_visit: boolean,
	confirm: string?,
	search: any,
	nodes: { any },
	items: { any },
	error: string?,
}

local function base(path: string): string
	return string.match(path, "([^/]+)$") or path
end

local function keyid(path: string): string
	return string.sub((string.gsub(path, "[^%w_%-]", "_")), -60)
end

local function parent(path: string): string
	local p = string.match(path, "^(.*)/[^/]+$")
	if p == nil or p == "" then return "/" end
	return p
end

local function root_for(roots: any, path: string): any
	local best: any = nil
	for _, r in roots or {} do
		local p = r.path
		if path == p or string.sub(path, 1, #p + 1) == p .. "/" then
			if best == nil or #p > #best.path then best = r end
		end
	end
	return best
end

local function close_sends(): { any }
	return { { to = PROVIDER, msg = { search = false, storage = false, history = false } } }
end

local function request(state: State): { any }
	if state.path == "" then return {} end
	if state.view == "search" then
		if state.query == "" then return { { to = PROVIDER, msg = { search = false } } } end
		local scope: string? = if state.everywhere then nil else state.path
		return { { to = PROVIDER, msg = { search = { id = state.seq, query = state.query, scope = scope, limit = state.limit } } } }
	elseif state.view == "storage" then
		return { { to = PROVIDER, msg = { storage = { path = state.focus } } } }
	end
	return { { to = PROVIDER, msg = { history = { path = state.path, since = if state.since_visit then "visit" else nil, limit = 300 } } } }
end

local function index_of(nodes: { any }, path: string?): number
	for i, n in nodes do
		if n.path == path then return i end
	end
	return 0
end

local function step(state: State, by: number): (State, { any })
	if #state.nodes == 0 then return state, {} end
	local i = index_of(state.nodes, state.sel) + by
	if i < 1 then i = #state.nodes elseif i > #state.nodes then i = 1 end
	state.sel = state.nodes[i].path
	return state, {}
end

local function drill(state: State, path: string): (State, { any })
	state.focus = path
	state.sel = nil
	state.nodes = {}
	return state, request(state)
end

local function go_target(state: State, path: string): { any }
	local rows = if state.view == "search" then (state.search and state.search.results) or {}
		elseif state.view == "history" then state.items else state.nodes
	for _, row in rows do
		if row.path == path and row.kind ~= "removed" then
			local target = if row.dir then { go = path } else { go = parent(path), select = path }
			return { { to = "browser", msg = target } }
		end
	end
	return {}
end

-- One compact line about the covering root, with its actions.
local function root_strip(state: State, cat: any, root: any): any
	local busy = cat.busy
	local scanning = busy ~= nil and busy.root == root.path
	local line: string
	if scanning then
		line = (if root.state == "paused" then "Paused (busy system) · " else "Scanning · ") .. tostring(busy.entries) .. " items"
	elseif root.state == "queued" then
		line = "Waiting to scan"
	else
		line = tostring(root.entries) .. " items · scanned " .. tostring(root.scanned_label)
	end
	local note: any = nil
	if root.incomplete and not scanning then
		note = ui.text { "Incomplete: " .. tostring(root.reason or "some folders were not read") .. ". Results may be missing.", size = "small", tone = "warning", wrap = true }
	end
	local actions: { any } = {}
	if scanning then
		table.insert(actions, ui.button { "Cancel", small = true, variant = "ghost", msg = { catalog_cancel = true } })
	else
		table.insert(actions, ui.button { icon = "refresh-cw", small = true, variant = "ghost", msg = { catalog_rescan = root.path } })
		if state.confirm == root.path then
			table.insert(actions, ui.button { "Remove index and history", small = true, variant = "danger", msg = { catalog_remove = root.path } })
		else
			table.insert(actions, ui.button { icon = "trash-2", small = true, variant = "ghost", msg = { catalog_confirm = root.path } })
		end
	end
	return ui.column {
		gap = "small",
		padding = "small",
		border = "bottom",
		ui.row {
			gap = "small",
			align = "center",
			ui.icon { "database", size = "small", tone = "muted" },
			ui.column { grow = true, gap = "none",
				ui.text { base(root.path), size = "small", weight = "medium", truncate = true },
				ui.text { line, size = "small", tone = "muted", truncate = true } },
			table.unpack(actions),
		},
		note,
	}
end

local function coverage_note(s: any): any
	if s ~= nil and s.incomplete then
		return ui.text { "Coverage is incomplete: the index may miss files (limits, permissions or a scan in progress).", size = "small", tone = "warning", wrap = true, style = { padding = { 2, 12 } } }
	end
	return nil
end

local function search_view(state: State, app: any, cat: any, root: any): any
	local s = state.search
	if s and s.request and s.request.query ~= state.query then s = nil end
	local status = "Type to search this folder and everything below it. Try: videos larger than 1GB, pdf modified yesterday, name:invoice ext:pdf."
	if state.query ~= "" then
		if s == nil or s.state == "counting" then
			status = if s and #s.results > 0 then tostring(#s.results) .. "+ results, counting…" else "Searching…"
		elseif s.state == "no_root" then
			status = "This folder is outside the indexed folders."
		else
			local total = tostring(s.total or #s.results) .. (if s.total_capped then "+" else "")
			status = total .. (if s.total == 1 then " result" else " results")
			if s.more then status ..= ", showing " .. tostring(#s.results) end
			status ..= " · index as of " .. tostring(root.scanned_label)
		end
	end
	local notes: { any } = {}
	for _, n in (s and s.notes) or {} do
		table.insert(notes, ui.text { n, size = "small", tone = "muted", wrap = true, style = { padding = { 2, 12 } } })
	end
	return ui.column {
		grow = true,
		gap = "none",
		ui.column {
			padding = "small",
			gap = "small",
			ui.input {
				id = "catalog-query",
				value = state.query,
				placeholder = if state.everywhere then "Search all indexed folders" else "Search in " .. base(state.path) .. " and subfolders",
				focus = true,
				change = { query_text = "" },
				submit = { catalog_submit = true },
				keys = { escape = { catalog_clear = true } },
			},
			ui.row { gap = "small", align = "center",
				ui.button { "This folder", small = true, variant = if state.everywhere then "ghost" else "outline", msg = { catalog_scope = false } },
				ui.button { "All indexed", small = true, variant = if state.everywhere then "outline" else "ghost", msg = { catalog_scope = true } } },
		},
		if s then chips { chips = s.chips, rest = s.rest } else nil,
		ui.text { status, size = "small", tone = "muted", wrap = true, style = { padding = { 2, 12 } } },
		coverage_note(s),
		table.unpack(notes),
		if s and #s.results > 0 then results {
			results = s.results,
			selected = state.sel,
			home = app.fs and app.fs.home,
		} else ui.column { grow = true },
	}
end

local function bar(frac: number): any
	local w = math.max(2, math.floor(frac * 90))
	return ui.row { width = 96, gap = "none", ui.column { width = w, height = 6, style = { background = "#3b82f6/70", radius = 3 } } }
end

local function storage_view(state: State, app: any, cat: any, root: any): any
	local s = cat.storage
	if s and s.request and s.request.path ~= state.focus then s = nil end
	-- Breadcrumbs from the root down to the focused folder.
	local crumbs: { any } = { ui.button { base(root.path), small = true, variant = "ghost", msg = { catalog_focus = root.path } } }
	local rel = string.sub(state.focus, #root.path + 2)
	local acc = root.path
	for part in string.gmatch(rel, "[^/]+") do
		acc = acc .. "/" .. part
		table.insert(crumbs, ui.icon { "chevron-right", size = "small", tone = "muted" })
		table.insert(crumbs, ui.button { part, small = true, variant = "ghost", msg = { catalog_focus = acc } })
	end
	local summary = "Calculating…"
	if s and s.total then
		summary = s.total.allocated_label .. " on disk · " .. s.total.logical_label .. " logical · " .. tostring(s.total.items) .. " items"
	end
	local header = ui.column { gap = "small", padding = "small",
		ui.row { wrap = true, gap = "none", align = "center", table.unpack(crumbs) },
		ui.row { gap = "small", align = "center",
			ui.column { grow = true, ui.text { summary, size = "small", tone = "muted", wrap = true } },
			ui.button { icon = "layout-grid", small = true, variant = if state.table_mode then "ghost" else "outline", msg = { catalog_table = false } },
			ui.button { icon = "list", small = true, variant = if state.table_mode then "outline" else "ghost", msg = { catalog_table = true } } },
	}
	if s == nil or s.state ~= "ready" then
		return ui.column { grow = true, gap = "none", header,
			ui.text { if s and s.state == "no_root" then "Outside the indexed folders." else "Loading…", tone = "muted", style = { padding = { 8, 12 } } } }
	end
	local selected: any = nil
	for _, n in s.nodes do
		if n.path == state.sel then selected = n end
	end
	local body: any
	if #s.nodes == 0 then
		body = ui.text { "Nothing indexed here.", tone = "muted", style = { padding = { 8, 12 } } }
	elseif state.table_mode then
		local top = s.nodes[1].allocated
		body = ui.list {
			id = "catalog-storage-table",
			grow = true,
			count = #s.nodes,
			row_height = 30,
			row = function(i: number)
				local n = s.nodes[i]
				return ui.row { key = keyid(n.path), gap = "small", align = "center", selected = n.path == state.sel,
					msg = { catalog_pick = n.path }, style = { padding = { 2, 12 }, radius = 6 },
					ui.icon { if n.dir then "folder" else "file", size = "small", tone = "muted" },
					ui.column { grow = true, ui.text { n.name, truncate = true, size = "small" } },
					bar(if top > 0 then n.allocated / top else 0),
					ui.column { width = 64, ui.text { n.allocated_label, size = "small" } } }
			end,
		}
	else
		body = ui.column { padding = "small", gap = "small", treemap { nodes = s.nodes, other = s.other, selected = state.sel, width = 340, height = 240 } }
	end
	local action: any = nil
	if selected then
		local links = if selected.hardlinks > 0 then " · hard links counted once" else ""
		action = ui.row { gap = "small", align = "center", padding = "small", border = "top",
			ui.column { grow = true, gap = "none",
				ui.text { selected.name, size = "small", weight = "medium", truncate = true },
				ui.text { selected.allocated_label .. " on disk · " .. selected.logical_label .. " logical" .. links, size = "small", tone = "muted", truncate = true } },
			selected.dir and ui.button { "Open map", small = true, msg = { catalog_drill = selected.path } } or nil,
			ui.button { "Show in Cabinet", small = true, variant = "primary", msg = { catalog_open = selected.path } } }
	end
	return ui.column { grow = true, gap = "none", header, coverage_note(s), body, action,
		ui.text { table.concat(s.notes or {}, " "), size = "small", tone = "muted", wrap = true, style = { padding = { 4, 12 } } } }
end

local function history_view(state: State, app: any, cat: any, root: any): any
	local h = cat.history
	if h and h.request and h.request.path ~= state.path then h = nil end
	local head = ui.row { gap = "small", align = "center", padding = "small",
		ui.button { "Since last visit", small = true, variant = if state.since_visit then "outline" else "ghost", msg = { catalog_since = true } },
		ui.button { "All retained", small = true, variant = if state.since_visit then "ghost" else "outline", msg = { catalog_since = false } },
		ui.spacer(),
		ui.button { "Mark seen", small = true, variant = "ghost", msg = { catalog_seen = root.path } },
		ui.button { icon = "eraser", small = true, variant = "ghost", msg = { catalog_clear_history = root.path } } }
	if h == nil or h.state ~= "ready" then
		return ui.column { grow = true, gap = "none", head, ui.text { "Loading…", tone = "muted", style = { padding = { 8, 12 } } } }
	end
	local scans = h.scans or {}
	local info: string
	if #scans <= 1 then
		info = "Baseline recorded. Changes appear after the next rescan."
	else
		info = "Compared scans from " .. tostring(scans[2].at_label) .. " to " .. tostring(scans[1].at_label) .. "."
		if not scans[1].complete then info ..= " The latest scan was incomplete." end
	end
	if state.since_visit then
		info ..= if root.visited_label and root.visited_label ~= "" then " Since your visit " .. root.visited_label .. "." else " No earlier visit marked."
	end
	return ui.column { grow = true, gap = "none", head,
		ui.text { info, size = "small", tone = "muted", wrap = true, style = { padding = { 2, 12 } } },
		coverage_note(h),
		if #h.items == 0 then ui.text { "No recorded changes.", tone = "muted", style = { padding = { 8, 12 } } }
		else history { items = h.items, scans = scans, selected = state.sel },
		ui.text { table.concat(h.notes or {}, " "), size = "small", tone = "muted", wrap = true, style = { padding = { 4, 12 } } } }
end

return mod {
	init = function(): State
		return {
			active = false, view = "search", path = "", query = "", seq = 0, limit = PAGE, everywhere = false,
			focus = "", sel = nil, table_mode = false, since_visit = false, confirm = nil, search = nil,
			nodes = {}, items = {}, error = nil,
		}
	end,

	subscribe = { "provider/catalog" },

	keys = {
		["secondary-alt-left"] = "catalog-prev",
		["secondary-alt-right"] = "catalog-next",
		["secondary-alt-up"] = "catalog-out",
		["secondary-alt-down"] = "catalog-in",
		["secondary-alt-enter"] = "catalog-reveal",
	},

	update = function(state: State, msg: any)
		if msg == "close" then
			state.active = false
			state.confirm = nil
			return state, close_sends()
		end
		if type(msg) == "table" and msg.topic == "provider/catalog" then
			local v = msg.value
			if v then
				state.search = v.search
				state.nodes = if v.storage and v.storage.nodes then v.storage.nodes else {}
				state.items = if v.history and v.history.items then v.history.items else {}
				state.error = v.error
			end
			return state
		elseif type(msg) == "table" and msg.view ~= nil then
			local path = tostring(msg.path or "")
			if path == "" or path == "close" then
				state.active = false
				return state, close_sends()
			end
			if state.path ~= path then
				state.query = ""
				state.search = nil
			end
			state.active = true
			state.view, state.path, state.focus = tostring(msg.view), path, path
			state.sel, state.nodes, state.confirm, state.limit = nil, {}, nil, PAGE
			return state, request(state)
		end
		if not state.active then return end
		if type(msg) ~= "table" then
			if msg == "catalog-next" then return step(state, 1)
			elseif msg == "catalog-prev" then return step(state, -1)
			elseif msg == "catalog-out" and state.view == "storage" and state.focus ~= "/" then
				return drill(state, parent(state.focus))
			elseif msg == "catalog-in" and state.view == "storage" and state.sel then
				for _, n in state.nodes do
					if n.path == state.sel and n.dir then return drill(state, n.path) end
				end
			elseif msg == "catalog-reveal" and state.sel then
				return state, go_target(state, state.sel)
			end
			return
		end
		if msg.query_text ~= nil then
			state.query = tostring(msg.value or "")
			state.seq += 1
			state.sel = nil
			state.limit = PAGE
			return state, request(state)
		elseif msg.catalog_submit and state.view == "search" then
			local search = state.search
			if search and search.request and search.request.query == msg.value and state.query == msg.value and search.results and search.results[1] then
				return state, go_target(state, search.results[1].path)
			end
		elseif msg.catalog_clear then
			state.query = ""
			return state, request(state)
		elseif msg.catalog_scope ~= nil then
			state.everywhere = msg.catalog_scope == true
			return state, request(state)
		elseif msg.catalog_drop ~= nil then
			local s = state.search
			if s and s.chips then
				local parts: { string } = {}
				for _, c in s.chips do
					if c.id ~= msg.catalog_drop then table.insert(parts, c.text) end
				end
				if s.rest and s.rest ~= "" then table.insert(parts, s.rest) end
				state.query = table.concat(parts, " ")
				state.seq += 1
				return state, request(state)
			end
		elseif msg.catalog_pick ~= nil then
			local path = tostring(msg.catalog_pick)
			-- Search and history rows open at once; storage selects first, then opens.
			if state.view ~= "storage" then
				state.sel = path
				return state, go_target(state, path)
			end
			state.sel = path
			return state
		elseif msg.catalog_open ~= nil then
			return state, go_target(state, tostring(msg.catalog_open))
		elseif msg.catalog_drill ~= nil then
			return drill(state, tostring(msg.catalog_drill))
		elseif msg.catalog_focus ~= nil then
			return drill(state, tostring(msg.catalog_focus))
		elseif msg.catalog_table ~= nil then
			state.table_mode = msg.catalog_table == true
			return state
		elseif msg.catalog_since ~= nil then
			state.since_visit = msg.catalog_since == true
			return state, request(state)
		elseif msg.catalog_add ~= nil then
			return state, { { to = PROVIDER, msg = { add_root = tostring(msg.catalog_add) } } }
		elseif msg.catalog_rescan ~= nil then
			return state, { { to = PROVIDER, msg = { rescan = tostring(msg.catalog_rescan) } } }
		elseif msg.catalog_cancel then
			return state, { { to = PROVIDER, msg = { cancel = true } } }
		elseif msg.catalog_confirm ~= nil then
			state.confirm = tostring(msg.catalog_confirm)
			return state
		elseif msg.catalog_remove ~= nil then
			state.confirm = nil
			return state, { { to = PROVIDER, msg = { remove_root = tostring(msg.catalog_remove) } } }
		elseif msg.catalog_seen ~= nil then
			return state, { { to = PROVIDER, msg = { seen = tostring(msg.catalog_seen) } } }
		elseif msg.catalog_clear_history ~= nil then
			return state, {
				{ to = PROVIDER, msg = { clear_history = tostring(msg.catalog_clear_history) } },
				{ to = PROVIDER, msg = { history = { path = state.path, since = if state.since_visit then "visit" else nil } } },
			}
		end
		return nil
	end,

	view = function(state: State, app: any)
		local cat = app.catalog
		if not state.active or state.path == "" then
			return ui.column { grow = true }
		end
		-- An optional provider: without Python 3 it ends, and its data goes.
		local run = app.providers and app.providers.catalog
		if run and run.why ~= nil then
			local feature = ({ search = "Search Folder", history = "Recent Changes" })[state.view] or "The catalog"
			return python_missing { feature = feature, reason = run.reason }
		end
		if cat == nil then
			return ui.column { grow = true, padding = "large", ui.text { "Starting the catalog…", tone = "muted" } }
		end
		if cat.available == false then
			return ui.column { grow = true, padding = "large", gap = "small",
				ui.text { "The catalog is unavailable.", weight = "semibold" },
				ui.text { tostring(cat.error or "Needs python3."), size = "small", tone = "muted", wrap = true } }
		end
		local root = root_for(cat.roots, state.path)
		if root == nil then
			return setup { path = state.path, limit = cat.limits and cat.limits.max_entries, error = cat.error }
		end
		local body: any
		if root.state == "new" or root.state == "queued" or (root.entries == 0 and root.state == "scanning") then
			body = ui.column { grow = true, padding = "large", gap = "small", justify = "center", align = "center",
				ui.icon { "loader", spin = true, tone = "muted" },
				ui.text { "Indexing " .. base(root.path) .. "…", tone = "muted" } }
		elseif state.view == "storage" then
			body = storage_view(state, app, cat, root)
		elseif state.view == "history" then
			body = history_view(state, app, cat, root)
		else
			body = search_view(state, app, cat, root)
		end
		return ui.column { grow = true, gap = "none", root_strip(state, cat, root), body }
	end,
}
