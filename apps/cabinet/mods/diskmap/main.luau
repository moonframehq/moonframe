-- Cabinet's native Storage Map pane: backed by `provider:diskmap`
-- (`disktree-scanner` + `disktree-core`). Scans the opened folder on demand,
-- renders nested squarified treemap tiles or a ranked table, surfaces
-- reclaimable directories, and cancels all work immediately on close.

local treemap = use "diskmap-treemap"

local PROVIDER = "provider:diskmap"
local MAP_WIDTH = 340
local MAP_HEIGHT = 240

type State = {
	active: boolean,
	path: string,
	sel: string?,
	table_mode: boolean,
}

-- Keep the provider snapshot available to actions without persisting its rows and tiles.
local snapshot: any = {}

local function base(path: string): string
	return string.match(path, "([^/]+)$") or path
end

local function parent(path: string): string
	-- A backslash is a valid character in a Unix file name.
	if string.sub(path, 1, 1) == "/" then
		local p = string.match(path, "^(.*)/[^/]+$")
		return if p and p ~= "" then p else "/"
	end
	local p = string.match(path, "^(.*)[/\\][^/\\]+$")
	if not p then return path end
	return if string.match(p, "%a:$") then p .. "\\" else p
end

local function keyid(path: string): string
	return string.sub((string.gsub(path, "[^%w_%-]", "_")), -60)
end

local function index_of(nodes: { any }, path: string?): number
	for i, n in nodes do
		if n.path == path then return i end
	end
	return 0
end

local function step(state: State, by: number): (State, { any })
	local nodes = snapshot.nodes or {}
	if #nodes == 0 then return state, {} end
	local i = index_of(nodes, state.sel) + by
	if i < 1 then i = #nodes elseif i > #nodes then i = 1 end
	state.sel = nodes[i].path
	return state, {}
end

local function node_metric_value(node: any, metric: string): number
	if metric == "apparent" then return node.apparent or 0
	elseif metric == "files" then return node.files or 0
	end
	return node.allocated or 0
end

local function node_metric_label(node: any, metric: string): string
	if metric == "apparent" then return node.apparent_label or ""
	elseif metric == "files" then return tostring(node.files or 0)
	end
	return node.allocated_label or ""
end

local function bar(frac: number, reclaimable: boolean): any
	local w = math.max(2, math.floor(math.min(1, math.max(0, frac)) * 84))
	local color = if reclaimable then "#f59e0b/75" else "#3b82f6/70"
	return ui.row { width = 88, gap = "none", ui.column { width = w, height = 6, style = { background = color, radius = 3 } } }
end

local function volume_strip(vol: any): any
	if vol == nil or (vol.total or 0) <= 0 then return nil end
	local used = math.min(1, math.max(0, vol.used_fraction or 0))
	local fill = math.max(2, math.floor(used * 332))
	local extra = if (vol.purgeable or 0) > 0 then " (" .. tostring(vol.purgeable_label) .. " purgeable)" else ""
	local caption = tostring(vol.headline_label) .. " " .. tostring(vol.headline_kind) .. " of " .. tostring(vol.total_label) .. extra
	return ui.column {
		gap = "small",
		style = { padding = { 4, 10, 6, 10 } },
		border = "bottom",
		ui.row {
			height = 5,
			surface = "muted",
			style = { radius = 3 },
			ui.column { width = fill, height = 5, style = { background = "#3b82f6/75", radius = 3 } },
		},
		ui.text { caption, size = "small", tone = "muted", truncate = true },
	}
end

