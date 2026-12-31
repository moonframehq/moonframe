-- Simple owns the activity bar and the saved windows. Hand off a single
-- destination to the shell, which checks it against its own current list.
local chat_lookup = use "chat-lookup"
local icon_button = use "icon-button"
local search_field = use "search-field"
local segmented = use "segmented"
local simple_apps = use "simple-apps"
local lookup: any = chat_lookup {}

type State = {
	pins: { [string]: boolean },
	groups: { [string]: string },
	folded: { [string]: boolean },
}

-- Only organization belongs in saved state. Search, keyboard focus, the
-- group editor and the shell's sequence number belong to this visit.
local query, filter, pinned = "", "all", false
local cursor, editing, draft = nil :: string?, nil :: string?, ""
local heard = 0
local notice: string? = nil

local categories = {
	{ id = "saved", label = "Saved windows", icon = "app-window" },
	{ id = "app", label = "Apps", icon = "layout-grid" },
	{ id = "chat", label = "Window chats", icon = "message-square" },
}

local function status(chat: any): string
	if chat.status == "live" then
		if chat.waiting then return "Needs you" end
		if chat.view and chat.view.status == "working" then return "Working" end
		if chat.unread then return "Unread" end
		return "Live"
	end
	if chat.status == "ended" then return "Ended" end
	if chat.status == "failed" then return "Failed" end
	return chat.status or "Chat"
end

local function catalogue(app: any, props: any): { any }
	local service = app.chat or {}
	local loaded, titles = {}, {}
	for _, id in app.mods do
		loaded[id] = true
	end
	for _, kind in app.kinds do
		local id = string.match(kind.kind, "^mod:(.+)$")
		if id then titles[id] = kind.title end
	end

	local items: { any } = {}
	local function add(category: any, id: string, title: string, detail: string, target: any, related: any?)
		table.insert(items, {
			key = `{category.id}:{id}`, kind = category.id, icon = category.icon, slot = #items % 64,
			title = title, sort = string.lower(title), detail = detail, target = target, related = related,
			words = string.lower(`{title} {detail} {id} {category.label}`),
		})
	end

	-- A package without chats.read sees neither saved records nor bar
	-- preferences. Prefer the shell's projection when supplied. Older shells
	-- still expose the loaded saved-N mods and their public tab titles.
	local saved = props.saved_uis or service.saved
	if saved then
		for _, entry in saved do
			if loaded[entry.id] and string.match(entry.id, "^saved%-%d+$") then
				add(categories[1], entry.id, entry.name or titles[entry.id] or entry.id, entry.id, { saved = entry.id })
			end
		end
	else
		for _, id in app.mods do
			if string.match(id, "^saved%-%d+$") then
				add(categories[1], id, titles[id] or id, id, { saved = id })
			end
		end
	end

	-- A title ("from" on a saved UI) is not a chat identifier. Link only
	-- through a real window number, never by name or worktree basename.
	local windows, local_chats = {}, {}
	for _, chat in service.chats or {} do
		if chat.owner ~= "shell" or chat.agent == "Mockup" or type(chat.id) ~= "string" then continue end
		local number = lookup.window_number(chat.cwd)
		if not number or number <= 0 then continue end
		local remote = string.match(chat.cwd, "/moonframe/chats/[^/]+/window%-%d+$") ~= nil
		local id = `window-{number}`
		local target = { chat = chat.id, window = number }
		local title = (chat.view and chat.view.title) or `Window {number}`
		local where = if remote then `Remote · {id}` else id
		local name = not remote and titles[id]
		local detail = if name and name ~= title then `{name} · {where}` else where
		add(categories[3], chat.id, title, `{detail} · {status(chat)}`, target)
		table.insert(windows, { chat = chat.id, window = number })
		if not remote then
			local_chats[id] = { target = target, title = title }
		end
	end

	local apps = props.apps
	if not apps then
		local bar: any = simple_apps { app = app, chats = windows }
		apps = bar.all
	end
	for _, entry in apps do
		local id = entry.id
		if id == "window-manager" or not loaded[id] then continue end
		local linked = local_chats[id]
		local detail = if linked then `{id} · {linked.title}` else id
		add(categories[2], id, entry.title or titles[id] or id, detail, { app = id }, linked)
	end
	table.sort(items, function(a: any, b: any)
		return if a.sort == b.sort then a.key < b.key else a.sort < b.sort
	end)
	return items
end

