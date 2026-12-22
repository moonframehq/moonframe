-- Only the foreground tab is mounted in the browser. Inactive tabs keep
-- navigation data, never virtual lists, previews or active directory watches.
--
-- A host with `provider/desktop_session` also brings tabs back after a restart.
-- Its session holds only each tab's `key` and their order. The paths stay
-- here, in this mod's own state, and the fs provider checks them again.
type Tab = { id: number, path: string, saved: any?, key: string? }
type State = {
	tabs: { Tab }, current: number, serial: number, pending: boolean, folders: { any },
	kept: { Tab }?, epoch: string?, session: boolean?,
}

local function preference(state: State, path: string): any
	for _, item in state.folders do
		if item.path == path then return item end
	end
	return nil
end

local function keyed(previous: State?): { Tab }
	local kept: { Tab } = {}
	if previous then
		for _, tab in previous.tabs or {} do
			if tab.key and tab.path ~= "" then table.insert(kept, { id = 0, path = tab.path, key = tab.key }) end
		end
		if #kept == 0 then return previous.kept or {} end
	end
	return kept
end

-- Tabs and which is in front, once the last session was looked at. The host
-- refuses a second window, whose tabs last as long as it does.
local function checkpoint(state: State, sends: { any }): { any }
	if not state.session then return sends end
	local anchors: { string } = {}
	for _, tab in state.tabs do
		tab.key = tab.key or `{state.epoch}.{tab.id}`
		table.insert(anchors, tab.key :: string)
	end
	table.insert(sends, { to = "provider:desktop_session", msg = { action = "checkpoint", views = {
		tabs = { component = "cabinet.tabs", anchors = anchors, selected = anchors[state.current] },
	} } })
	return sends
end

local function restore(state: State, reply: any): ...any
	if not reply.ok then return end
	state.session = true
	local view = reply.views.tabs
	local paths: { [string]: string } = {}
	for _, tab in state.kept or {} do
		if tab.key then paths[tab.key] = tab.path end
	end
	local tabs: { Tab }, current = {}, 1
	for _, key in (if view and view.status == "ready" then view.anchors or {} else {}) do
		if paths[key] then
			state.serial += 1
			table.insert(tabs, { id = state.serial, path = paths[key], key = key })
			if key == view.selected then current = #tabs end
		end
	end
	state.kept = nil
	-- A tab opened while the session loaded is the person's, and stays.
	if #tabs == 0 or #state.tabs > 1 or state.pending then return state, checkpoint(state, {}) end
	state.tabs, state.current, state.pending = tabs, current, true
	return state, checkpoint(state, { { to = "browser", msg = { switch_tab = tabs[current].id, path = tabs[current].path } } })
end

local function change(state: State, msg: any): ...any
	if state.pending then return end
	local index = state.current
	local tabs = state.tabs
	local active = tabs[index]
	if not active or active.path == "" then return end
	local target = index
	local close = false
	if msg == "new-tab" then
		state.serial += 1
		table.insert(tabs, index + 1, { id = state.serial, path = active.path })
		target += 1
	elseif msg == "close-tab" or (type(msg) == "table" and msg.close_tab) then
		local remove = if type(msg) == "table" then msg.close_tab else index
		if not tabs[remove] then return end
		if #tabs == 1 then return state, { { to = "app:command", msg = "close-window" } } end
		table.remove(tabs, remove)
		if remove ~= index then
			if remove < index then state.current -= 1 end
			return state, checkpoint(state, {})
		end
		close = true
		target = math.min(index, #tabs)
	elseif msg == "next-tab" or msg == "prev-tab" then
		target = (index - 1 + (if msg == "next-tab" then 1 else -1)) % #tabs + 1
	elseif type(msg) == "table" and msg.pick_tab then
		target = msg.pick_tab
	else
		return
	end
	if not tabs[target] or (not close and index == target) then return end
	state.current = target
	state.pending = true
	local tab = tabs[target]
	return state, checkpoint(state, { { to = "browser", msg = {
		switch_tab = tab.id, path = tab.path, saved = tab.saved, park = if close then nil else active.id,
	} } })
end

return mod {
	subscribe = { "provider/desktop_session", "provider/fs" },
	init = function(previous: State?): State
		return { tabs = { { id = 0, path = "" } }, current = 1, serial = 0, pending = false,
			folders = if previous then previous.folders or {} else {}, kept = keyed(previous) }
	end,
	update = function(state: State, msg: any)
		if type(msg) == "table" and msg.topic == "provider/desktop_session" then
			local host = msg.value
			if type(host) ~= "table" or not host.epoch or host.epoch == state.epoch then return end
			state.epoch, state.session = host.epoch, false
			return state, { { to = "provider:desktop_session", msg = { action = "restore" } } }
		elseif type(msg) == "table" and type(msg.desktop_session) == "table" then
			if msg.desktop_session.action == "restore" then return restore(state, msg.desktop_session) end
			return
		elseif type(msg) == "table" and msg.topic == "provider/fs" then
			local fs = msg.value
			local tab = state.tabs[state.current]
			if not fs or (fs.tab or 0) ~= tab.id then return end
			local changed = tab.path ~= fs.path
			tab.path = fs.path
			if state.pending then
				state.pending = false
				tab.saved = nil
			elseif changed then
				local item = preference(state, fs.path)
				if item then return state, { { to = "browser", msg = { preferences = item } } } end
			end
			return state
		elseif type(msg) == "table" and msg.park then
			for _, tab in state.tabs do
				if tab.id == msg.park then tab.saved = msg.saved end
			end
			return state
		elseif type(msg) == "table" and msg.remember then
			for i, item in state.folders do
				if item.path == msg.remember.path then
					table.remove(state.folders, i)
					break
				end
			end
			table.insert(state.folders, 1, msg.remember)
			if #state.folders > 64 then table.remove(state.folders) end
			return state
		end
		return change(state, msg)
	end,
	view = function(state: State)
		if #state.tabs == 1 then return ui.row { height = 0 } end
		local tabs: { Child } = {}
		for i, tab in state.tabs do
			local active = i == state.current
			table.insert(tabs, ui.row {
				width = 180, height = 30, align = "center", gap = "small",
				msg = { pick_tab = i }, tooltip = tab.path, class = "cab-nav",
				style = { padding = { 0, 8 }, radius = 7, background = if active then "background" else nil },
				ui.icon { "folder", size = "small", tone = if active then "accent" else "muted" },
				ui.text { string.match(tab.path, "([^/]+)$") or "/", truncate = true, size = "small",
					weight = if active then "semibold" else "normal" },
				ui.spacer(),
				ui.row { width = 18, height = 18, align = "center", justify = "center",
					msg = { close_tab = i }, tooltip = "Close Tab", class = "cab-pill-btn", ui.icon { "x", size = 12 } },
			})
		end
		return ui.row {
			height = 38, surface = "muted", gap = "small", align = "center", style = { padding = { 4, 8 } },
			ui.row { grow = true, scroll = "x", gap = "small", scroll_to = { x = math.max(0, (state.current - 3) * 186), seq = state.current }, table.unpack(tabs) },
			ui.button { icon = "plus", variant = "ghost", small = true, msg = "new-tab", tooltip = "New Tab (⌘T)" },
		}
	end,
}
