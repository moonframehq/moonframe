-- A navigation for Simple: New Chat, Home and the apps by name, then the chats
-- and their open pull requests in sections that fold, and Settings at the end.
--
-- It only reads the list of chats, which needs no permission. Simple's shell
-- shows one when asked on the topic `simple/open`, and an app on `simple/go`.

local icon_button = use "icon-button"
local status_dot = use "status-dot"

type State = {
	-- The sections folded, by id.
	folded: { [string]: boolean },
	-- How each chat began, until its session has a title.
	titles: { [string]: string },
	-- The `n` of the last ask the shell heard.
	heard: number,
}

-- A line of the pane, as data: the list builds only those in sight.
type Line = {
	key: string,
	height: number,
	icon: string?,
	title: string,
	msg: any,
	selected: boolean?,
	strong: boolean?,
	quiet: boolean?,
	-- What the end of the line says.
	word: string?,
	alert: boolean?,
	working: boolean?,
	dot: string?,
	-- A section's heading: its id, and a button at its end.
	section: string?,
	button: any,
}

local ROW, HEADING = 31, 38
-- The chats listed. The rest are in Earlier Chats.
local MOST = 15

-- The number of the window a chat of Simple's writes, from its folder: one of
-- the app's `mods`, or on another computer the chat's place there. It is 0 for
-- one at work in a git worktree, which has none, whatever that is called.
local function window_of(chat: any): number?
	if chat.owner ~= "shell" then
		return nil
	end
	local path = chat.cwd or ""
	return tonumber(string.match(path, "/mods/window%-(%d+)$") or string.match(path, "/moonframe/chats/[^/]+/window%-(%d+)$") or "") or 0
end

-- A row's key, which has only plain characters and is 64 long at most.
local function key_of(kind: string, id: string): string
	local plain = string.gsub(id, "[^%w_-]", "-")
	return `{kind}-{string.sub(plain, -58)}`
end

local function icons_of(app: any): { [string]: string }
	local icons = {}
	for _, kind in app.kinds or {} do
		if kind.icon then
			icons[kind.kind] = kind.icon
		end
	end
	return icons
end

-- Puts what the chat does at the end of its line.
local function standing(line: Line, chat: any)
	local view = chat.view or {}
	local live = chat.status == "live"
	if live and chat.waiting then
		line.word = if chat.asks == "question" then "Question" elseif chat.asks == "permission" then "Permission" else "Asks you"
		line.alert = true
	elseif chat.status == "starting" or (live and view.status == "working") then
		line.working = true
	elseif chat.status == "failed" or (live and view.status == "failed") then
		line.word, line.alert = "Failed", true
	elseif chat.unread then
		line.dot, line.strong = "Finished while you were away", true
	end
end

-- Every chat of Simple's: favorites first, then the newest.
local function sorted(service: any): { any }
	local all: { any } = {}
	for at, chat in service.chats or {} do
		if window_of(chat) then
			table.insert(all, { at = at, chat = chat, favorite = chat.favorite == true, created = tonumber(chat.created) or 0 })
		end
	end
	table.sort(all, function(a: any, b: any)
		if a.favorite ~= b.favorite then
			return a.favorite
		elseif a.created ~= b.created then
			return a.created > b.created
		end
		return a.at < b.at
	end)
	local out: { any } = {}
	for _, each in all do
		table.insert(out, each.chat)
	end
	return out
end

-- The first ones, and the one shown even when it is older.
local function listed(all: { any }, shown: string?): { any }
	local out: { any } = {}
	for place, chat in all do
		if place <= MOST or chat.id == shown then
			table.insert(out, chat)
		end
	end
	return out
end

local function title_of(state: State, chat: any): string
	return (chat.view and chat.view.title) or state.titles[chat.id] or "New chat"
end

-- The open pull requests of all of them, each once. A chat knows only what it
-- did itself: one that any of them merged is done, and one closed is too,
-- unless another opened it again.
local function pulls_of(state: State, all: { any }): { Line }
	local pulls: { Line }, seen: { [string]: boolean } = {}, {}
	local states: { [string]: { [string]: boolean } } = {}
	for _, chat in all do
		for _, pull in (chat.view and chat.view.pull_requests) or {} do
			if pull.url and pull.state then
				states[pull.url] = states[pull.url] or {}
				states[pull.url][pull.state] = true
			end
		end
	end
	for url, found in states do
		seen[url] = found.Merged or (found.Closed and not found.Reopened) or nil
	end
	for _, chat in all do
		for _, pull in (chat.view and chat.view.pull_requests) or {} do
			if not pull.url or seen[pull.url] then
				continue
			end
			seen[pull.url] = true
			table.insert(pulls, { key = key_of("pull", `{pull.repo}-{pull.number}`), height = ROW, icon = "git-pull-request", title = title_of(state, chat), word = `#{pull.number}`, msg = { link = pull.url } })
		end
	end
	return pulls
end

