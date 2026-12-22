-- Main file browser: List, Icons, Miller Columns, and Gallery views,
-- navigation history, live filename filter, keyboard nav, and Quick Look.

local cabinet_browser = use "cabinet-browser"

type Visit = { path: string, selected: string?, id: string?, index: number?, offset: number?, strip: number?, selection: any, anchor: number?, revision: number? }

type State = {
	tab: number, scroll: any, offset: number, jump: number?, expanded: { string },
	drag: { src: string, paths: { string }, origin: string, position: number, alt: boolean? }?, spring: number?, hover: string?,
	mode: string, tile_size: number, quicklook: boolean,
	modal: string?, modal_value: string, modal_target: string?, modal_target_name: string?,
	clipboard: { string }, system_clipboard: boolean, desktop: boolean, sheet: boolean?,
	reveal_id: number?, details: number?,
	current: string, home: string, history: { Visit }, restore: Visit?, history_idx: number,
	selected: string?, selected_entry: any,
	selection: { [string]: boolean }, -- path -> is directory, nil means unselected
	anchor: number?, shelf: { string }, shelf_open: boolean,
	moving: string?, move_source: string?, receipt_job: number?, ticket: number,
	filter: string, sort: string, descending: boolean, show_hidden: boolean,
	listing: {}, revision: number?, index: number?, reveal: number?,
	inspector: boolean, strip: number, viewport: any, preferred_col: number?, scrub: any,
	tool: string?, requested: string?, pending: boolean, pending_select: string?, pending_select_first: boolean?,
	playback: boolean, next_play: number, playing: any, transport: any, transport_hidden: boolean?, detached: boolean?,
	context_path: string?, follow: number?, next_follow: number, seeking: boolean?,
}

-- While a selected file is being found again, its old path may name another one.
local held: { [string]: boolean } = {
	["open-selected"] = true, ["rename-open"] = true, ["trash-selected"] = true, ["duplicate-selected"] = true, ["copy-selected"] = true,
	["copy-pathnames"] = true, ["put-back"] = true, ["package-contents"] = true, ["show-original"] = true, ["open-with"] = true,
	["shelf-add"] = true, ["quicklook-toggle"] = true, ["ctx-storage-map"] = true,
}

-- Current folder's virtual list from `provider/fs`: kept outside persisted
-- `state` because `VirtualList` is a native userdata that cannot be serialized.
local entries: any = {}

local function parent_dir(path: string): string
	local trimmed = string.gsub(path, "/+$", "")
	local parent = string.match(trimmed, "^(.*)/[^/]+$")
	return if parent and parent ~= "" then parent else "/"
end

-- Up to 4 ancestor directories leading down to `current`, for Miller columns.
-- Stops at `home` so opening your home folder starts cleanly in column 1.
local function ancestor_paths(current: string, home: string): { string }
	if current == "" or current == "/" or current == home then return {} end
	local chain = {}
	local cursor = current
	for _ = 1, 4 do
		local p = parent_dir(cursor)
		if p == cursor then break end
		table.insert(chain, 1, p)
		if p == home or p == "/" then break end
		cursor = p
	end
	return chain
end

-- Request indices in this exact listing revision. Native code resolves paths;
-- a recycled row can never direct the decoder to a different file.
local function selection_demand(state: State, sends: { any })
	if state.requested and state.index and state.revision and not state.pending then
		table.insert(sends, { to = "provider:fs", msg = { thumbs = {
			selected = state.index, revision = state.revision,
		} } })
	end
	return sends
end

local function demand(state: State, sends: { any })
	if state.pending or not state.revision then return sends end
	local first, last, size = 1, 0, 96
	if state.mode == "icons" then
		local window = state.viewport
		if not window then return sends end
		first = (window.first - 1) * window.cols + 1
		last = (window.last + 1) * window.cols
		size = window.tile
	elseif state.mode == "gallery" then
		first, last = math.max(1, state.strip - 4), state.strip + 32
	else
		return sends
	end
	table.insert(sends, { to = "provider:fs", msg = { thumbs = {
		first = first, last = last, size = size, revision = state.revision,
	} } })
	return sends
end

local function tool_sends(state: State): { any }
	if state.tool == "assistant" then
		local paths = {}
		for path in state.selection do
			if #paths >= 100 then break end
			table.insert(paths, path)
		end
		return { { to = "assistant", msg = { selection = paths } } }
	elseif state.tool == "media" then
		local file = state.selected_entry
		return { { to = "media", msg = { view = "media", path = if file and not file.dir then file.path else "" } } }
	end
	return {}
end

-- Selection is local. Only a visible preview consumer needs filesystem work.
local function preview_sends(state: State, stepping: boolean?): { any }
	local col_dir = state.mode == "columns" and state.selected_entry ~= nil and state.selected_entry.dir == true
	local visible = state.inspector or state.quicklook or (state.mode == "columns" and not col_dir) or state.mode == "gallery"
		or (state.tool == "media" and state.selected_entry ~= nil and not state.selected_entry.dir)
	local path = if visible then state.selected else nil
	local sends = tool_sends(state)
	if path == state.requested then return sends end
	state.requested = path
	selection_demand(state, sends)
	table.insert(sends, { to = "provider:fs", msg = { preview = path or false, stepping = stepping == true and not state.quicklook } })
	if state.inspector then
		table.insert(sends, { to = "inspector", msg = { expected = path or false } })
	end
	return sends
end

-- Never walk an entire virtual directory to count a selection.
local function selected_paths(state: State): { string }
	local out = {}
	for path in state.selection do
		table.insert(out, path)
	end
	if #out == 0 and state.selected then return { state.selected } end
	return out
end