local function root_strip(dm: any, fallback_path: string): any
	local scanning = dm.scanning == true
	local title = if dm.root_name and dm.root_name ~= "" then dm.root_name else base(fallback_path)
	local line: string
	if scanning then
		local p = dm.progress
		if p then
			line = (if dm.freshness == "stale" or dm.freshness == "updating" then "Refreshing · " else "Scanning · ")
				.. tostring(p.files) .. " files · " .. tostring(p.bytes_label)
		else
			line = "Scanning…"
		end
	elseif dm.state == "error" then
		line = tostring(dm.error or "Could not scan folder")
	elseif dm.state == "canceled" then
		line = "Scan canceled"
	elseif dm.total then
		local speed = if dm.elapsed_ms ~= nil then " · " .. tostring(dm.elapsed_ms) .. " ms" else ""
		local tag = if dm.freshness == "fresh" then " · cached" else ""
		line = tostring(dm.total.items) .. " items" .. speed .. tag
		-- The map from before still shows.
		local from = " · sizes from " .. tostring(dm.scanned_label or "before")
		if dm.freshness == "error" then
			line = "Could not refresh" .. from
		elseif dm.freshness == "cached" then
			line = "Refresh canceled" .. from
		end
	else
		line = "Ready"
	end

	local actions: { any } = {}
	if scanning then
		table.insert(actions, ui.button { "Cancel", small = true, variant = "ghost", msg = { diskmap_cancel = true } })
	else
		table.insert(actions, ui.button { icon = "refresh-cw", small = true, variant = "ghost", msg = { diskmap_rescan = true } })
		table.insert(actions, ui.button { icon = "trash-2", small = true, variant = "ghost", msg = { diskmap_clear_cache = true } })
	end

	local warn: any = nil
	if (dm.errors or 0) > 0 and not scanning then
		warn = ui.text {
			tostring(dm.errors) .. " unreadable items skipped (permissions).",
			size = "small",
			tone = "warning",
			wrap = true,
		}
	end

	return ui.column {
		gap = "small",
		padding = "small",
		border = "bottom",
		ui.row {
			gap = "small",
			align = "center",
			ui.icon { "hard-drive", size = "small", tone = "muted" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { title, size = "small", weight = "medium", truncate = true },
				ui.text { line, size = "small", tone = "muted", truncate = true },
			},
			table.unpack(actions),
		},
		warn,
	}
end

local function find_selected(dm: any, sel: string?): any
	if sel == nil or sel == "" then return nil end
	for _, n in dm.nodes or {} do
		if n.path == sel then return n end
	end
	for _, t in dm.tiles or {} do
		if t.path == sel then return t end
	end
	return nil
end

local function reveal(state: State, path: string): (State, { any })
	local entry = find_selected(snapshot, path)
	if not entry then return state, {} end
	local folder = if entry.dir then path else parent(path)
	return state, { { to = "browser", msg = { go = folder, select = if entry.dir then nil else path } } }
end

local function findings_section(findings: { any }): any
	if #findings == 0 then return nil end
	local rows: { any } = {
		ui.text { "Worth a look (reclaimable)", size = "small", weight = "medium", tone = "muted" },
	}
	for _, f in findings do
		table.insert(rows, ui.row {
			gap = "small",
			align = "center",
			msg = { diskmap_focus = f.path },
			style = { padding = { 3, 6 }, radius = 6 },
			ui.icon { "sparkles", size = "small", tone = "warning" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { f.name, size = "small", truncate = true },
				ui.text { f.reason, size = "small", tone = "muted", truncate = true },
			},
			ui.text { f.bytes_label, size = "small", weight = "medium" },
		})
	end
	return ui.column {
		gap = "none",
		padding = "small",
		border = "top",
		table.unpack(rows),
	}
end

