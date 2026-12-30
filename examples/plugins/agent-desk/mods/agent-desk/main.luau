-- Agent Desk is an activity. Simple owns both the session you continue
-- and the separate conversation beside the desk.
local sessions = use "agent-desk-sessions"
local dropdown = use "dropdown"
local empty_state = use "empty-state"
local icon_button = use "icon-button"
local search_field = use "search-field"
local segmented = use "segmented"
local status_dot = use "status-dot"

type State = {
	group: string, filter: string, favorites: boolean, menu: boolean, query: string,
	folded: { [string]: boolean }, selected: string?,
	titles: { [string]: string }, heard: number,
	panel: boolean, panel_heard: number, refused: string?,
}

local function navigation(state: State, ask: any): { any }
	ask.n = state.heard + 1
	return { { to = "topic:simple/open", msg = ask } }
end

-- The one-use key comes from the shell's mount, never from a topic.
local function beside(state: State, key: string, show: boolean, draft: string?): { any }
	local ask = {
		app = "agent-desk", key = key, n = state.panel_heard + 1, show = if show then "side" else false,
		context = if draft then { title = "Session", text = draft } else nil,
	}
	return { { to = "topic:simple/app-chat", msg = ask } }
end

local function update(state: State, msg: any, props: any): (State?, { any }?)
	if not (props and props.shown) then
		return nil, nil
	end
	if msg == "earlier" then
		return state, navigation(state, { earlier = true })
	elseif msg == "favorites" then
		state.favorites = not state.favorites
	elseif msg == "reset" then
		state.favorites, state.query, state.filter, state.menu = false, "", "all", false
	elseif msg == "clear" then
		state.query = ""
	elseif msg == "close" then
		state.selected = nil
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif msg.topic == "simple/chats" then
		local shell = msg.value
		if type(shell) == "table" and type(shell.heard) == "number" then
			state.heard = shell.heard
			state.titles = if type(shell.titles) == "table" then shell.titles else {}
		end
	elseif msg.topic == "simple/app-chat-shown" then
		local shown = msg.value
		if type(shown) ~= "table" or type(shown.heard) ~= "number" then
			return nil, nil
		end
		state.panel_heard = shown.heard
		state.panel = shown.app == "agent-desk" and shown.show == "side"
		state.refused = if shown.app == "agent-desk" and type(shown.refused) == "string" then shown.refused else nil
	elseif msg.topic then
		return nil, nil
	elseif msg.open then
		return state, navigation(state, { chat = msg.open, window = msg.window, title = msg.title })
	elseif msg.folder then
		return state, navigation(state, { new = true, folder = msg.folder })
	elseif msg.beside ~= nil and props.chat_key then
		return state, beside(state, props.chat_key, msg.beside, msg.draft)
	elseif msg.select then
		state.selected = if state.selected == msg.select then nil else msg.select
	elseif msg.group then
		state.group = msg.group
	elseif msg.fold then
		state.folded[msg.fold] = not state.folded[msg.fold] or nil
	elseif msg.menu ~= nil then
		state.menu = msg.menu
	elseif msg.pick then
		state.filter, state.menu = msg.pick, false
	elseif msg.msg == "query" then
		state.query = msg.value or ""
	end
	return state, nil
end

local function header(state: State, data: any, key: string?): Element
	local count = if data.total == data.count then tostring(data.count) else `{data.count} of {data.total}`
	return ui.column {
		class = "desk-header", shrink = false, gap = "small",
		ui.row {
			align = "center", gap = "small",
			ui.text { "Agent Desk", weight = "semibold" },
			ui.text { count, tone = "muted", size = "small" },
			ui.spacer(),
			icon_button { icon = "history", tooltip = "Earlier Chats", msg = "earlier", size = "small" },
			key and ui.button {
				if state.panel then "Close chat" else "Chat beside",
				small = true, icon = "message-square", variant = "outline", msg = { beside = not state.panel },
			},
		},
		ui.row {
			align = "center", gap = "small",
			search_field { id = "desk-search", value = state.query, placeholder = "Search sessions", change = "query", cancel = "clear", grow = true, icon = true },
			state.query ~= "" and icon_button { icon = "x", size = "small", tooltip = "Clear search", msg = "clear" },
			icon_button { icon = "star", tooltip = "Favorites only", active = state.favorites, msg = "favorites" },
		},
		ui.row {
			align = "center", gap = "small",
			segmented {
				small = true, event = "group", selected = state.group,
				options = { { id = "project", label = "Project" }, { id = "status", label = "Status" } },
			},
			ui.spacer(),
			dropdown {
				selected = state.filter, options = data.options, open = state.menu, width = 180,
				align = "end", toggle = { menu = not state.menu }, dismiss = { menu = false },
			},
		},
		state.refused and ui.text { state.refused, tone = "warning", size = "small", wrap = true },
	}
end

-- A list can reuse a checked row when the entire tree, including the
-- messages on it, is immutable. Each row owns all of these tables.
local function seal(tree: unknown)
	if type(tree) ~= "table" then
		return
	end
	for _, child in tree do
		seal(child)
	end
	table.freeze(tree)
end