local function add_unique(list: { string }, paths: { string })
	local seen = {}
	for _, p in list do
		seen[p] = true
	end
	for _, p in paths do
		if not seen[p] then
			seen[p] = true
			table.insert(list, p)
		end
	end
end

local function remove_paths(list: { string }, gone: { string }): { string }
	local drop = {}
	for _, p in gone do
		drop[p] = true
	end
	local out = {}
	for _, p in list do
		if not drop[p] then table.insert(out, p) end
	end
	return out
end

local function clear_selection(state: State): { any }
	state.selection = {}
	state.follow, state.seeking = nil, nil
	state.anchor = nil
	state.selected = nil
	state.selected_entry = nil
	state.index = nil
	state.reveal = nil
	state.quicklook = false
	local sends = preview_sends(state)
	table.insert(sends, { to = "statusbar", msg = { selected = false } })
	return sends
end

local function watch_payload(state: State, path: string): { string }
	if state.mode == "columns" then
		local paths = ancestor_paths(path, state.home)
		if state.selected_entry and state.selected_entry.dir and state.selected and state.selected ~= path then
			table.insert(paths, state.selected)
		end
		return paths
	end
	return {}
end

local function navigate_to(state: State, path: string, position: number?): { any }
	if path == "" then return {} end
	-- Reopening the current folder can legitimately publish no change.
	if path == state.current then return { { to = "provider:fs", msg = { refresh = true } } } end
	if state.history_idx > 0 then
		state.history[state.history_idx] = {
			path = state.current, index = state.index, selected = state.selected,
			id = if state.selected_entry then state.selected_entry.id else nil,
		}
	end
	state.restore = nil
	if position then
		state.history_idx = position
		state.restore = state.history[position]
	else
		while #state.history > state.history_idx do
			table.remove(state.history)
		end
		table.insert(state.history, { path = path })
		state.history_idx = #state.history
	end
	state.current = path
	state.expanded = {}
	state.offset, state.scroll = 0, nil
	state.context_path = nil
	entries = {}
	state.strip = 0
	state.pending = true
	local sends = clear_selection(state)
	table.insert(sends, { to = "provider:fs", msg = { open_dir = path, watch = watch_payload(state, path), preview = false } })
	return sends
end

local function reveal_file(state: State, folder: string, path: string): { any }
	state.pending_select = path
	-- open_dir resets the native preview even if the selected path is unchanged.
	if folder == state.current then state.requested = nil end
	local sends: { any } = if folder == state.current
		then { { to = "provider:fs", msg = { open_dir = folder, watch = watch_payload(state, folder) } } }
		else navigate_to(state, folder)
	if state.filter ~= "" then
		state.filter = ""
		table.insert(sends, { to = "shell", msg = "clear-search" })
		table.insert(sends, { to = "provider:fs", msg = { filter = "" } })
	end
	return sends
end

local function status_send(state: State, entry: any): any
	local count = #selected_paths(state)
	return { to = "statusbar", msg = { selected = { size_label = entry.size_label, count = count } } }
end

local function selection_mode(msg: any): string?
	if msg.toggle or msg.secondary or msg.cmd or msg.meta or msg.ctrl then return "toggle" end
	return if msg.range or msg.shift then "range" else nil
end

