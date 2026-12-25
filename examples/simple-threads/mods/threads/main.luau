-- Simple's chats in a sidebar, by what they need from you: the Inbox
-- (asking, failed or finished), Working, Snoozed until a time, and Settled
-- for those you are done with. A row is one line: what the chat waits on at
-- its end, or a dot when it finished while you were not looking. A settled
-- chat comes back by itself when its agent works or asks again, a snoozed
-- one when its time comes, or at once when it asks or fails.
--
-- It only reads the list of chats, which needs no permission: whether a chat
-- asks a question or for a permission, never what. Simple's shell shows one
-- when asked on the topic `simple/open`; it starts, prompts and deletes them
-- itself.

local empty_state = use "empty-state"
local group_header = use "group-header"
local icon_button = use "icon-button"
local menu = use "menu"
local pr_badge = use "pr-badge"
local status_dot = use "status-dot"

type Shell = { current: string?, titles: { [string]: string }, heard: number }

-- A chat as it was when settled. It stays settled while its newest entry is
-- the same, so a turn that ends in the same words, or runs while the app is
-- closed, brings it back too. An ended chat has no view, and keeps these.
type Filed = { newest: string?, title: string? }

-- A chat put away until its timer at the app's clock ends (`ends`, in unix
-- seconds, once the clock said); `left` is the seconds to go, as last told.
type Snoozed = { title: string?, ends: number?, left: number? }

type State = {
	settled: { [string]: Filed },
	snoozed: { [string]: Snoozed },
	folded: { [string]: boolean },
	shell: Shell,
	-- The chat whose snooze menu is open.
	menu: string?,
}

type Thread = {
	id: string,
	title: string,
	window: number,
	group: string,
	status: string,
	word: string?,
	-- Its turn ended while no window showed it.
	unread: boolean,
	-- What brings it to the top of the Inbox: lower first.
	rank: number,
	newest: string?,
	left: number?,
	pulls: { any },
}

local GROUPS = {
	{ id = "inbox", title = "Inbox" },
	{ id = "working", title = "Working" },
	{ id = "snoozed", title = "Snoozed" },
	{ id = "settled", title = "Settled" },
}

-- How long a snooze lasts, as its menu offers them.
local SNOOZES = {
	{ id = "1h", label = "For an hour", seconds = 3600 },
	{ id = "4h", label = "For four hours", seconds = 4 * 3600 },
	{ id = "1d", label = "For a day", seconds = 24 * 3600 },
	{ id = "1w", label = "For a week", seconds = 7 * 24 * 3600 },
}

-- Heights, in pixels: a heading, a chat's line, and its pull requests.
local HEADING, NAME, REQUESTS = 32, 32, 26

-- Pull requests a row has room for.
local PULLS = 2

-- Timers the app's clock runs for a mod at once: one a snooze. Past them,
-- Snooze is not offered, rather than refused.
local TIMERS = 16

local function snoozes(state: State): number
	local count = 0
	for _ in state.snoozed do
		count += 1
	end
	return count
end

local function timer(id: string): string
	return `snooze-{id}`
end

-- The number of the window a chat of Simple's writes, from its folder.
local function window_of(chat: any): number?
	if chat.owner ~= "shell" then
		return nil
	end
	return tonumber(string.match(chat.cwd or "", "window%-(%d+)$") or "")
end

-- What the chat is doing: its dot, the word at the end of its line where the
-- dot needs one, and how much it needs the user (lower first).
local function standing(chat: any): (string, string?, number)
	local view = chat.view
	-- An ended chat keeps its last view, which may say a turn runs.
	if chat.status == "live" and view then
		if chat.waiting then
			local word = if chat.asks == "question" then "Question" elseif chat.asks == "permission" then "Permission" else "Asks you"
			return "blocked", word, 0
		elseif view.status == "working" then
			return "working", nil, 3
		end
	end
	if chat.status == "starting" then
		return "working", "Starting", 3
	elseif chat.status == "failed" or (view and view.status == "failed") then
		return "blocked", "Failed", 1
	elseif chat.unread then
		return "done", nil, 2
	end
	return "idle", nil, 3
