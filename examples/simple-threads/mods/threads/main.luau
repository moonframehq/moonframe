-- Simple's chats in a sidebar, grouped by what they need from you: the
-- Inbox (finished, failed or asking), Working, and Settled for those you
-- are done with. A settled chat comes back by itself when its agent works
-- or asks again.
--
-- It only reads the chats. Simple's shell shows one when asked on the topic
-- `simple/open`; it starts, prompts and deletes them itself.

local empty_state = use "empty-state"
local group_header = use "group-header"
local icon_button = use "icon-button"
local pr_badge = use "pr-badge"
local status_dot = use "status-dot"

type Shell = { current: string?, titles: { [string]: string }, heard: number }

-- A chat as it was when settled. It stays settled while its newest entry is
-- the same, so a turn that ends in the same words, or runs while the app is
-- closed, brings it back too. An ended chat has no view, and keeps these.
type Filed = { newest: string?, title: string? }

type State = {
	settled: { [string]: Filed },
	folded: { [string]: boolean },
	shell: Shell,
}

type Thread = {
	id: string,
	title: string,
	window: number,
	group: string,
	status: string,
	word: string?,
	last: string?,
	newest: string?,
	pulls: { any },
}

local GROUPS = {
	{ id = "inbox", title = "Inbox" },
	{ id = "working", title = "Working" },
	{ id = "settled", title = "Settled" },
}

-- Heights, in pixels: a heading, a chat's name, the line under it, and its
-- pull requests.
local HEADING, NAME, UNDER, REQUESTS = 32, 36, 16, 26

-- Pull requests a row has room for.
local PULLS = 2

-- The number of the window a chat of Simple's writes, from its folder.
local function window_of(chat: any): number?
	if chat.owner ~= "shell" then
		return nil
	end
	return tonumber(string.match(chat.cwd or "", "window%-(%d+)$") or "")
end

-- What the chat is doing: its dot, and a word where the dot needs one.
local function standing(chat: any): (string, string?)
	local view = chat.view
	-- An ended chat keeps its last view, which may say a turn runs.
	if chat.status == "live" and view then
		if #(view.permissions or {}) > 0 then
			return "blocked", "Asks you"
		elseif view.status == "working" then
			return "working", nil
		end
	end
	if chat.status == "starting" then
		return "working", "Starting"
	elseif chat.status == "failed" or (view and view.status == "failed") then
		return "blocked", "Failed"
	end
	return "idle", nil
end

local function threads(state: State, service: any): { Thread }
	local list: { Thread } = {}
	for _, chat in (service and service.chats) or {} do
		local window = window_of(chat)
		if window then
			local view = chat.view or {}
			local status, word = standing(chat)
			local filed = state.settled[chat.id]
			if filed and (status == "working" or word == "Asks you" or (chat.view and view.newest ~= filed.newest)) then
				filed = nil
			end
			table.insert(list, {
				id = chat.id,
				title = view.title or (filed and filed.title) or state.shell.titles[chat.id] or "New chat",
				window = window,
				group = if filed then "settled" elseif status == "working" then "working" else "inbox",
				status = status,
				word = word,
				last = view.last,
				newest = view.newest,
				pulls = view.pull_requests or {},
			})
		end
	end
	return list
end

local function pull(request: any): Element
	local tone = if request.state == "Merged" then "merged" elseif request.state == "Closed" then "closed" else "draft"
	return pr_badge {
		number = request.number,
		tone = tone,
		icon = if tone == "draft" then "git-pull-request" else nil,
		tooltip = `{request.repo}#{request.number}`,
		msg = { link = request.url },
	}
end