-- Only a plain selection follows a folder in Storage Map. "all" seeds
-- Select All, "toggle" flips one item and "range" extends from the anchor.
local function select_entry(state: State, index: number, reveal: boolean, mode: string?, stepping: boolean?): { any }
	local entry = entries[index]
	if not entry or state.pending then return {} end
	state.follow, state.seeking = nil, nil
	if mode == "toggle" then
		if state.selection[entry.path] ~= nil then
			state.selection[entry.path] = nil
			if next(state.selection) == nil then return clear_selection(state) end
			if state.selected == entry.path then
				-- Hand the primary item to the last remaining selected row.
				local rest = selected_paths(state)
				local last = rest[#rest]
				for i, e in entries do
					if e.path == last then
						index = i
						entry = e
					end
				end
			else
				local sends = preview_sends(state)
				table.insert(sends, status_send(state, state.selected_entry))
				return sends
			end
		else
			state.selection[entry.path] = entry.dir == true or entry.package == true
			state.anchor = index
		end
	elseif mode == "range" then
		local from = state.anchor or state.index or index
		local lo, hi = math.min(from, index), math.max(from, index)
		state.selection = {}
		for i = lo, hi do
			local item = entries[i]
			state.selection[item.path] = item.dir == true or item.package == true
		end
		state.anchor = from
	else
		state.selection = { [entry.path] = entry.dir == true or entry.package == true }
		state.anchor = index
	end
	state.restore = nil
	state.preferred_col = nil
	state.index = index
	state.scroll = nil
	state.reveal = if reveal then index else nil
	state.selected = entry.path
	state.selected_entry = entry
	local sends = preview_sends(state, stepping)
	if state.tool == "storage" and not mode and entry.dir and not entry.symlink then
		table.insert(sends, { to = "diskmap", msg = { view = "storage", path = entry.path } })
	end
	if state.mode == "columns" then
		table.insert(sends, { to = "provider:fs", msg = { watch = watch_payload(state, state.current) } })
	end
	table.insert(sends, status_send(state, entry))
	return sends
end

-- The listing moved under the selection. Ask the provider for the row that is
-- this very file, never scan the directory here. Its answer stays in later
-- snapshots, matched to their revision. Anything but the same file clears.
local function follow_selection(state: State, answer: any, revision: number?): { any }
	local was = state.selected_entry
	if not was or not was.id or was.id == "0000000000000000" or next(state.selection, (next(state.selection))) ~= nil then
		return clear_selection(state)
	elseif not state.follow then
		state.next_follow += 1
		state.follow, state.seeking = state.next_follow, true
		return { { to = "provider:fs", msg = { follow = { request = state.follow, id = was.id, born = was.born } } } }
	elseif not answer or answer.request ~= state.follow or answer.revision ~= revision then
		state.seeking = true
		return {}
	end
	local row = if answer.index then entries[answer.index] else nil
	if not row or row.id ~= was.id then return clear_selection(state) end
	local moved = row.path ~= was.path
	state.index, state.anchor, state.reveal, state.seeking = answer.index, answer.index, nil, nil
	state.selected, state.selected_entry = row.path, row
	state.selection = { [row.path] = row.dir == true or row.package == true }
	local sends = selection_demand(state, preview_sends(state))
	if moved and state.mode == "columns" then table.insert(sends, { to = "provider:fs", msg = { watch = watch_payload(state, state.current) } }) end
	return sends
end

local function remember(state: State): any
	return { to = "tabs", msg = { remember = { path = state.current, mode = state.mode, sort = state.sort,
		desc = state.descending, hidden = state.show_hidden, tile = state.tile_size } } }
end

local function clear_tab(state: State, msg: any): { any }
	local parked: any = nil
	if msg.park then
		parked = { to = "tabs", msg = { park = msg.park, saved = {
			history = state.history, position = state.history_idx, mode = state.mode, filter = state.filter, tile = state.tile_size,
			sort = state.sort, desc = state.descending, hidden = state.show_hidden, expanded = state.expanded,
			visit = { path = state.current, index = state.index, selected = state.selected, offset = state.offset, strip = state.strip,
				id = if state.selected_entry then state.selected_entry.id else nil, selection = state.selection, anchor = state.anchor, revision = state.revision },
		} } }
	end
	local tab = msg.saved or {}
	local sends = clear_selection(state)
	if parked then table.insert(sends, parked) end
	state.current, state.tab, state.pending, state.modal = msg.path, msg.switch_tab, true, nil
	state.pending_select, state.pending_select_first, state.context_path = nil, nil, nil
	state.history, state.history_idx = tab.history or { { path = msg.path } }, tab.position or 1
	state.mode, state.filter, state.tile_size = tab.mode or state.mode, tab.filter or "", tab.tile or state.tile_size
	state.restore, state.expanded = tab.visit, tab.expanded or {}
	state.offset, state.strip = if tab.visit then tab.visit.offset else 0, if tab.visit then tab.visit.strip else 0
	state.scroll, entries = { y = state.offset, seq = state.tab }, {}
	table.insert(sends, { to = "shell", msg = { sync_view = state.mode, filter = state.filter } })
	table.insert(sends, { to = "provider:fs", msg = { open_dir = msg.path, tab = state.tab, filter = state.filter,
		sort = tab.sort or state.sort, descending = tab.desc, show_hidden = tab.hidden, expanded = state.expanded,
		watch = watch_payload(state, state.current), preview = false } })
	return sends
end

local function playable(state: State): boolean
	local file = state.selected_entry
	return state.playback and not state.pending and not state.seeking and not state.sheet and not state.modal
		and state.revision ~= nil and state.index ~= nil and file ~= nil and file.id ~= nil
		and not file.dir and not file.symlink and not file.provisional and (next(state.selection) == nil or next(state.selection, (next(state.selection))) == nil)
		and string.match(string.lower(file.name), "%.wav$") ~= nil
end

local function playback_update(state: State, msg: any): { any }?
	if msg == "transport-closed" then state.detached = false; return {} end
	if type(msg) ~= "table" then return nil end
	if msg.topic == "provider/desktop" then
		local flags = msg.value
		state.playback = flags ~= nil and flags.available and flags.features.playback == true
		if not state.playback then state.playing, state.transport, state.detached = nil, nil, false end
		return {}
	elseif type(msg.desktop) == "table" and type(msg.desktop.transport) == "table" then
		local t, cur = msg.desktop.transport, state.transport
		local seq = if type(t.seq) == "string" then t.seq else "0"
		if cur and cur.order and type(t.order) == "string"
			and (#t.order < #cur.order or (#t.order == #cur.order and t.order <= cur.order)) then return {} end
		if cur and cur.mount and t.mount == cur.mount and t.op == cur.op and seq ~= "0"
			and (#seq < #cur.seq or (#seq == #cur.seq and seq <= cur.seq)) then return {} end
		state.transport = t; return {}
	elseif type(msg.desktop) == "table" and msg.desktop.request then
		local reply, current = msg.desktop, state.playing
		if not current or not current.busy or reply.request ~= current.request or type(reply.seq) ~= "string" then return {} end
		if current.op and current.op ~= reply.op then return {} end
		if current.seq and (#reply.seq < #current.seq or (#reply.seq == #current.seq and reply.seq <= current.seq)) then return {} end
		current.op, current.seq, current.state, current.code = reply.op, reply.seq, reply.state, reply.code
		current.busy = reply.state == "accepted" or reply.state == "running"; return {}
	elseif msg.action == "desktop.play" and msg.id == "selection" then
		if not playable(state) or (state.playing and state.playing.busy) then return {} end
		state.next_play += 1
		local request = "play-" .. tostring(state.next_play)
		state.transport, state.transport_hidden = nil, false
		state.playing = { request = request, state = "starting", name = state.selected_entry.name, busy = true }
		return { { to = "app:desktop", msg = { method = "choose", request = request, command = "audio.play-object",
			ticket = string.format("%.0f.%.0f.%s", state.revision :: number, state.index :: number, state.selected_entry.id) } } }
	elseif msg.action == "desktop.cancel" and msg.id == "selection" then
		local current = state.playing
		if not current or not current.busy or not current.op or current.stopping then return {} end
		current.stopping = true
		return { { to = "app:desktop", msg = { method = "cancel", request = current.request, op = current.op } } }
	elseif msg.action == "desktop.detach" then
		local t = state.transport
		if not t or not t.op or (t.state ~= "playing" and t.state ~= "paused") then return {} end
		-- Reopening sends even to a hidden window. Only send a new title.
		local title = if state.playing and (not state.detached or state.playing.titled ~= t.op) then { title = state.playing.name } else nil
		if title then state.playing.titled = t.op end
		state.detached = true
		return {
			{ to = "app:window", msg = { open = "transport", closed = "transport-closed", send = title } },
			{ to = "app:desktop", msg = { method = "mount", component = "player.transport", op = t.op, target = "transport" } },
		}
	elseif msg.action == "desktop.transport" then
		local t = state.transport
		if not t or not t.mount then return {} end
		if msg.command == "visibility" then
			state.transport_hidden = not state.transport_hidden
			return { { to = "app:desktop", msg = { method = "visibility", mount = t.mount, visible = not state.transport_hidden } } }
		elseif msg.command == "pause" or msg.command == "resume" or msg.command == "stop" then
			return { { to = "app:desktop", msg = { method = "control", mount = t.mount, command = msg.command } } }
		elseif msg.command == "seek" and type(msg.value) == "number" and msg.phase ~= "move" then
			return { { to = "app:desktop", msg = { method = "control", mount = t.mount, command = "seek", frame = math.clamp(math.floor(msg.value + 0.5), 0, math.max(0, t.duration or 0)) } } }
		elseif msg.command == "step-back" or msg.command == "step-forward" then
			local step = (if msg.command == "step-back" then -5 else 5) * (if (t.sample_rate or 0) > 0 then t.sample_rate else 48000)
			return { { to = "app:desktop", msg = { method = "control", mount = t.mount, command = "seek", frame = math.clamp(math.floor((t.position or 0) + step + 0.5), 0, math.max(0, t.duration or 0)) } } }
		end
	end
	return nil
end

return mod {
	subscribe = { "provider/fs", "provider/desktop" },
	keys = {
		["up"] = "move-up", ["down"] = "move-down", ["left"] = "step-prev", ["right"] = "step-next",
		["secondary-y"] = "quicklook-toggle", ["escape"] = "quicklook-close",
		["enter"] = "rename-open", ["secondary-down"] = "open-selected",
		["secondary-alt-p"] = { action = "desktop.play", id = "selection" },
		["shift-up"] = "extend-up", ["shift-down"] = "extend-down",
		["secondary-shift-e"] = "shelf-add", ["secondary-shift-s"] = "shelf-toggle",
	},
	init = function(previous: State?): State
		return {
			tab = 0, offset = 0, expanded = {}, quicklook = false, modal_value = "",
			mode = if previous and previous.mode then previous.mode else "list",
			tile_size = if previous and previous.tile_size then previous.tile_size else 128,
			clipboard = {}, system_clipboard = false, desktop = false, playback = false, next_play = 0,
			ticket = if previous then previous.ticket or 0 else 0, next_follow = if previous then previous.next_follow or 0 else 0,
			current = "", home = "", history = {}, history_idx = 0, selection = {},
			shelf = if previous and previous.shelf then previous.shelf else {}, shelf_open = false,
			filter = "", sort = "name", descending = false, show_hidden = false, listing = {},
			inspector = previous ~= nil and previous.inspector == true, strip = 0, pending = false,
		}
	end,

	update = function(state: State, msg: any)
		local playback = playback_update(state, msg)
		if playback then return state, playback end
		if type(msg) == "table" and msg.topic == "provider/fs" then
			local fs = msg.value
			if not fs or (fs.tab or 0) ~= state.tab then return end
			if fs.home and fs.home ~= "" then state.home = fs.home end
			if fs.path and fs.path ~= "" then
				if state.current == "" then state.history, state.history_idx = { { path = fs.path } }, 1 end
				state.current = fs.path
			end
			state.sort, state.descending, state.show_hidden = fs.sort or state.sort, fs.descending == true, fs.show_hidden == true
			state.system_clipboard, state.desktop = fs.system_clipboard == true, fs.desktop == true
			state.sheet = fs.chooser ~= nil or (fs.operation ~= nil and fs.operation.phase == "conflict")
			local reveal = fs.reveal
			if reveal and state.reveal_id ~= reveal.id then
				state.reveal_id = reveal.id
				if state.selected == reveal.source then
					if not reveal.select then return state, navigate_to(state, reveal.path) end
					return state, reveal_file(state, parent_dir(reveal.path), reveal.path)
				end
			end
			local dir = fs.directories and fs.directories[state.current]
			state.pending = not dir or dir.loading == true or (fs.filter or "") ~= state.filter
			entries = if not state.pending and dir then dir.entries or {} else {}
			-- Tiny identity token: memoized rows must not pin entire old listings.
			local revision = dir and dir.revision
			local changed = revision ~= state.revision
			if changed then
				state.listing = {}
				state.revision = revision
			end
			local jump = fs.jump
			if jump and jump.id ~= state.jump and jump.revision == revision and not state.pending then
				state.jump = jump.id
				return state, select_entry(state, jump.index, true)
			end
			local hover = fs.hover
			if hover and hover.open and hover.id ~= state.spring and state.hover == hover.path then
				state.spring = hover.id
				return state, navigate_to(state, hover.path)
			end
			local receipt = fs.move_receipt
			if receipt and state.move_source and receipt.ticket == state.ticket and (state.moving or receipt.job ~= state.receipt_job) then
				state.receipt_job = receipt.job
				if state.move_source == "shelf" then
					state.shelf = remove_paths(state.shelf, receipt.completed)
				else
					state.clipboard = remove_paths(state.clipboard, receipt.completed)
				end
				state.moving = nil
			end
			local visit = state.restore
			if visit and visit.path == state.current and dir and not state.pending and not dir.partial then
				state.restore = nil
				local index = visit.index
				local row = if index then entries[index] else nil
				if index and row and row.path == visit.selected and row.id == visit.id and row.id ~= "0000000000000000" then
					local sends = select_entry(state, index, true)
					if visit.offset then
						state.offset, state.scroll = visit.offset, { y = visit.offset, seq = state.tab }
						state.strip = visit.strip or 0
						if visit.revision == revision and visit.selection then
							state.selection, state.anchor = visit.selection, visit.anchor
							table.insert(sends, status_send(state, row))
						end
					end
					return state, demand(state, sends)
				end
			end
			if not state.pending and state.pending_select and not dir.partial then
				local target = state.pending_select
				state.pending_select = nil
				state.pending_select_first = nil
				for i, e in entries do
					if e.path == target then return state, demand(state, select_entry(state, i, true)) end
				end
			elseif not state.pending and state.pending_select_first then
				state.pending_select_first = nil
				if #entries > 0 then return state, demand(state, select_entry(state, 1, true)) end
			end
			if state.selected and state.index then
				local found = entries[state.index]
				local was = state.selected_entry
				-- Don't retain an unverified secondary selection across revisions.
				if changed and next(state.selection, (next(state.selection))) ~= nil then
					return state, demand(state, clear_selection(state))
				elseif not found or found.path ~= state.selected or (was and (found.id ~= was.id or (found.born and was.born and found.born ~= was.born))) then
					return state, demand(state, follow_selection(state, fs.follow, revision))
				end
				state.selected_entry, state.seeking = found, nil
			elseif state.mode == "gallery" and not state.restore and #entries > 0 then
				return state, demand(state, select_entry(state, 1, true))
			end
			if changed then return state, demand(state, selection_demand(state, {})) end
			return state
		end

		if type(msg) == "table" and msg.switch_tab then
			local sends = clear_tab(state, msg)
			return state, sends
		end
		if state.sheet and not (type(msg) == "table" and (msg.operation or msg.desktop)) then return end
		if type(msg) == "string" then
			if state.seeking and held[msg] then return end
			state.context_path = nil
		end
		if msg == "back" or msg == "forward" then
			local position = state.history_idx + (if msg == "back" then -1 else 1)
			local visit = state.history[position]
			if visit then return state, navigate_to(state, visit.path, position) end
			return
		elseif msg == "up" then
			local parent = parent_dir(state.current)
			if parent ~= state.current then return state, navigate_to(state, parent) end
			return
		elseif msg == "refresh" then
			return state, { { to = "provider:fs", msg = { refresh = true } } }
		elseif msg == "toggle-hidden" then
			state.show_hidden = not state.show_hidden
			return state, { remember(state), { to = "provider:fs", msg = { show_hidden = state.show_hidden } } }
		elseif msg == "quicklook-close" then
			if state.modal then state.modal = nil; return state end
			if state.quicklook then
				state.quicklook = false
				return state, preview_sends(state)
			end
			return
		elseif msg == "modal-close" then
			state.modal = nil
			return state
		elseif msg == "goto-open" then
			state.modal = "goto"
			state.modal_value = state.current
			state.modal_target = nil
			state.modal_target_name = nil
			return state
		elseif msg == "new-folder-open" then
			state.modal = "mkdir"
			state.modal_value = "Untitled Folder"
			state.modal_target = state.current
			state.modal_target_name = nil
			return state
		elseif msg == "rename-open" then
			local entry = state.selected_entry
			if not entry then return end
			state.modal = "rename"
			state.modal_value = entry.name
			state.modal_target = entry.path
			state.modal_target_name = entry.name
			return state
		elseif msg == "modal-submit" then
			local kind = state.modal
			local value = state.modal_value
			local target = state.modal_target
			state.modal = nil
			if kind == "goto" and value ~= "" then
				local windows = string.match(state.current, "^%a:[/\\]") or string.sub(state.current, 1, 2) == "\\\\"
				local rooted = windows and (string.match(value, "^%a:[/\\]") or string.sub(value, 1, 1) == "\\")
				if not rooted and not string.match(value, "^[/~]") then value = state.current .. "/" .. value end
				return state, navigate_to(state, value)
			elseif kind == "mkdir" then
				return state, { { to = "provider:fs", msg = { mkdir = { parent = state.current, name = value } } } }
			elseif kind == "rename" and target and value ~= "" then
				return state, { { to = "provider:fs", msg = { rename = { path = target, name = value } } } }
			end
			return state
		elseif msg == "put-back-last" then
			if state.modal then return end
			return state, { { to = "provider:fs", msg = { put_back = true } } }
		elseif msg == "put-back" then
			local paths = selected_paths(state)
			if state.modal or #paths == 0 then return end
			return state, { { to = "provider:fs", msg = { put_back = paths } } }
		elseif msg == "package-contents" then
			local entry = state.selected_entry
			if entry and entry.package then return state, navigate_to(state, entry.path) end
			return
		elseif msg == "show-original" or msg == "open-with" then
			if not state.selected or not state.desktop or state.modal then return end
			local action = if msg == "show-original" then "original" else "choose"
			return state, { { to = "provider:fs", msg = { desktop = { action = action, path = state.selected } } } }
		elseif msg == "duplicate-selected" then
			local paths = selected_paths(state)
			if #paths > 0 then return state, { { to = "provider:fs", msg = { duplicate = paths } } } end
			return
		elseif msg == "trash-selected" then
			local paths = selected_paths(state)
			if #paths > 0 then
				local sends = clear_selection(state)
				state.clipboard = remove_paths(state.clipboard, paths)
				state.shelf = remove_paths(state.shelf, paths)
				table.insert(sends, { to = "provider:fs", msg = { trash = paths } })
				return state, sends
			end
			return
		elseif msg == "copy-selected" or msg == "copy-pathnames" then
			if state.modal then return end
			local paths = selected_paths(state)
			if #paths == 0 then return end
			if state.system_clipboard then
				local action = if msg == "copy-selected" then "copy" else "pathnames"
				return state, { { to = "provider:fs", msg = { clipboard = { action = action, paths = paths } } } }
			end
			if msg == "copy-pathnames" then return end
			if state.move_source == "clipboard" then state.moving, state.move_source = nil, nil end
			state.clipboard = paths
			return state
		elseif state.system_clipboard and (msg == "paste-here" or msg == "move-here") then
			if state.modal or state.pending or state.current == "" then return end
			local action = if msg == "move-here" then "move" else "paste"
			return state, { { to = "provider:fs", msg = { clipboard = { action = action, destination = state.current } } } }
		elseif msg == "paste-here" then
			if not state.modal and #state.clipboard > 0 and state.current ~= "" then
				return state, { { to = "provider:fs", msg = { copy = { sources = state.clipboard, dest_dir = state.current } } } }
			end
			return
		elseif msg == "move-here" or msg == "shelf-move" then
			local sources = if msg == "move-here" then state.clipboard else state.shelf
			if state.modal or state.moving or #sources == 0 or state.current == "" then return end
			state.ticket += 1
			state.moving = if msg == "move-here" then "clipboard" else "shelf"
			state.move_source = state.moving
			return state, { { to = "provider:fs", msg = { move = { sources = sources, dest_dir = state.current, ticket = state.ticket } } } }
		elseif msg == "undo-files" or msg == "redo-files" then
			if state.modal then return end
			return state, { { to = "provider:fs", msg = { replay = msg == "redo-files" } } }
		elseif msg == "deselect-all" then
			return state, clear_selection(state)
		elseif msg == "select-all" then
			if state.pending or #entries == 0 then return end
			local sends = if state.selected then {} else select_entry(state, 1, true, "all")
			for _, e in entries do
				state.selection[e.path] = e.dir == true or e.package == true
			end
			state.anchor = 1
			for _, send in tool_sends(state) do table.insert(sends, send) end
			table.insert(sends, status_send(state, state.selected_entry or entries[1]))
			return state, sends
		elseif msg == "extend-up" or msg == "extend-down" then
			if #entries == 0 then return end
			local idx = state.index
			local next_idx = if not idx then 1 elseif msg == "extend-down" then math.min(#entries, idx + 1) else math.max(1, idx - 1)
			return state, select_entry(state, next_idx, true, "range")
		elseif msg == "shelf-add" then
			local paths = selected_paths(state)
			if #paths == 0 then return end
			add_unique(state.shelf, paths)
			state.shelf_open = true
			return state
		elseif msg == "shelf-toggle" then
			state.shelf_open = not state.shelf_open
			return state
		elseif msg == "shelf-clear" then
			state.shelf = {}
			return state
		elseif msg == "shelf-copy" then
			if #state.shelf == 0 or state.current == "" then return end
			return state, { { to = "provider:fs", msg = { copy = { sources = state.shelf, dest_dir = state.current } } } }
		elseif msg == "quicklook-toggle" then
			if state.modal ~= nil then return end
			if state.quicklook then
				state.quicklook = false
				return state, preview_sends(state)
			end
			if #entries == 0 then return end
			state.quicklook = true
			state.requested = nil
			if state.index then return state, preview_sends(state) end
			return state, select_entry(state, 1, true)
		elseif msg == "ctx-close" then
			return state
		elseif msg == "ctx-get-info" then
			return state, { { to = "shell", msg = "open-inspector" } }
		elseif msg == "ctx-storage-map" then
			local path, folder = next(state.selection)
			local single = folder and next(state.selection, path) == nil
			local entry = state.selected_entry
			local target = if single and entry and entry.dir and not entry.symlink then path else state.current
			return state, { { to = "shell", msg = { tool = "storage", path = target } } }
		elseif msg == "move-up" or msg == "move-down" or msg == "step-prev" or msg == "step-next" then
			if (msg == "step-prev" or msg == "step-next") and state.mode == "columns" and not state.quicklook then
				if msg == "step-next" and state.selected_entry and state.selected_entry.dir and state.selected then
					state.pending_select_first = true
					return state, navigate_to(state, state.selected)
				elseif msg == "step-prev" and state.current ~= "" and state.current ~= "/" and state.current ~= state.home then
					local prev_dir = state.current
					state.pending_select = prev_dir
					return state, navigate_to(state, parent_dir(prev_dir))
				end
				return
			end
			if (msg == "step-prev" or msg == "step-next") and not state.quicklook and state.mode == "list" then
				local row = state.selected_entry
				if row and row.dir and not row.symlink and (row.expanded == true) ~= (msg == "step-next") then
					return state, { { to = "browser", msg = { outline = row.path, index = state.index } } }
				end
				return
			end
			local visible = entries
			if #visible == 0 then return end
			local idx = state.index
			local forward = msg == "move-down" or msg == "step-next"
			local vertical = msg == "move-up" or msg == "move-down"
			local stepping = if state.mode == "gallery" then not vertical else vertical or state.mode == "icons"
			local next_idx = if not idx then 1 else math.clamp(idx + (if forward then 1 else -1), 1, #visible)
			local col = nil
			if idx and vertical and state.mode == "icons" and not state.quicklook and state.viewport then
				local cols = state.viewport.cols
				local row = math.floor((idx - 1) / cols) + (if forward then 1 else -1)
				if row < 0 or row * cols >= #visible then return end
				col = state.preferred_col or (idx - 1) % cols
				next_idx = math.min(#visible, row * cols + col + 1)
			end
			local sends = select_entry(state, next_idx, true, nil, stepping)
			state.preferred_col = col
			return state, sends
		elseif msg == "open-selected" then
			local entry = state.selected_entry
			if not entry then return end
			if state.desktop and (not entry.dir or entry.symlink or entry.provisional) then
				return state, { { to = "provider:fs", msg = { desktop = { action = "open", path = entry.path } } } }
			end
			if entry.dir then return state, navigate_to(state, entry.path) end
			return state, { { to = "provider:fs", msg = { open = entry.path } } }
		elseif type(msg) == "table" then
			if msg.typed and not state.modal and not state.quicklook and not state.pending then
				return state, { { to = "provider:fs", msg = { type_select = { text = msg.typed, index = state.index, revision = state.revision } } } }
			elseif msg.preferences then
				local p = msg.preferences
				if state.current ~= p.path then return end
				state.mode, state.tile_size = p.mode, p.tile
				return state, { { to = "shell", msg = { sync_view = state.mode, filter = state.filter } },
					{ to = "provider:fs", msg = { sort = p.sort, descending = p.desc, show_hidden = p.hidden, watch = watch_payload(state, state.current) } } }
			elseif msg.outline then
				local row = entries[msg.index]
				if not row or row.path ~= msg.outline or not row.dir or row.symlink or state.filter ~= "" then return end
				if row.expanded then
					for i = #state.expanded, 1, -1 do
						local p = state.expanded[i]
						if p == row.path or string.sub(p, 1, #row.path + 1) == row.path .. "/" then table.remove(state.expanded, i) end
					end
				elseif #state.expanded < 32 then
					table.insert(state.expanded, row.path)
				end
				return state, { { to = "provider:fs", msg = { expanded = state.expanded } } }
			elseif msg.viewport == "rows" then
				state.offset = msg.y or 0
				return state
			elseif msg.operation then
				return state, { { to = "provider:fs", msg = { operation = msg.operation } } }
			elseif msg.desktop then
				return state, { { to = "provider:fs", msg = { desktop = msg.desktop } } }
			elseif msg.details then
				state.details = if msg.details == state.details then nil else msg.details
				return state
			elseif msg.modal_value ~= nil then
				state.modal_value = tostring(msg.value or msg.modal_value)
				if state.modal == "goto" then return state, { { to = "provider:fs", msg = { complete = state.modal_value } } } end
				return state
			elseif msg.modal_quick then
				state.modal = nil
				return state, navigate_to(state, tostring(msg.modal_quick))
			elseif msg.drop_shelf and msg.phase == "drop" and type(msg.carry) == "table" and msg.carry.move_path then
				local src = tostring(msg.carry.move_path)
				local paths = if state.selection[src] ~= nil then selected_paths(state) else { src }
				add_unique(state.shelf, paths)
				return state
			elseif msg.drag_end or msg.external_end then
				if msg.external_end and (not state.drag or state.drag.src ~= "") then return end
				local origin = state.drag and state.drag.origin
				local position = state.drag and state.drag.position
				state.drag, state.hover = nil, nil
				local sends: { any } = { { to = "provider:fs", msg = { hover = false } } }
				if origin and origin ~= state.current and msg.phase ~= "drop" then
					for _, send in navigate_to(state, origin, position) do table.insert(sends, send) end
					while #state.history > state.history_idx do table.remove(state.history) end
				end
				return state, sends
			elseif msg.drop_into and msg.phase == "leave" and state.hover == msg.drop_into then
				state.hover = nil
				return state, { { to = "provider:fs", msg = { hover = false } } }
			elseif msg.drop_into and msg.phase == "over" and (msg.external or (msg.carry and msg.carry.move_path)) then
				local src = if msg.external then "" else msg.carry.move_path
				if not state.drag or state.drag.src ~= src then
					state.drag = { src = src, origin = state.current, position = state.history_idx, paths = if msg.external then {} elseif state.selection[src] ~= nil then selected_paths(state) else { src } }
				end
				if not state.drag then return end
				if state.hover == msg.drop_into and state.drag.alt == msg.alt then return end
				state.hover, state.drag.alt = msg.drop_into, msg.alt
				return state, { { to = "provider:fs", msg = { hover = { path = state.hover, sources = state.drag.paths, copy = msg.alt } } } }
			elseif (msg.drop_into or msg.drop_background) and msg.phase == "drop" and msg.from == "browser" and type(msg.carry) == "table" and msg.carry.move_path then
				local src = tostring(msg.carry.move_path)
				local dest = tostring(msg.drop_into or state.current)
				local sources = if state.drag and state.drag.src == src then state.drag.paths elseif state.selection[src] ~= nil then selected_paths(state) else { src }
				sources = remove_paths(sources, { dest })
				if #sources > 0 then
					local action = if msg.alt then "copy" else "drop"
					return state, { { to = "provider:fs", msg = { [action] = { sources = sources, dest_dir = dest }, clear_hover = true } } }
				end
				return
			elseif msg.shelf_remove then
				state.shelf = remove_paths(state.shelf, { tostring(msg.shelf_remove) })
				return state
			elseif (msg.external_drop or msg.drop_into) and type(msg.paths) == "table" and #msg.paths > 0 and state.current ~= "" then
				state.drag, state.hover = nil, nil
				return state, { { to = "provider:fs", msg = { clear_hover = true, copy = { sources = msg.paths, dest_dir = msg.drop_into or state.current } } } }
			elseif msg.tool ~= nil then
				state.tool = msg.tool or nil
				return state, preview_sends(state)
			elseif msg.viewport == "icons" and state.mode == "icons" then
				if not state.viewport or state.viewport.cols ~= msg.cols then state.preferred_col = nil end
				state.offset = msg.y or 0
				state.viewport = msg
				return state, demand(state, {})
			elseif msg.zoom_tiles and state.mode == "icons" then
				state.tile_size = math.clamp(state.tile_size * (1 + (tonumber(msg.zoom) or 0)), 96, 180)
				return state
			elseif msg.scrub then
				state.scrub = if msg.phase == "leave" then nil else { path = msg.scrub, frac = math.clamp((msg.x or 0) / math.max(1, msg.width or 1), 0, 1) }
				return state
			elseif msg.strip then
				local offset = math.max(0, math.floor((tonumber(msg.x) or 0) / 108))
				if offset ~= state.strip then
					state.strip = offset
					return state, demand(state, {})
				end
				return
			elseif msg.inspector ~= nil then
				state.inspector = msg.inspector == true
				local unchanged = state.requested == state.selected
				local sends = preview_sends(state)
				if state.inspector and unchanged then
					table.insert(sends, { to = "inspector", msg = { expected = state.selected or false } })
				end
				return state, sends
			elseif msg.mode then
				local had_thumbnails = state.mode == "icons" or state.mode == "gallery"
				local was_columns = state.mode == "columns"
				state.preferred_col = nil
				state.mode = tostring(msg.mode)
				state.scroll, state.offset = nil, 0
				state.reveal = state.index
				local sends = if state.mode == "gallery" and not state.selected and #entries > 0 then select_entry(state, 1, true) else preview_sends(state)
				table.insert(sends, remember(state))
				if #state.expanded > 0 then
					state.expanded = {}
					table.insert(sends, { to = "provider:fs", msg = { expanded = {} } })
				end
				if was_columns ~= (state.mode == "columns") then
					table.insert(sends, { to = "provider:fs", msg = { watch = watch_payload(state, state.current) } })
				end
				if had_thumbnails and state.mode ~= "icons" and state.mode ~= "gallery" then
					table.insert(sends, { to = "provider:fs", msg = { thumbs = false } })
				end
				return state, demand(state, sends)
			elseif msg.tile_size ~= nil then
				state.tile_size = tonumber(msg.value) or state.tile_size
				return state, { remember(state) }
			elseif msg.go then
				if msg.select then return state, reveal_file(state, tostring(msg.go), tostring(msg.select)) end
				return state, navigate_to(state, tostring(msg.go))
			elseif msg.filter ~= nil then
				local query = tostring(msg.filter)
				if query == state.filter then return end
				state.restore = nil
				state.filter = query
				state.strip = 0
				state.pending = true
				entries = {}
				local sends = clear_selection(state)
				table.insert(sends, { to = "provider:fs", msg = { filter = query } })
				return state, sends
			elseif msg.ctx_open then
				local target = tostring(msg.ctx_open)
				local col_dir = if msg.col_dir then tostring(msg.col_dir) else state.current
				local index = tonumber(msg.index) or 0
				if col_dir ~= state.current and col_dir ~= "" then
					state.pending_select = target
					local sends = navigate_to(state, col_dir)
					state.context_path = target
					return state, sends
				end
				state.context_path = target
				if state.selection[target] == nil then
					local entry = entries[index]
					if entry and entry.path == target then return state, select_entry(state, index, false) end
				end
				return state
			elseif msg.col_pick then
				state.context_path = nil
				local target = tostring(msg.col_pick)
				local col_dir = tostring(msg.col_dir or "")
				local index = tonumber(msg.col_index) or 0
				if col_dir == state.current then
					local entry = entries[index]
					if not entry or entry.path ~= target then return end
					return state, select_entry(state, index, false, selection_mode(msg))
				elseif col_dir ~= "" then
					state.pending_select = target
					return state, navigate_to(state, col_dir)
				end
			elseif msg.pick then
				state.context_path = nil
				local id = tostring(msg.pick)
				local index = tonumber(msg.index) or 0
				local entry = entries[index]
				if not entry or entry.path ~= id then return end
				local mode = selection_mode(msg)
				if mode then return state, select_entry(state, index, false, mode) end
				if state.selected == id and (entry.dir or entry.package) and next(state.selection, (next(state.selection))) == nil then
					if state.desktop and (entry.package or entry.symlink or entry.provisional) then
						return state, { { to = "provider:fs", msg = { desktop = { action = "open", path = id } } } }
					end
					return state, navigate_to(state, entry.path)
				end
				return state, select_entry(state, index, false)
			elseif msg.select_toggle or msg.select_range then
				local id = tostring(msg.select_toggle or msg.select_range)
				local index = tonumber(msg.index) or 0
				local entry = entries[index]
				if not entry or entry.path ~= id then return end
				return state, select_entry(state, index, false, if msg.select_toggle then "toggle" else "range")
			elseif msg.sort then
				local col = tostring(msg.sort)
				if state.sort == col then
					state.descending = not state.descending
				else
					state.sort = col
					state.descending = false
				end
				return state, { remember(state), { to = "provider:fs", msg = { sort = state.sort, descending = state.descending } } }
			end
		end
	end,

	view = function(state: State, app)
		return cabinet_browser {
			state = state, fs = app.fs, window = app.window, entries = entries, count = #selected_paths(state),
			playable = state.playback and playable(state),
			ancestors = if state.mode == "columns" then ancestor_paths(state.current, state.home) else nil,
		}
	end,
}