local function heading(key: string, group: any, searching: boolean): Element
	return ui.row {
		key = key, class = "desk-group", height = 34, align = "center", gap = "small",
		msg = if searching then nil else { fold = group.id },
		not searching and ui.icon { name = if group.folded then "chevron-right" else "chevron-down", size = "small", tone = "muted" },
		if group.dot then status_dot { status = group.dot, size = "small" } else ui.icon { name = "folder", tone = "muted", size = "small" },
		ui.text { group.title, weight = "medium", truncate = true },
		ui.text { tostring(#group.items), tone = "muted", size = "small" },
	}
end

local function location(item: any): string
	return if item.branch == "" then item.project else `{item.project} / {item.branch}`
end

-- A streaming answer changes none of these fields. Keep the row, including
-- its button, while the title, status and action stay the same.
local function session_row(key: string, item: any, selected: boolean): Element
	local detail = `{item.agent} · {location(item)}`
	return ui.memo(`session-{item.id}`, { key, item.title, item.word, detail, item.window, item.favorite, selected }, function()
		local label = if item.status == "waiting" then "Review" elseif item.status == "idle" then "Continue" else "Open"
		local row = ui.row {
			key = key, class = "desk-row", height = 58, align = "center", selected = selected, gap = "small",
			ui.row {
				grow = true, align = "center", gap = "small", msg = { select = item.id }, tooltip = `Details for {item.title} · {item.word} · {detail}`,
				status_dot { status = item.dot },
				ui.column {
					grow = true, gap = "none",
					ui.row {
						gap = "small", align = "center",
						item.favorite and ui.icon { name = "star", tone = "accent", size = "small" },
						ui.text { item.title, truncate = true, weight = "medium" },
					},
					ui.row {
						gap = "small", align = "center",
						ui.text { item.word, size = "small", tone = if item.dot == "blocked" then "danger" else "muted" },
						ui.text { detail, tone = "muted", size = "small", truncate = true },
					},
				},
			},
			ui.button {
				label, variant = "ghost", small = true, icon = "arrow-up-right",
				msg = { open = item.id, window = item.window, title = item.title },
			},
		}
		seal(row)
		return row
	end)
end

-- Only session metadata already shared in the chat list can reach the
-- public draft topic. Tool labels stay in this view.
local function details(item: any, key: string?): Element
	local tools = item.tools
	local activity = if not tools then "Open the chat to see tool activity."
		elseif #tools == 0 then "No running tools reported"
		else table.concat(tools, " · ")
	local draft = `Session “{item.title}”\n{location(item)} · {item.agent} · {item.word}\n`
	return ui.column {
		class = "desk-details", gap = "small", shrink = false,
		ui.row {
			align = "center", gap = "small",
			ui.row { grow = true, ui.text { item.title, weight = "semibold", truncate = true } },
			icon_button { icon = "x", size = "small", tooltip = "Close details", msg = "close" },
		},
		ui.row {
			align = "center", gap = "small", tooltip = item.path,
			ui.icon { name = "folder", tone = "muted", size = "small" },
			ui.text { item.path, size = "small", truncate = true },
		},
		item.pull and ui.row {
			align = "center", gap = "small",
			ui.icon { name = "git-pull-request", tone = "muted", size = "small" },
			ui.text { item.pull, size = "small", truncate = true },
		},
		ui.row {
			align = "center", gap = "small", tooltip = activity,
			ui.icon { name = "wrench", tone = "muted", size = "small" },
			ui.text { activity, size = "small", truncate = true },
		},
		ui.row {
			gap = "small",
			key and ui.button { "Draft beside", small = true, icon = "message-square", variant = "outline", msg = { beside = true, draft = draft } },
			item.folder and ui.button { "New chat here", small = true, icon = "square-pen", variant = "ghost", msg = { folder = item.folder } },
		},
	}
end

return mod<<State>> {
	title = "Agent Desk",
	region = "activity",
	tab = { title = "Agent Desk", icon = "messages-square" },
	guarded = true,
	subscribe = { "simple/chats", "simple/app-chat-shown" },
	styles = {
		[".desk-header"] = { padding = { 10, 12 }, border = "bottom", border_color = "border" },
		[".desk-group"] = { padding = { 0, 10 }, background = "secondary/60" },
		[".desk-group:hover"] = { background = "list-hover" },
		[".desk-row"] = { padding = { 0, 12 } },
		[".desk-row:hover"] = { background = "list-hover" },
		[".desk-row:selected"] = { background = "accent/12" },
		[".desk-details"] = { padding = { 8, 12, 12, 12 }, background = "secondary/50", border = "top", border_color = "border" },
	},

	init = function(previous: any)
		local kept = previous or {}
		return {
			group = kept.group or "project", folded = kept.folded or {}, favorites = false, filter = "all",
			menu = false, query = "", titles = {}, heard = 0, panel = false, panel_heard = 0,
		}
	end,

	update = update,

	view = function(state, app, props: any)
		if not (props and props.shown) then
			return ui.column {}
		end
		local projects: any = app.projects
		local data: any = sessions { state = state, service = app.chat or {}, projects = projects and projects.projects }
		local rows = data.rows
		local searching = state.query ~= ""
		return ui.column {
			grow = true, gap = "none",
			header(state, data, props.chat_key),
			if data.total == 0 then empty_state {
				icon = "messages-square", title = "No sessions yet", message = "Start a conversation in Simple or open Earlier Chats.",
			} elseif data.count == 0 then ui.column {
				grow = true, align = "center", justify = "center",
				ui.text { "No matching sessions", weight = "medium" },
				ui.button { "Clear filters", variant = "outline", msg = "reset" },
			} else ui.list {
				id = "desk-sessions", count = #rows, grow = true,
				row_height = function(i)
					return if rows[i].chat then 58 else 34
				end,
				row = function(i)
					local row = rows[i]
					if row.chat then
						return session_row(row.key, row.chat, row.chat.id == state.selected)
					end
					local group = row.heading
					return ui.memo(`section-{group.id}`, { row.key, group.title, group.folded, #group.items, searching }, function()
						local head = heading(row.key, group, searching)
						seal(head)
						return head
					end)
				end,
			},
			data.selected and details(data.selected, props.chat_key),
		}
	end,
}