return mod {
	init = function(): State
		return {
			active = false,
			path = "",
			sel = nil,
			table_mode = false,
		}
	end,

	subscribe = { "provider/diskmap" },

	keys = {
		["secondary-alt-left"] = "diskmap-prev",
		["secondary-alt-right"] = "diskmap-next",
		["secondary-alt-up"] = "diskmap-out",
		["secondary-alt-down"] = "diskmap-in",
		["secondary-alt-enter"] = "diskmap-reveal",
	},

	update = function(state: State, msg: any)
		if msg == "close" then
			snapshot = {}
			state.active = false
			state.sel = nil
			return state, { { to = PROVIDER, msg = "close" } }
		end
		if type(msg) == "table" and msg.topic == "provider/diskmap" then
			snapshot = if state.active then msg.value or {} else {}
			return state
		elseif type(msg) == "table" and msg.view ~= nil then
			local path = tostring(msg.path or "")
			if path == "" or path == "close" then
				state.active = false
				return state, { { to = PROVIDER, msg = "close" } }
			end
			-- Refreshing a zoomed folder makes it the new root. Only focus changes keep the old root.
			local same_root = snapshot.root == nil or snapshot.root == path or snapshot.requested_root == path
			if state.active and state.path == path and same_root
				and snapshot.state ~= "error" and snapshot.state ~= "canceled" then return end
			snapshot = {}
			state.active = true
			state.path = path
			state.sel = nil
			return state, {
				{ to = PROVIDER, msg = { scan = path, viewport = { width = MAP_WIDTH, height = MAP_HEIGHT } } },
			}
		end
		if not state.active then return end
		if type(msg) ~= "table" then
			if msg == "diskmap-next" then return step(state, 1)
			elseif msg == "diskmap-prev" then return step(state, -1)
			elseif msg == "diskmap-out" then
				local crumbs = snapshot.breadcrumbs or {}
				if #crumbs < 2 then return end
				state.sel = nil
				return state, { { to = PROVIDER, msg = { focus = crumbs[#crumbs - 1].path } } }
			elseif msg == "diskmap-in" and state.sel then
				local entry = find_selected(snapshot, state.sel)
				if entry and entry.dir then
					state.sel = nil
					return state, { { to = PROVIDER, msg = { focus = entry.path } } }
				end
			elseif msg == "diskmap-reveal" and state.sel then
				return reveal(state, state.sel)
			end
			return
		end
		if msg.diskmap_pick ~= nil then
			local picked = tostring(msg.diskmap_pick)
			local entry = find_selected(snapshot, picked)
			if not entry then return end
			if state.sel == picked and entry.dir then
				state.sel = nil
				return state, { { to = PROVIDER, msg = { focus = picked } } }
			end
			state.sel = picked
			return state
		elseif msg.diskmap_focus ~= nil then
			state.sel = nil
			return state, { { to = PROVIDER, msg = { focus = tostring(msg.diskmap_focus) } } }
		elseif msg.diskmap_open ~= nil then
			return reveal(state, tostring(msg.diskmap_open))
		elseif msg.diskmap_table ~= nil then
			state.table_mode = msg.diskmap_table == true
			return state
		elseif msg.diskmap_metric ~= nil then
			return state, { { to = PROVIDER, msg = { metric = tostring(msg.diskmap_metric) } } }
		elseif msg.diskmap_depth ~= nil then
			return state, { { to = PROVIDER, msg = { max_depth = tonumber(msg.diskmap_depth) or 2 } } }
		elseif msg.diskmap_rescan then
			state.sel = nil
			if snapshot.focus and snapshot.focus ~= "" and snapshot.focus ~= snapshot.root then
				state.path = snapshot.focus
			end
			return state, { { to = PROVIDER, msg = { rescan = true } } }
		elseif msg.diskmap_cancel then
			return state, { { to = PROVIDER, msg = { cancel = true } } }
		elseif msg.diskmap_clear_cache then
			state.sel = nil
			return state, {
				{ to = PROVIDER, msg = { clear_cache = true } },
				{ to = PROVIDER, msg = { scan = state.path } },
			}
		end
		return nil
	end,

	view = function(state: State, app: any)
		if not state.active or state.path == "" then
			return ui.column { grow = true }
		end
		local dm = app.diskmap
		if dm == nil then
			return ui.column {
				grow = true,
				padding = "large",
				gap = "small",
				ui.text { "Starting Storage Map…", tone = "muted" },
			}
		end

		local metric = dm.metric or "allocated"
		local max_depth = dm.max_depth or 2
		local crumbs: { any } = {}
		for i, c in dm.breadcrumbs or {} do
			if i > 1 then
				table.insert(crumbs, ui.icon { "chevron-right", size = "small", tone = "muted" })
			end
			table.insert(crumbs, ui.button { c.name, small = true, variant = "ghost", msg = { diskmap_focus = c.path } })
		end

		local summary = if dm.scanning then "Measuring…" else "Empty folder"
		if dm.total then
			summary = tostring(dm.total.allocated_label) .. " on disk · "
				.. tostring(dm.total.apparent_label) .. " logical · "
				.. tostring(dm.total.items) .. " items"
		end

		local controls = ui.row {
			gap = "small",
			align = "center",
			ui.button { "On disk", small = true, variant = if metric == "allocated" then "outline" else "ghost", msg = { diskmap_metric = "allocated" } },
			ui.button { "Logical", small = true, variant = if metric == "apparent" then "outline" else "ghost", msg = { diskmap_metric = "apparent" } },
			ui.button { "Files", small = true, variant = if metric == "files" then "outline" else "ghost", msg = { diskmap_metric = "files" } },
			ui.spacer(),
			ui.button {
				if max_depth > 1 then "Nested" else "Flat",
				small = true,
				variant = "ghost",
				msg = { diskmap_depth = if max_depth > 1 then 1 else 2 },
			},
			ui.button { icon = "layout-grid", small = true, variant = if state.table_mode then "ghost" else "outline", msg = { diskmap_table = false } },
			ui.button { icon = "list", small = true, variant = if state.table_mode then "outline" else "ghost", msg = { diskmap_table = true } },
		}

		local header = ui.column {
			gap = "small",
			padding = "small",
			#crumbs > 0 and ui.row { wrap = true, gap = "none", align = "center", table.unpack(crumbs) } or nil,
			ui.text { summary, size = "small", tone = "muted", wrap = true },
			controls,
		}

		local tiles = dm.tiles or {}
		local nodes = dm.nodes or {}
		local body: any
		if dm.state == "error" and #tiles == 0 then
			body = ui.text { tostring(dm.error or "Could not scan folder."), tone = "warning", wrap = true, style = { padding = { 8, 12 } } }
		elseif state.table_mode then
			if #nodes == 0 then
				body = ui.text { if dm.scanning then "Scanning…" else "Nothing here.", tone = "muted", style = { padding = { 8, 12 } } }
			else
				local top = node_metric_value(nodes[1], metric)
				body = ui.list {
					id = "diskmap-table",
					grow = true,
					count = #nodes,
					row_height = 30,
					row = function(i: number)
						local n = nodes[i]
						local val = node_metric_value(n, metric)
						return ui.row {
							key = keyid(n.path),
							gap = "small",
							align = "center",
							selected = n.path == state.sel,
							msg = { diskmap_pick = n.path },
							style = { padding = { 2, 10 }, radius = 6 },
							ui.icon {
								if n.dir then "folder" else "file",
								size = "small",
								tone = if n.reclaimable then "warning" else "muted",
							},
							ui.column { grow = true, ui.text { n.name, truncate = true, size = "small" } },
							bar(if top > 0 then val / top else 0, n.reclaimable == true),
							ui.column { width = 62, ui.text { node_metric_label(n, metric), size = "small" } },
						}
					end,
				}
			end
		elseif #tiles == 0 then
			body = ui.column {
				padding = "large",
				gap = "small",
				align = "center",
				justify = "center",
				dm.scanning and ui.icon { "loader", spin = true, tone = "muted" } or nil,
				ui.text { if dm.scanning then "Scanning " .. base(state.path) .. "…" else "No measured files here.", tone = "muted" },
			}
		else
			body = ui.column {
				padding = "small",
				gap = "small",
				treemap {
					tiles = tiles,
					metric = metric,
					selected = state.sel,
					width = MAP_WIDTH,
					height = MAP_HEIGHT,
				},
			}
		end

		local selected = find_selected(dm, state.sel)
		local action: any = nil
		if selected then
			local detail = tostring(selected.allocated_label or "") .. " on disk · " .. tostring(selected.apparent_label or "") .. " logical"
			if selected.reclaimable and selected.reclaim_reason then
				detail ..= " · " .. tostring(selected.reclaim_reason)
			end
			action = ui.row {
				gap = "small",
				align = "center",
				padding = "small",
				border = "top",
				ui.column {
					grow = true,
					gap = "none",
					ui.text { selected.name, size = "small", weight = "medium", truncate = true },
					ui.text { detail, size = "small", tone = "muted", truncate = true },
				},
				selected.dir and ui.button { "Open map", small = true, msg = { diskmap_focus = selected.path } } or nil,
				ui.button { "Show in Cabinet", small = true, variant = "primary", msg = { diskmap_open = selected.path } },
			}
		end

		return ui.column {
			grow = true,
			gap = "none",
			root_strip(dm, state.path),
			volume_strip(dm.volume),
			header,
			body,
			action,
			findings_section(dm.findings or {}),
			ui.text {
				table.concat(dm.notes or {}, " "),
				size = "small",
				tone = "muted",
				wrap = true,
				style = { padding = { 4, 12 } },
			},
		}
	end,
}