end

-- What is left, as short as the line's end has room for.
local function short(left: number): string
	if left < 3600 then
		return `{math.max(1, math.ceil(left / 60))}m`
	elseif left < 24 * 3600 then
		return `{math.ceil(left / 3600)}h`
	end
	return `{math.ceil(left / (24 * 3600))}d`
end

local function threads(state: State, service: any): { Thread }
	local list: { Thread } = {}
	for _, chat in (service and service.chats) or {} do
		local window = window_of(chat)
		if window then
			local view = chat.view or {}
			local status, word, rank = standing(chat)
			local filed = state.settled[chat.id]
			if filed and (status == "working" or status == "blocked" or (chat.view and view.newest ~= filed.newest)) then
				filed = nil
			end
			-- A snooze holds through a finished turn, not a question or a failure.
			local snoozed = state.snoozed[chat.id]
			if snoozed and status == "blocked" then
				snoozed = nil
			end
			local title = view.title or (filed and filed.title) or (snoozed and snoozed.title) or state.shell.titles[chat.id] or "New chat"
			table.insert(list, {
				id = chat.id,
				title = title,
				window = window,
				group = if filed then "settled" elseif snoozed and status ~= "working" then "snoozed" elseif status == "working" then "working" else "inbox",
				status = status,
				word = word,
				unread = chat.unread == true,
				rank = rank,
				newest = view.newest,
				left = snoozed and snoozed.left,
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
	return NAME + (if #thread.pulls > 0 then REQUESTS else 0)
end

-- The buttons under the pointer: snooze (or wake) and settle (or bring back).
-- One at work would come straight back, and one asking or failed wants you.
local function actions(state: State, thread: Thread): Element?
	if thread.group == "working" or thread.status == "blocked" then
		return nil
	end
	local buttons: { Element } = {}
	if thread.group == "snoozed" then
		table.insert(buttons, icon_button { icon = "alarm-clock-off", size = "small", tooltip = "Wake", msg = { wake = thread.id } })
	elseif thread.group == "inbox" and snoozes(state) < TIMERS then
		local clock = icon_button { icon = "alarm-clock", size = "small", tooltip = "Snooze", msg = { menu = thread.id } }
		-- The menu is built only while open: each row in sight has the button.
		if state.menu == thread.id then
			local items = {}
			for _, snooze in SNOOZES do
				table.insert(items, { id = snooze.id, label = snooze.label })
			end
			clock = ui.popover {
				open = true,
				dismiss = { menu = false },
				side = "bottom",
				align = "end",
				width = 180,
				content = menu { items = items, event = "snooze_for" },
				clock,
			}
		end
		table.insert(buttons, clock)
	end
	local settled = thread.group == "settled"
	table.insert(
		buttons,
		icon_button {
			icon = if settled then "undo-2" else "check",
			size = "small",
			tooltip = if settled then "Back to the Inbox" else "Settle",
			msg = if settled then { unsettle = thread.id } else { settle = thread.id, newest = thread.newest, title = thread.title },
		}
	)
	return ui.row { class = if state.menu == thread.id then "thread-actions-open" else "thread-actions", gap = "none", shrink = false, table.unpack(buttons) }
end

-- The end of a chat's line: what it waits on, when a snooze ends, or a dot
-- for what you have not read.
local function trailing(thread: Thread): Element?
	if thread.word then
		return ui.text { thread.word, class = if thread.status == "blocked" then "thread-word" else "thread-quiet", size = "small" }
	elseif thread.group == "snoozed" and thread.left then
		return ui.text { short(thread.left), class = "thread-quiet", size = "small" }
	elseif thread.unread then
		return ui.row { class = "thread-unread", width = 6, height = 6, shrink = false, tooltip = "Finished while you were away" }
	end
	return nil
end

local function row(state: State, thread: Thread): Element
	local pulls: { any } = {}
	for index = 1, math.min(#thread.pulls, PULLS) do
		table.insert(pulls, pull(thread.pulls[index]))
	end
	return ui.row {
		class = "thread",
		align = "center",
		shrink = false,
		selected = thread.id == state.shell.current,
		msg = { open = thread.id, window = thread.window },
		ui.row { width = 10, shrink = false, justify = "center", status_dot { status = thread.status, size = "small", spin = thread.status == "working" } },
		ui.column {
			grow = true,
			gap = "none",
			ui.row {
				align = "center",
				gap = "small",
				ui.row { grow = true, ui.text { thread.title, truncate = true, weight = if thread.unread then "medium" else nil } },
				trailing(thread),
			},
			#pulls > 0 and ui.row { class = "thread-pulls", gap = "small", table.unpack(pulls) },
		},
		actions(state, thread),
	}
end

-- Inbox first by what needs you most, each group otherwise in the app's order.
local function sorted(found: { Thread }, group: string): { Thread }
	if group ~= "inbox" then
		return found
	end
	local at: { [string]: number } = {}
	for index, thread in found do
		at[thread.id] = index
	end
	table.sort(found, function(a: Thread, b: Thread)
		if a.rank ~= b.rank then
			return a.rank < b.rank
		end
		return (at[a.id] :: number) < (at[b.id] :: number)
	end)
	return found
end

-- Asks the clock for the snooze of `id` again, as it forgets with the app.
local function restart(state: State): { any }
	local sends = {}
	for id, snoozed in state.snoozed do
		if snoozed.ends then
			table.insert(sends, send "provider:clock" { start = timer(id), ends = snoozed.ends })
		else
			-- Never told when it ends: the clock never took it.
			state.snoozed[id] = nil
		end
	end
	return sends
end

return mod<<State>> {
	region = "sidebar",
	title = "Threads",
	subscribe = { "simple/chats" },

	styles = {
		[".thread"] = { padding = { 6, 6, 6, 8 }, gap = 8, radius = 8 },
		[".thread:hover"] = { background = "list-hover" },
		[".thread:selected"] = { background = "accent/14" },
		[".thread-word"] = { color = "danger" },
		[".thread-quiet"] = { color = "muted-foreground" },
		[".thread-unread"] = { radius = 3, background = "accent" },
		[".thread-pulls"] = { padding = { 4, 0, 0, 0 } },
		[".thread-actions"] = { opacity = 0 },
		[".thread:hover .thread-actions"] = { opacity = 1 },
	},

	init = function(previous: any)
		local state = previous or {}
		state.settled = state.settled or {}
		state.snoozed = state.snoozed or {}
		state.folded = state.folded or { settled = true }
		state.shell = state.shell or { titles = {}, heard = 0 }
		state.menu = nil
		return state, restart(state)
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
			if state.snoozed[msg.settle] then
				state.snoozed[msg.settle] = nil
				return state, { send "provider:clock" { stop = timer(msg.settle) } }
			end
		elseif msg.unsettle then
			state.settled[msg.unsettle] = nil
		elseif msg.menu ~= nil then
			state.menu = if msg.menu == false or msg.menu == state.menu then nil else msg.menu
		elseif msg.snooze_for and state.menu and snoozes(state) < TIMERS then
			local id = state.menu :: string
			state.menu = nil
			for _, snooze in SNOOZES do
				if snooze.id == msg.snooze_for then
					state.snoozed[id] = { title = state.shell.titles[id], left = snooze.seconds }
					state.settled[id] = nil
					return state, { send "provider:clock" { start = timer(id), seconds = snooze.seconds } }
				end
			end
		elseif msg.wake then
			state.snoozed[msg.wake] = nil
			return state, { send "provider:clock" { stop = timer(msg.wake) } }
		elseif type(msg.clock) == "string" and string.sub(msg.clock, 1, 7) == "snooze-" then
			local id = string.sub(msg.clock, 8)
			local snoozed = state.snoozed[id]
			if msg.done or msg.error or msg.stopped then
				state.snoozed[id] = nil
			elseif snoozed then
				snoozed.ends = msg.ends or snoozed.ends
				snoozed.left = msg.left or snoozed.left
			end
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
					for _, thread in sorted(found, group.id) do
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