local function lines_of(state: State, app: any, props: any): { Line }
	local lines: { Line } = {
		{ key = "new", height = ROW, icon = "square-pen", title = "New Chat", msg = { ask = { new = true } } },
		{ key = "home", height = ROW, icon = "house", title = "Home", msg = { ask = { home = true } } },
	}
	for _, list in { props.apps or {}, props.recent or {} } do
		for _, found in list do
			table.insert(lines, {
				key = key_of("app", found.id),
				height = ROW,
				icon = found.icon,
				title = found.title,
				msg = { go = { app = found.id } },
				selected = props.app == found.id,
				dot = if found.dot then "New" else nil,
			})
		end
	end

	local icons = icons_of(app)
	local all = sorted(app.chat or {})
	local chats = listed(all, props.chat)
	table.insert(lines, {
		key = "chats",
		height = HEADING,
		title = "Chats",
		section = "chats",
		button = { icon = "search", tooltip = "Earlier Chats", msg = { ask = { earlier = true } } },
	})
	for _, chat in if state.folded.chats then {} else chats do
		local window = window_of(chat)
		local line: Line = {
			key = key_of("chat", chat.id),
			height = ROW,
			icon = if window == 0 then "git-branch" else icons[`mod:window-{window}`] or "message-square",
			title = title_of(state, chat),
			msg = { ask = { chat = chat.id, window = window, title = state.titles[chat.id] } },
			selected = props.app == nil and props.chat == chat.id,
		}
		standing(line, chat)
		table.insert(lines, line)
	end
	if not state.folded.chats and app.chat and #chats == 0 then
		table.insert(lines, { key = "none", height = ROW, title = "None yet", quiet = true })
	elseif not state.folded.chats and #all > #chats then
		table.insert(lines, { key = "more", height = ROW, icon = "history", title = "All Chats…", quiet = true, msg = { ask = { earlier = true } } })
	end

	local pulls = pulls_of(state, all)
	if #pulls > 0 then
		table.insert(lines, { key = "pulls", height = HEADING, title = "Pull Requests", section = "pulls" })
		for _, pull in if state.folded.pulls then {} else pulls do
			table.insert(lines, pull)
		end
	end
	return lines
end

local function heading(state: State, line: Line): Element
	return ui.row {
		class = "chat-list-heading",
		height = HEADING,
		shrink = false,
		align = "center",
		ui.row {
			grow = true,
			align = "center",
			gap = "small",
			msg = { fold = line.section },
			ui.icon { name = if state.folded[line.section :: string] then "chevron-right" else "chevron-down", size = "small", tone = "muted" },
			ui.text { line.title, size = "small", weight = "medium" },
		},
		line.button and icon_button { icon = line.button.icon, size = "small", tooltip = line.button.tooltip, msg = line.button.msg },
	}
end

local function row(line: Line): Element
	return ui.row {
		class = "chat-list-row",
		height = ROW,
		shrink = false,
		align = "center",
		selected = line.selected,
		msg = line.msg,
		ui.row {
			width = 16,
			shrink = false,
			justify = "center",
			line.icon and ui.icon { name = line.icon :: any, size = "small", tone = if line.selected then "accent" else "muted" },
		},
		ui.row {
			grow = true,
			ui.text { line.title, truncate = true, tone = if line.quiet then "muted" else nil, weight = if line.strong then "medium" else nil },
		},
		line.word and ui.text { line.word, class = if line.alert then "chat-list-alert" else "chat-list-word", size = "small" },
		line.working and status_dot { status = "working", size = "small", spin = true },
		line.dot and ui.row { class = "chat-list-dot", width = 6, height = 6, shrink = false, tooltip = line.dot },
	}
end

return mod<<State>> {
	region = "navigation",
	title = "Chat List",
	subscribe = { "simple/chats" },
	tab = { title = "Chat List", icon = "panel-left", props = { width = 236, about = "Your apps and chats by name." } },

	styles = {
		[".chat-list-row"] = { padding = { 0, 8 }, gap = 9, radius = 7 },
		[".chat-list-row:hover"] = { background = "list-hover" },
		[".chat-list-row:selected"] = { background = "accent/15" },
		[".chat-list-heading"] = { padding = { 8, 2, 0, 6 }, gap = 4 },
		[".chat-list-word"] = { color = "muted-foreground" },
		[".chat-list-alert"] = { color = "danger" },
		[".chat-list-dot"] = { radius = 3, background = "accent" },
		[".chat-list-end"] = { padding = { 6, 8, 0, 8 }, border = "top", border_color = "border" },
	},

	init = function(previous: any)
		local state = previous or {}
		state.folded = state.folded or {}
		state.titles = state.titles or {}
		state.heard = state.heard or 0
		return state
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "simple/chats" then
			local told = msg.value or {}
			state.titles, state.heard = told.titles or {}, told.heard or 0
		elseif msg.ask then
			local ask = table.clone(msg.ask)
			ask.n = state.heard + 1
			return state, { { to = "topic:simple/open", msg = ask } }
		elseif msg.go then
			return state, { { to = "topic:simple/go", msg = msg.go } }
		elseif msg.fold then
			state.folded[msg.fold] = not state.folded[msg.fold]
		elseif msg.settings then
			return state, { { to = "app:window", msg = { open = "settings-chats" } } }
		elseif msg.link and string.match(msg.link, "^https://") then
			return state, { { to = "app:open", msg = msg.link } }
		end
	end,

	view = function(state, app, props)
		local lines = lines_of(state, app, props or {})
		return ui.column {
			grow = true,
			gap = "none",
			ui.list {
				id = "lines",
				grow = true,
				count = #lines,
				row_height = function(index)
					return lines[index].height
				end,
				row = function(index)
					local line = lines[index]
					return ui.column {
						-- On the row itself, so the list keeps its place.
						key = line.key,
						gap = "none",
						style = { padding = { 0, 8 } },
						if line.section then heading(state, line) else row(line),
					}
				end,
			},
			ui.column {
				class = "chat-list-end",
				shrink = false,
				gap = "none",
				row { key = "settings", height = ROW, icon = "settings", title = "Settings", msg = { settings = true } },
			},
		}
	end,
}