-- The host can rebuild mods, kinds and regions on each frame. Compare the
-- fields we use so typing reuses the index, even with hundreds of chats.
local function indexed(app: any, props: any): { any }
	local activity = app.regions and app.regions.activity or {}
	local service = app.chat or {}
	local deps: { any } = {
		service.chats or false, service.saved or false, service.bar or false,
		service.scheduler and service.scheduler.enabled == true or false, #app.mods, #activity,
	}
	for _, id in app.mods do table.insert(deps, id) end
	for _, id in activity do table.insert(deps, id) end
	for _, kind in app.kinds do
		if not string.match(kind.kind, "^mod:") then continue end
		table.insert(deps, kind.kind)
		table.insert(deps, kind.title)
		table.insert(deps, type(kind.props) == "table" and kind.props.app == true)
	end
	table.insert(deps, props.apps ~= nil)
	for _, entry in props.apps or {} do
		table.insert(deps, entry.id)
		table.insert(deps, entry.title or false)
	end
	table.insert(deps, props.saved_uis ~= nil)
	for _, entry in props.saved_uis or {} do
		table.insert(deps, entry.id)
		table.insert(deps, entry.name or false)
	end
	return ui.memo("wm-catalogue", deps, function() return catalogue(app, props) end)
end

local function results(state: State, items: { any }): any
	local groups, named, order = {}, {}, {}
	for _, category in categories do
		groups[category.id] = { id = category.id, label = category.label, items = {} }
	end
	local terms = {}
	for term in string.gmatch(string.lower(query), "%S+") do
		table.insert(terms, term)
	end
	local function matches(item: any, label: string?): boolean
		if filter ~= "all" and item.kind ~= filter then return false end
		if pinned and not state.pins[item.key] then return false end
		for _, term in terms do
			if not string.find(item.words, term, 1, true) and not (label and string.find(string.lower(label), term, 1, true)) then
				return false
			end
		end
		return true
	end
	local count = 0
	for _, item in items do
		local label = state.groups[item.key]
		if not matches(item, label) then continue end
		count += 1
		local section = groups[item.kind]
		if label then
			if not named[label] then
				named[label] = { id = `group:{label}`, label = label, items = {}, custom = true }
				table.insert(order, named[label])
			end
			section = named[label]
		end
		table.insert(section.items, item)
	end
	table.sort(order, function(a: any, b: any) return a.label < b.label end)
	for _, category in categories do
		table.insert(order, groups[category.id])
	end

	local rows, choices = {}, {}
	local at, editor = 1, nil
	for _, section in order do
		if #section.items == 0 then continue end
		section.folded = #terms == 0 and state.folded[section.id] == true
		table.insert(rows, { section = section })
		if section.folded then continue end
		for _, first in { true, false } do
			for _, item in section.items do
				if (state.pins[item.key] == true) ~= first then continue end
				table.insert(rows, { item = item })
				table.insert(choices, { item = item, row = #rows })
				if cursor == item.key then at = #choices end
				if editing == item.key then editor = item end
			end
		end
	end
	return {
		count = count, rows = rows, editor = editor, current = choices[at],
		previous = choices[at - 1] or choices[#choices], next = choices[at + 1] or choices[1],
	}
end

local function return_to_list()
	cursor, editing, draft = nil, nil, ""
end

-- The shell silently drops a stale destination. If this activity stays
-- mounted, leave a hint. A successful switch removes the hint with it.
local function navigate(target: any): { any }?
	if type(target) ~= "table" then return nil end
	if type(target.saved) == "string" and string.match(target.saved, "^saved%-%d+$") then
		notice = "If this window is unavailable, check Saved UIs on the Apps page."
		return { { to = "topic:simple/go", msg = { saved = target.saved } } }
	elseif type(target.app) == "string" and target.app ~= "window-manager" then
		notice = "If this app is hidden, add it back to the activity bar."
		return { { to = "topic:simple/go", msg = { app = target.app } } }
	elseif type(target.chat) == "string" and type(target.window) == "number" and target.window > 0 then
		return { { to = "topic:simple/open", msg = { n = heard + 1, chat = target.chat, window = target.window } } }
	end
	return nil
end

local function update(state: State, msg: any, props: any): (State?, { any }?)
	if not (props and props.shown) then return nil, nil end
	if type(msg) ~= "table" or not msg.topic then notice = nil end
	if msg == "earlier" then
		return state, { { to = "topic:simple/open", msg = { n = heard + 1, earlier = true } } }
	elseif msg == "pinned" then
		pinned = not pinned
	elseif msg == "reset" then
		filter, pinned, query = "all", false, ""
	elseif msg == "clear" then
		query = ""
	elseif msg == "cancel" then
		editing, draft = nil, ""
		return state, nil
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif msg.topic then
		if msg.topic == "simple/chats" and type(msg.value) == "table" and type(msg.value.heard) == "number" then
			heard = msg.value.heard
		end
		return nil, nil
	elseif msg.open then
		if msg.value and msg.value ~= query then return nil, nil end
		return state, navigate(msg.open)
	elseif msg.move then
		cursor = msg.move
		return state, nil
	elseif msg.msg == "query" then
		query = msg.value or ""
	elseif msg.filter then
		filter = msg.filter
	elseif msg.fold then
		state.folded[msg.fold] = not state.folded[msg.fold] or nil
	elseif msg.pin then
		state.pins[msg.pin] = not state.pins[msg.pin] or nil
	elseif msg.edit then
		editing, draft = msg.edit, state.groups[msg.edit] or ""
		return state, nil
	elseif msg.msg == "name" then
		draft = msg.value or ""
		return state, nil
	elseif msg.assign and msg.assign == editing then
		local label = string.match(msg.value or draft, "^%s*(.-)%s*$") or ""
		if #label > 80 then return nil, nil end
		state.groups[msg.assign] = if label == "" then nil else label
		state.folded[`group:{label}`] = nil
	else
		return nil, nil
	end
	return_to_list()
	return state, nil
end

local function toolbar(data: any, total: number): Element
	local current = data.current
	return ui.column {
		class = "wm-header", gap = "small", shrink = false,
		ui.row {
			align = "center", gap = "small",
			ui.text { "Window Manager", weight = "semibold" },
			ui.text { if data.count == total then tostring(total) else `{data.count} of {total}`, size = "small", tone = "muted" },
			ui.spacer(),
			icon_button { icon = "history", tooltip = "Earlier Chats", msg = "earlier" },
		},
		ui.row {
			gap = "small", align = "center",
			search_field {
				id = "wm-search", value = query, grow = true, icon = true, placeholder = "Search windows, apps and groups",
				change = "query", cancel = "clear", focus = not data.editor,
				submit = current and { open = current.item.target },
				previous = data.previous and { move = data.previous.item.key },
				next = data.next and { move = data.next.item.key },
			},
			query ~= "" and icon_button { icon = "x", tooltip = "Clear search", msg = "clear" },
		},
		ui.row {
			gap = "small", align = "center",
			segmented {
				small = true, selected = filter, event = "filter",
				options = {
					{ id = "all", label = "All" }, { id = "saved", label = "Saved" },
					{ id = "app", label = "Apps" }, { id = "chat", label = "Chats" },
				},
			},
			ui.spacer(),
			icon_button { icon = "pin", active = pinned, tooltip = "Pinned only", msg = "pinned" },
		},
		notice and ui.text { notice, tone = "muted", size = "small", wrap = true },
	}
end

local function host_controls(app: any): Element?
	local host = app.window
	if app.renderer == "swiftui" then return nil end
	local full = host.fullscreen
	local size = if host.width and host.height then `{host.width} × {host.height}` else nil
	local title = if host.id then `Simple · Window {host.id}` else "Simple"
	return ui.row {
		class = "wm-footer", gap = "small", align = "center", shrink = false,
		ui.column {
			grow = true, gap = "none",
			ui.text { title, weight = "medium", size = "small", truncate = true },
			size and ui.text { size, tone = "muted", size = "small", truncate = true },
		},
		app.renderer ~= "rune" and icon_button { icon = "square-plus", tooltip = "New Simple window", command = "new-window" },
		not full and icon_button { icon = "window-minimize", tooltip = "Minimize", command = "minimize" },
		not full and icon_button {
			icon = if host.maximized then "window-restore" else "window-maximize",
			tooltip = if host.maximized then "Restore" else "Maximize", command = "maximize",
		},
		app.renderer ~= "rune" and icon_button {
			icon = if full then "minimize" else "maximize", tooltip = if full then "Exit full screen" else "Full screen",
			command = "toggle-fullscreen",
		},
	}
end

local function editor(item: any): Element
	return ui.column {
		class = "wm-footer", gap = "small", shrink = false,
		ui.row {
			align = "center",
			ui.text { `Group for {item.title}`, truncate = true, weight = "medium" },
		},
		ui.row {
			gap = "small", align = "center",
			ui.input {
				id = "wm-group", grow = true, value = draft, placeholder = "Group name", focus = true,
				change = "name", submit = { assign = item.key }, keys = { escape = "cancel" },
			},
			ui.button { if string.match(draft, "^%s*$") then "Ungroup" else "Apply", small = true, disabled = #draft > 80, msg = { assign = item.key } },
			icon_button { icon = "x", tooltip = "Cancel", msg = "cancel" },
		},
		ui.text {
			if #draft > 80 then "Shorten the group name." else "Use the same name to group items together. Clear it to ungroup.",
			size = "small", tone = if #draft > 80 then "warning" else "muted", wrap = true,
		},
	}
end

local function heading(section: any): Element
	local can_fold = not string.find(query, "%S")
	return ui.row {
		class = "wm-section", height = 32, gap = "small", align = "center",
		msg = if can_fold then { fold = section.id } else nil,
		can_fold and ui.icon { name = if section.folded then "chevron-right" else "chevron-down", size = "small", tone = "muted" },
		section.custom and ui.icon { name = "folder", size = "small", tone = "accent" },
		ui.text { section.label, size = "small", weight = "semibold", truncate = true },
		ui.text { tostring(#section.items), size = "small", tone = "muted" },
	}
end

-- Freeze only the elements we own. A chat target can also appear on
-- the corresponding app's button, so the two rows may share a table.
local function freeze(tree: any): any
	if type(tree) ~= "table" or table.isfrozen(tree) then return tree end
	table.freeze(tree)
	for _, child in tree do freeze(child) end
	return tree
end

local function row(item: any, selected: boolean, pin: boolean): Element
	return ui.row {
		class = "wm-row", height = 54, align = "center", gap = "small", selected = selected,
		ui.row {
			align = "center", gap = "small", grow = true, width = 0, height = 54, msg = { open = item.target },
			tooltip = `Open {item.title}`,
			ui.icon { name = item.icon, tone = if selected then "accent" else "muted" },
			ui.column {
				grow = true, width = 0, gap = "none",
				ui.text { item.title, weight = "medium", truncate = true },
				ui.text { item.detail, size = "small", tone = "muted", truncate = true },
			},
		},
		item.related and icon_button {
			icon = "message-square", size = "small", tooltip = `Go to chat · {item.related.title}`, msg = { open = item.related.target },
		},
		icon_button { icon = "folder", size = "small", tooltip = `Group {item.title}`, msg = { edit = item.key } },
		icon_button {
			icon = "pin", size = "small", active = pin, tooltip = if pin then `Unpin {item.title}` else `Pin {item.title}`, msg = { pin = item.key },
		},
	}
end

return mod<<State>> {
	title = "Window Manager",
	region = "activity",
	tab = { title = "Window Manager", icon = "panels-top-left" },
	guarded = true,
	subscribe = { "simple/chats" },
	styles = {
		[".wm-header"] = { padding = { 10, 14 }, border = "bottom", border_color = "border" },
		[".wm-section"] = { padding = { 0, 12 }, background = "secondary/60" },
		[".wm-section:hover"] = { background = "list-hover" },
		[".wm-row"] = { padding = { 0, 14 } },
		[".wm-row:hover"] = { background = "list-hover" },
		[".wm-row:selected"] = { background = "accent/12" },
		[".wm-footer"] = { padding = { 8, 14 }, border = "top", border_color = "border" },
	},

	init = function(previous: any)
		local kept = previous or {}
		query, filter, pinned, heard, notice = "", "all", false, 0, nil
		return_to_list()
		return { pins = kept.pins or {}, groups = kept.groups or {}, folded = kept.folded or {} }
	end,

	update = update,

	view = function(state, app, props: any)
		if not (props and props.shown) then return ui.column {} end
		local items = indexed(app, props)
		local data = results(state, items)
		local rows = data.rows
		local filtered = filter ~= "all" or pinned or query ~= ""
		return ui.column {
			grow = true, gap = "none",
			toolbar(data, #items),
			if data.count == 0 then ui.column {
				grow = true, align = "center", justify = "center", gap = "small",
				ui.icon { name = if filtered then "search" else "app-window", tone = "muted" },
				ui.text { if filtered then "No matches" else "No windows or apps yet", weight = "medium" },
				if filtered then ui.button { "Clear filters", variant = "outline", msg = "reset" }
					else ui.button { "Earlier Chats", variant = "outline", msg = "earlier" },
			} else ui.list {
				id = "wm-list", count = #rows, grow = true,
				scroll_to = data.current and data.current.row,
				row_height = function(i) return if rows[i].section then 32 else 54 end,
				row = function(i)
					local line = rows[i]
					if line.section then return heading(line.section) end
					local item = line.item
					local selected, pin = data.current.item == item, state.pins[item.key] == true
					return ui.memo(`wm-row-{item.slot}`, { item, selected, pin }, function()
						return freeze(row(item, selected, pin))
					end)
				end,
			},
			if data.editor then editor(data.editor) else host_controls(app),
		}
	end,
}