local function height_of(thread: Thread): number
	return NAME + (if thread.word or thread.last then UNDER else 0) + (if #thread.pulls > 0 then REQUESTS else 0)
end

local function row(state: State, thread: Thread): Element
	local pulls: { any } = {}
	for index = 1, math.min(#thread.pulls, PULLS) do
		table.insert(pulls, pull(thread.pulls[index]))
	end
	local settled = thread.group == "settled"
	local under = thread.word or thread.last
	return ui.row {
		class = "thread",
		align = "center",
		shrink = false,
		selected = thread.id == state.shell.current,
		msg = { open = thread.id, window = thread.window },
		ui.row { width = 10, shrink = false, justify = "center", status_dot { status = thread.status, size = "small" } },
		ui.column {
			grow = true,
			gap = "none",
			ui.text { thread.title, truncate = true },
			under and ui.text { under, class = if thread.word then "thread-word" else "thread-last", truncate = true },
			#pulls > 0 and ui.row { class = "thread-pulls", gap = "small", table.unpack(pulls) },
		},
		-- One at work, or asking, would come straight back.
		thread.group ~= "working" and thread.word ~= "Asks you" and ui.row {
			class = "thread-file",
			shrink = false,
			icon_button {
				icon = if settled then "undo-2" else "check",
				size = "small",
				tooltip = if settled then "Back to the Inbox" else "Settle",
				msg = if settled then { unsettle = thread.id } else { settle = thread.id, newest = thread.newest, title = thread.title },
			},
		},
	}
end

return mod<<State>> {
	region = "sidebar",
	title = "Threads",
	subscribe = { "simple/chats" },

	styles = {
		[".thread"] = { padding = { 6, 6, 6, 8 }, gap = 8, radius = 8 },
		[".thread:hover"] = { background = "list-hover" },
		[".thread:selected"] = { background = "accent/14" },
		[".thread-last"] = { size = "small", color = "muted-foreground" },
		[".thread-word"] = { size = "small", color = "danger" },
		[".thread-pulls"] = { padding = { 4, 0, 0, 0 } },
		[".thread-file"] = { opacity = 0 },
		[".thread:hover .thread-file"] = { opacity = 1 },
	},

	init = function(previous: any)
		local state = previous or {}
		state.settled = state.settled or {}
		state.folded = state.folded or { settled = true }
		state.shell = state.shell or { titles = {}, heard = 0 }
		return state
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "simple/chats" then
			local told = msg.value or {}
			state.shell = { current = told.current, titles = told.titles or {}, heard = told.heard or 0 }
		elseif msg.open then
			return state, { { to = "topic:simple/open", msg = { n = state.shell.heard + 1, chat = msg.open, window = msg.window } } }
		elseif msg.settle then
			state.settled[msg.settle] = { newest = msg.newest, title = msg.title }
		elseif msg.unsettle then
			state.settled[msg.unsettle] = nil
		elseif msg.fold then
			state.folded[msg.fold] = not state.folded[msg.fold]
		elseif msg.link and string.match(msg.link, "^https://") then
			return state, { { to = "app:open", msg = msg.link } }
		end
	end,

	view = function(state, app)
		local all = threads(state, app.chat)
		-- What each row shows, as data: the list builds only those in sight.
		local rows: { { key: string, heading: any, thread: Thread? } } = {}
		for _, group in GROUPS do
			local found: { Thread } = {}
			for _, thread in all do
				if thread.group == group.id then
					table.insert(found, thread)
				end
			end
			if #found > 0 then
				local folded = state.folded[group.id] == true
				table.insert(rows, { key = `group-{group.id}`, heading = { title = group.title, count = #found, collapsed = folded, toggle = { fold = group.id } } })
				if not folded then
					for _, thread in found do
						table.insert(rows, { key = `thread-{thread.id}`, heading = nil, thread = thread })
					end
				end
			end
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				shrink = false,
				align = "center",
				style = { padding = { 0, 10, 6, 16 } },
				ui.text { "Threads", weight = "semibold" },
			},
			#rows == 0 and empty_state { icon = "inbox", title = "No chats yet", message = "They show here once you start one." },
			#rows > 0 and ui.list {
				id = "threads",
				grow = true,
				count = #rows,
				row_height = function(index)
					local thread = rows[index].thread
					return if thread then height_of(thread) else HEADING
				end,
				row = function(index)
					local shown = rows[index]
					return ui.column {
						-- On the row itself, so the list keeps its place as chats
						-- move between groups.
						key = shown.key,
						gap = "none",
						style = { padding = { 0, 8 } },
						if shown.thread then row(state, shown.thread) else group_header(shown.heading),
					}
				end,
			},
		}
	end,
}
