-- Simple's shell: one chat, and beside it whatever that chat's agent built.
--
-- Each chat's window is the mod `window-<number>` that the
-- agent writes in the user's own `mods` folder (components/simple-chat tells it how). The
-- shell shows it as soon as it is there and puts the chat where the mod's
-- `tab.props` says. The chat is the shell's, not the window's, so a window
-- that breaks never takes away the means to mend it.
--
-- Packages fill `activity` (full-window apps), `sidebar`, `right` (tabs beside
-- the agent's), `status` or `status-right`. This guarded shell hears them on
-- `simple/open` (show a chat or a new one) and publishes on `simple/chats`.
-- With permission `app:suggest` puts words in the box; only the user sends.

local apps_asks = use "apps-asks"
local chat_lookup = use "chat-lookup"
local forget_chats = use "forget-chats"
local history_watch = use "history-watch"
local home_requests = use "home-requests"
local icon_button = use "icon-button"
local layout_asks = use "layout-asks"
local navigation_asks = use "navigation-asks"
local palette_asks = use "palette-asks"
local app_bar = use "app-bar"
local popup_desk = use "popup-desk"
local new_worktree = use "new-worktree"
local plugin_chats = use "plugin-chats"
local plugin_show = use "plugin-show"
local plugin_stage = use "plugin-stage"
local simple_apps = use "simple-apps"
local simple_bar = use "simple-bar"
local simple_commands = use "simple-commands"
local simple_frame = use "simple-frame"
local simple_body = use "simple-body"
local simple_helpers = use "simple-helpers"
local simple_layout = use "simple-layout"
local simple_navigation = use "simple-navigation"
local simple_palette = use "simple-palette"
local palette_told = use "palette-told"
local simple_panes = use "simple-panes"
local simple_question = use "simple-question"
local simple_told = use "simple-told"
local simple_trail = use "simple-trail"
local status_line = use "status-line"
local tree_asks = use "tree-asks"
local work_chats = use "work-chats"
local work: any = work_chats { data = true }
local branches: any = use "simple-branch" { data = true }
local seats: any = use "chat-seats" { data = true }
local workflows: any = use "workflow-asks" { data = true }
local many: any = forget_chats { data = true }
local popups: any = popup_desk { data = true }
local shows: any = plugin_show { data = true }
local chat_asks: any = plugin_chats { data = true }
local stages: any = plugin_stage { data = true }
local palette: any = palette_asks { data = true }
local layouts: any = layout_asks { data = true }
local navigating: any = navigation_asks { data = true }
local pages: any = apps_asks { data = true }
local trails: any = simple_trail { data = true }
local trees: any = tree_asks { data = true }
local look: any = chat_lookup {}
local all_chats, entry, kind_of, records, title_of = look.all_chats, look.entry, look.kind_of, look.records, look.title_of

-- `n` is its place in this window's list, `window` the number of the window
-- its agent writes: the chat provider gives those out, for every window of
-- the app and every launch.
-- `room` counts the times it was opened with no room for its window.
type Chat = { n: number, window: number, chat: string, title: string?, room: number? }

type State = {
	-- The app shown over the chats, and those opened once.
	app: string?, from: any?, -- `from`: the way back, as components/app-go says
	seen: { [string]: boolean },
	current: number?, -- the chat shown, nil for a new one
	copy: string?, -- from `app.chat.copies`
	example: string?, -- from `app.chat.examples`
	-- The saved UI a new chat starts from: opened beside it, or to copy.
	opened: string?,
	seed: string?, branch: any,
	-- The worktree a new chat is to work in (components/tree-chat); `sure` for one
	-- just added here. And the repository a new worktree is asked for.
	folder: { path: string, sure: boolean? }?,
	adding: { repo: string, n: number }?,
	home: boolean?, -- the dashboard, or the saved UI picked as Home
	plain: boolean?, note: any, notes: number?, front: any, fronted: number?, fronts: number?, -- components/plugin-show
	start: string, -- `last`, `new`, `home` or a saved UI's id
	home_choice: number?, -- the last launch choice requested
	back: { title: string, version: string, replaced: string, n: number, mended: boolean? }?, -- the version the window of the chat `n` went back to, and from which
	broken: { any }?, -- what of the windows fails now (components/window-mender)
	-- The last `n` given out.
	last: number,
	-- Started chats, newest first.
	chats: { Chat },
	history: boolean,
	-- How often ⌘F was pressed over an app.
	finds: number?, reports: number?,
	-- The place Earlier Chats opens on, when not the usual one, or the Apps
	-- page (components/apps-asks). `listed`: the one Earlier Chats shows.
	place: string?, listed: string?,
	words: string?, -- what it opens on a search for
	palette: boolean?, picks: { [string]: number }?, -- the command palette shows, and what was chosen in it
	-- The first favorites, offered over a new chat.
	favorites: { any },
	-- What a new chat is to be asked as it first shows.
	workflow: any?, begin: any?, aside: string?, seats: any, -- `aside` is for its agent, not shown; `seats` is components/chat-seats'
	-- The app's window is the one in front, and what the chat provider was
	-- last told this one shows: a chat's id, or `false`.
	active: boolean,
	viewing: (string | boolean)?,
	-- The chat this window has open, seen or not, as last told.
	behind: (string | boolean)?, nearby: string?, -- and those beside it
	-- A chat asked for that is not loaded yet.
	loading: string?,
	-- The windows and apps for which the user went back to the navigation they
	-- have everywhere (components/simple-navigation), by mod.
	usual: { [string]: boolean },
	layout: any?, -- the chats open together: components/layout-asks
	-- Only the chat, for a window that is in the way.
	alone: boolean,
	-- A package's sidebar shows, where there is one.
	sidebar: boolean,
	-- The panel on the right shows, where there is room for it: until the
	-- user says, when it has a tab.
	panel: boolean?,
	panel_width: number?, sidebar_width: number?, -- as the user dragged them
	-- What of a chat's sub-agents was last asked for, to show in it.
	progress: any, questions: any, progress_front: boolean?,
	agents: { n: number, job: string?, chat: string, pick: (string | boolean)? }?,
	-- The chats with an empty tab in it, and the tabs each has beside it.
	blank: { [string]: { [string]: boolean } }?,
	-- How often an agent asked for room, each once acted on by its size.
	room: number?,
	-- The window has grown past the launcher, so closing Earlier Chats
	-- leaves it as it is rather than giving the room back.
	roomy: boolean, barred: boolean?, -- `barred`: it was asked for with room for the activity bar
	-- A chat's Tools panel is open (components/mcp-servers), so closing Earlier
	-- Chats keeps the room it needs: the `n` of the chat an agent opened it for.
	tools: boolean | number,
	poked: number?, -- components/plugin-chats
	-- The `n` of the last `simple/open` acted on: a topic keeps its last
	-- value, so a reload or the next launch hears it again.
	heard: number,
	opening: { id: string, chat: string, window: number, source: { [string]: any } }?,
	-- The window reopens as it was. Not set by a version that didn't.
	reopens: boolean, launches: number?, -- and how often it did
	-- Why the chat provider would not mark one more favorite, until the user
	-- does something else.
	refused: string?,
	-- What a new chat offers to start from, as the agent last suggested
	-- (components/simple-ideas); kept for the next launch.
	ideas: { any }?,
	-- Where each chat's views show, by chat and view: components/window-places
	-- says.
	placed: { [string]: { views: { any }, panes: { any }, tabs: { [string]: boolean }?, out: { [string]: boolean } } },
	-- What a package last suggested sending, for the chat shown then.
	suggested: { n: number, seat: number, text: string, by: string, key: string? }?,
	stages: any, -- the chats each plugin shows a page beside (components/plugin-stage)
	-- Which chat works on which item of a list (components/work-chats).
	work: { any }?,
	mute_popups: boolean?, popups: any, welcome: { launch: number, ids: { string }? }?, -- what agents show over it all (components/popup-desk)
}

-- What the app's window grows to as a chat's window first shows.
local ROOM = { width = 1180, height = 760 }
-- How wide a package's sidebar starts.
local SIDEBAR = 240
-- How wide the panel on the right starts, and the least it leaves the chat, and
-- the chat with a window beside it.
local PANEL = 320
local BESIDE_PANEL, BOTH_BESIDE_PANEL = 360, 640
-- How high the packages' status line is.
local STATUS = 28

-- It opens as a launcher, only as high as the field to write in, and grows
-- to a chat once there is more to show. Over the field, a row of ideas.
local LAUNCHER = { width = 680, height = 184 }
local CHAT, WELCOME, SHELF = { width = 680, height = 480 }, { width = 760, height = 516 }, { width = 680, height = 248 }

-- Earlier Chats has its folders beside the list.
local LIST = { width = 860, height = 560 }

-- One more favorite than a new chat offers (components/favorite-pills), to know
-- whether there are more.
local FAVORITES = 5

-- What says where a chat's views show.
local PLACES = "window-places#places"

local window_of, record = look.window_of, look.record

-- What the provider keeps of a chat's window.
local function versions_of(app: any, chat: Chat): any
	return app.chat and app.chat.versions and app.chat.versions[`window-{chat.window}`]
end

local current: (State) -> Chat? = look.current

-- What an agent is told of the app as it shows.
local function tells(state: State, app: any): any
	local chats: { any } = {}
	local by_id = records(app)
	for _, chat in all_chats(state, app) do
		local shown = window_of(app, chat.window)
		local live = by_id[chat.chat]
		table.insert(chats, {
			id = `{chat.window}:{chat.chat}`,
			title = title_of(live, chat),
			window = `window-{chat.window}`,
			kind = shown and shown.title,
			shown = chat.n ~= nil and chat.n == state.current,
			favorite = live ~= nil and live.favorite == true,
		})
	end
	local apps: { any } = {}
	for id, found in (simple_apps { app = app, chats = all_chats(state, app) } :: any).all do
		table.insert(apps, { id = id, title = found.title, kept = found.kept, shown = id == state.app })
	end
	local told: { [string]: any } = { apps = apps, chats = chats, list_open = state.history, window_hidden = state.alone, saved_uis = app.chat and app.chat.saved, opens_with = state.start }
	local more: any = simple_told { app = app }
	local shown = current(state)
	local navigation: any = simple_navigation { app = app, state = state }
	local layout: any = simple_layout { app = app, state = state }
	told.layout = { usual = layout.usual, shown = layout.shown, styles = layout.styles }
	told.navigation = { usual = navigation.usual, shown = navigation.shown.id, styles = navigation.styles }
	if shown then
		local placed = state.placed[shown.chat]
		told.views = if placed then placed.views else {}
		more = simple_told { app = app, live = record(app, shown.chat), versions = versions_of(app, shown) }
	end
	for name, value in more do
		told[name] = value
	end
	return told
end

-- What the user is asked before an agent does one of those that ask.
local function question(state: State, app: any, command: string, value: string?): (string?, string?)
	local asked: any = simple_question { app = app, state = state, command = command, value = value }
	return asked.text, asked.yes
end

-- The launcher gives back the room Earlier Chats or Tools grew it by, once
-- neither shows, unless the user resized it since (`app:grow` keeps that).
local function give_back(state: State): { any }?
	if state.history or state.tools or state.roomy or state.app or state.current ~= nil then
		return nil
	end
	return { { to = "app:grow", msg = "back" } }
end

-- Leaves Earlier Chats.
local function close_history(state: State): { any }?
	if not state.history then return nil end
	state.history = false
	return give_back(state)
end

-- Opens Earlier Chats on its chats, at `place` if one is named.
local function open_history(state: State, place: string?): { any }
	state.app, state.history = nil, true
	state.place, state.words = place, nil
	return { { to = "app:grow", msg = LIST } }
end

-- Leaves what shows for an empty new chat, which starts from nothing yet.
local function fresh(state: State)
	state.loading, state.opening = nil, nil
	state.home, state.plain = nil, nil
	state.app, state.current = nil, nil
	state.copy, state.example = nil, nil
	state.opened, state.back = nil, nil
	state.seed, state.folder, state.aside, state.branch = nil, nil, nil, nil
	seats.leave(state)
	state.tools = false
end

local function go_home(state: State): { any }
	fresh(state)
	state.history, state.home, state.roomy = false, true, true
	return { { to = "app:grow", msg = ROOM } }
end

-- Shows a saved UI beside a new chat, which starts on it.
local function open_saved(state: State, id: string, from: any?): { any }
	fresh(state)
	state.opened, state.from = id, from
	state.alone = false
	state.history = false
	state.roomy = true
	return { { to = "app:grow", msg = CHAT } }
end

-- Asks for a chat, which may be too old to be loaded, and to `wake` it: to
-- start its agent again if that ended while the app was closed.
local function loading(state: State, id: string, wake: boolean): any
	state.loading = id
	return { to = "provider:chat", msg = { open_past = id, wake = wake, id = `open-past:{id}` } }
end

-- Shows a chat, taking one that another window of the app started into this
-- one's list, and asks for all of it: its view may be one already there, which
-- another chat was in, and that asks only as it starts. `room_check` answers
-- where there is no room for its window.
local function open(state: State, chat: any, wake: boolean, loaded: boolean?): { any }
	for _, kept in state.chats do
		if kept.chat == chat.chat then
			chat = kept
		end
	end
	if not chat.n then
		chat = { n = seats.take(state), window = chat.window, chat = chat.chat, title = chat.title }
		table.insert(state.chats, chat)
	end
	fresh(state)
	popups.opened(state, `window-{chat.window}`)
	state.current = chat.n
	state.history = false
	-- It shows in the room Earlier Chats made, or makes some.
	state.roomy = true
	local sends: { any } = {
		{ to = "provider:chat", msg = { focus = chat.chat } },
		{ to = "app:grow", msg = CHAT },
		{ to = "room-check#room", msg = "open" },
	}
	if not loaded then table.insert(sends, 2, loading(state, chat.chat, wake)) end
	return sends
end

-- Shows a `copy` someone sent or an `example`, which reads it.
local function open_shared(state: State, kind: "copy" | "example", id: string): { any }
	fresh(state)
	if kind == "copy" then
		state.copy = id
	else
		state.example = id
	end
	state.history = false
	state.roomy = true
	return { { to = "provider:chat", msg = { [`show_{kind}`] = id } }, { to = "app:grow", msg = CHAT } }
end

-- Boards reset before launch. By the first prompt a warm chat already has its pass.
local function revoke(sends: { any }, number: number?, closing: boolean): { any }
	for name, ask in if number then { accounts = "revoke", boards = if closing then "revoke" else nil, mcp = if closing then "forget" else nil, msgvault = "revoke", shared = "forget" } else {} :: { [string]: string } do
		table.insert(sends, { to = `provider:{name}`, msg = { [ask] = `window-{number}` } })
	end
	return sends
end

-- Takes a chat off the list, and ends it.
local function forget(state: State, id: string, window: number?): (State, { any })
	for index, row in state.favorites do
		if row.chat == id then
			table.remove(state.favorites, index)
			break
		end
	end
	if window then state.usual[`window-{window}`] = nil end
	for index, chat in state.chats do
		if chat.chat == id then
			table.remove(state.chats, index)
			if state.current == chat.n then
				state.current = nil
			end
			break
		end
	end
	local sends: { any } = { { to = "provider:chat", msg = { close = id } }, { to = "topic:shell/closed-chat", msg = id }, { to = PLACES, msg = { forget = id } } }
	if work.forget(state, id) then table.insert(sends, work.told(state) :: any) end
	if window then popups.forget(state, `window-{window}`) end
	return state, revoke(sends, window, true)
end

-- One of `COMMANDS` with a value, as an agent ran it.
local function run(state: State, command: string, value: string): (State, { any }?)
	local shown = current(state)
	if command == "keep-app" or command == "remove-app" then
		return state, { { to = "provider:chat", msg = if command == "keep-app" then { keep_app = value } else { drop_app = value } } }
	elseif command == "set-navigation" or command == "set-layout" then
		return state, { { to = "provider:chat", msg = { interface = { [string.sub(command, 5)] = value } } } }
	elseif command == "show-app" then
		return state, { { to = "app-go#go", msg = { app = value } } }
	elseif command == "open-saved" then
		return state, open_saved(state, value)
	elseif command == "save-ui" or command == "use-version" then
		local ask = if command == "save-ui" then { save_as = value } else { use = value }
		return state, if shown then { { to = `ui-bookmark#versions-{shown.n}`, msg = ask } } else nil
	end
	local number, id, choice = string.match(value, "^(%d+):(%S+)%s*(.*)$")
	if not number or not id then
		return state, nil
	end
	if command == "show-chat" then
		return state, open(state, { window = tonumber(number), chat = id }, false)
	elseif command == "delete-chat" then
		return forget(state, id, tonumber(number))
	elseif command == "add-favorite" or command == "remove-favorite" then
		return state, { { to = "provider:chat", msg = { favorite = id, on = command == "add-favorite" } } }
	elseif command == "move-chat" and choice and choice ~= "" then
		return state, { { to = "provider:chat", msg = { move = id, folder = if choice == "none" then false else choice } } }
	elseif command == "set-model" or command == "set-effort" then
		return state, { { to = "provider:chat", msg = { chat = id, setting = string.sub(command, 5), value = choice } } }
	end
	return state, nil
end

-- Tells the provider which chats this window shows to a user who is there to see
-- them, and which it has open, seen or not, when any is another now.
local function viewing(state: State, sends: { any })
	local chat = current(state)
	local behind: string | boolean = if chat then chat.chat else false
	local visible = state.active and not state.history and not state.app
	local seen = if visible then behind else false
	local told, all = layouts.told(state, visible, behind)
	if seen == state.viewing and behind == state.behind and all == (state.nearby or "") then
		return
	end
	state.viewing, state.behind, state.nearby = seen, behind, all
	table.insert(sends, { to = "provider:chat", msg = told })
	if not chat or not state.progress or state.progress.window ~= `window-{chat.window}` then state.progress = nil end
	table.insert(sends, { to = "provider:boards", msg = { progress = if not state.active then "hide" else { show = if seen and chat then `window-{chat.window}` else "" } } })
end

-- Closes Earlier Chats, or the Apps page, for what was behind.
local function leave(state: State): { any }?
	local back = close_history(state)
	local chat = current(state)
	-- Its agent was left asleep, if the app reopened on the list.
	return if chat then { loading(state, chat.chat, true) } else back
end

local SHELL = { fresh = fresh, open = open, home = ROOM, chat = CHAT, list = LIST, sidebar = SIDEBAR, panel = PANEL, give_back = give_back, saved = open_saved, history = open_history, close = close_history, leave = leave }
local loaded_mods: { string }? = nil
local OVER_CHATS = { "alone", "export-debug", "hide-window", "open-copy", "send-copy", "show-tools", "show-window" }
local function step(state: State, msg: any): (State?, { any }?)
	if not layouts.own(msg) then state.refused = nil end
	state.app = if table.find(OVER_CHATS, msg) then nil else state.app
	if msg == "new" then
		local had_copy = state.copy ~= nil
		fresh(state)
		local sends = close_history(state) or {}
		if had_copy then
			table.insert(sends, { to = "provider:chat", msg = { show_copy = "" } })
		end
		return state, sends
	elseif msg == "home" then
		return state, go_home(state)
	elseif pages.hears(state, msg) then
		return state, pages.hear(state, msg, SHELL)
	elseif msg == "history" then
		return state, if state.history then leave(state) else open_history(state)
	elseif msg == "find" then
		if state.app then
			-- An app is guarded, so it is told by a topic, one only the shell may use.
			state.finds = (state.finds or 0) + 1
			return state, { { to = "topic:shell/find", msg = { app = state.app, n = state.finds } } }
		end
		return state, if state.history then { { to = "chat-history#list", msg = "find" } } else nil
	elseif msg == "learn-myself" then
		return state, { { to = "learn-chats#learn", msg = "open" } }
	elseif msg == "learn" or msg == "learn-pause" or msg == "learn-stop" then
		return state, { { to = "learn-year#learn", msg = msg } }
	elseif msg == "settings" then
		return state, { { to = "app:window", msg = { open = "settings-chats" } } }
	elseif msg == "begun" then
		return state, workflows.begun(state)
	elseif msg == "workflows" or msg == "save-workflow" or (type(msg) == "table" and (msg.workflow_run or msg.workflow_close)) then
		return state, workflows.hear(state, msg, current(state), SHELL)
	elseif msg == "room" or msg == "welcome" or msg == "welcome-compact" then
		state.roomy = true
		return state, { { to = "app:grow", msg = if msg == "room" then CHAT elseif msg == "welcome" then WELCOME else SHELF } }
	elseif msg == "usual-navigation" then
		simple_navigation { state = state, toggle = true }
	elseif msg == "mute-popups" then
		return state, popups.toggle_mute(state)
	elseif msg == "alone" then
		state.alone = not state.alone
	elseif msg == "show-chats" then
		return state, if state.history then { { to = "chat-history#list", msg = msg } } else open_history(state)
	elseif msg == "hide-window" or msg == "show-window" then
		state.alone, state.history = msg == "hide-window", false
	elseif msg == "show-accounts" then
		return state, { { to = "app:window", msg = { open = "settings-connections" } } }
	elseif msg == "tools-open" then
		state.tools = true
	elseif msg == "tools-closed" then
		state.tools = false
		return state, give_back(state)
	elseif msg == "show-tools" then
		state.history = false
		-- Those have no message box to show them over.
		if state.home or state.copy or state.example then
			return state, { { to = "app:window", msg = { open = "settings/connections" } } }
		end
		state.tools = state.current or state.last + 1
		return state, { { to = "app:grow", msg = { width = 680, height = 520 } }, { to = "provider:mcp", msg = { look = true } } }
	elseif msg == "make-room" then
		state.roomy = true
		-- The view knows how much what packages show takes.
		state.room = (state.room or 0) + 1
		return state, nil
	elseif msg == "open-copy" then
		return state, { { to = "open-copy#open", msg = "pick" } }
	elseif msg == "report-issue" then
		state.roomy, state.reports = true, (state.reports or 0) + 1
		return state, { { to = "app:grow", msg = CHAT }, { to = "topic:simple/report-issue", msg = { n = state.reports } } }
	elseif msg == "export-debug" or msg == "send-copy" then
		local shown = current(state)
		if shown then
			state.history = false
			return state, { { to = if msg == "send-copy" then `chat-share#share-{shown.n}` else `chat-export#export-{shown.n}`, msg = "open" } }
		end
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif msg.branch ~= nil or msg.branch_start or msg.branch_snapshot or msg.branch_loaded or (type(msg.reply) == "table" and msg.reply.simple_branch) then
		return state, branches.hear(state, msg, open)
	elseif msg.activity ~= nil then
		if type(msg.activity) == "string" and loaded_mods and not table.find(loaded_mods, msg.activity) then return nil, nil end
		state.app, state.from = msg.activity or nil, msg.from
		if state.app then
			state.seen[state.app], state.history = true, false
			return state, { { to = "app:grow", msg = CHAT }, { to = "app-chat#app-chat", msg = "rekey" } }
		end
	elseif msg.keep or msg.drop then
		if msg.drop == state.app then state.app = nil end
		return state, { { to = "provider:chat", msg = { keep_app = msg.keep, drop_app = msg.drop } } }
	elseif msg.listed ~= nil then
		state.listed, state.place = msg.listed, msg.picked
	elseif msg.panel_chat ~= nil then
		return state, { { to = "topic:shell/panel-chat", msg = msg.panel_chat } }
	elseif msg.app_chat then
		state.app = nil
		return state, open(state, msg.app_chat, true)
	elseif type(msg.ask) == "table" then
		-- What Earlier Chats asks the provider: only the shell may.
		return state, { { to = "provider:chat", msg = msg.ask } }
	elseif msg.ask then
		-- A question about an account, from the `accounts` provider, with what
		-- a change would send.
		state.roomy = true
		return state, { { to = "simple-accounts#accounts", msg = msg } }
	elseif type(msg.reply) == "string" and string.match(msg.reply, "^history:") then
		-- One that comes after the list closed is for nobody.
		return state, if state.history then { { to = "chat-history#list", msg = msg } } else nil
	elseif msg.forget_all or type(msg.reply) == "string" and string.match(msg.reply, "^forgot:") then
		local function one(id: string, window: number?): { any }
			return (select(2, forget(state, id, window)))
		end
		return state, if msg.forget_all then many.start(msg.forget_all, one) else many.heard(msg, one, if state.history then "chat-history#list" else nil)
	elseif msg.reply == "home:recent" then
		return state, if state.home and not state.history and not state.app then { { to = "simple-home#home", msg = msg } } else nil
	elseif msg.reply == "favorites" then
		state.favorites = if msg.ok then msg.rows or {} else state.favorites
		return state, nil
	elseif type(msg.reply) == "string" and string.match(msg.reply, "^open%-link:") then
		return state, navigating.loaded(state, msg, open)
	elseif type(msg.reply) == "string" and string.match(msg.reply, "^open%-past:") then
		-- One for a chat the user has left since says nothing of this one.
		if state.loading and msg.reply == `open-past:{state.loading}` then
			state.loading = nil
			state.refused = if msg.ok then nil else msg.error
		end
		return state, nil
	elseif msg.stale_favorites then
		return state, { { to = "provider:chat", msg = { history = "favorites", limit = FAVORITES, id = "favorites" } } }
	elseif msg.msg == "new-folder" then
		return state, { { to = "provider:chat", msg = { new_folder = msg.value or "" } } }
	elseif msg.msg == "add-mcp" then
		local value = msg.value or ""
		local add = if string.match(value, "^https://") then { url = value } else value
		return state, { { to = "provider:mcp", msg = { add = add, id = "agent-add" } } }
	elseif msg.reply == "agent-add" then
		-- The agent heard `Done.` as it asked: the user sees why it failed.
		state.refused = if msg.ok then nil else `The MCP server was not added: {msg.error or "that did not work."}`
	elseif msg.placed then
		state.placed = msg.placed
		for chat, had in state.blank or {} do
			local now: any = if msg.placed[chat] then msg.placed[chat].tabs else {}
			for tab in now do
				-- A new one takes the empty one's place, for good.
				now = if had[tab] then now else nil
			end
			(state.blank :: any)[chat] = now
		end
	elseif layouts.hears(msg) then
		return state, layouts.hear(state, msg, open)
	elseif msg.place then
		return state, { { to = PLACES, msg = msg } }
	elseif msg.msg == "place-window" or msg.msg == "place-beside" then
		return state, { { to = PLACES, msg = { place = msg.value, at = string.sub(msg.msg, 7), quiet = true } } }
	elseif type(msg.msg) == "string" and string.match(msg.msg, "^%l+%-%l+$") then
		return run(state, msg.msg, msg.value or "")
	elseif msg.open_ui then
		return state, open_saved(state, msg.open_ui, msg.from)
	elseif msg.start_with or msg.save_home or msg.home_snapshot or msg.action == "save_ui" or msg.action == "delete_ui" then
		return state, home_requests { state = state, msg = msg } :: any
	elseif trees.hears(msg) then
		return state, trees.hear(state, msg, { fresh = fresh, size = CHAT })
	elseif msg.seed ~= nil then
		-- A chat already begun keeps its own window: this is for a new one.
		fresh(state)
		state.seed = msg.seed or nil
		return state, close_history(state)
	elseif msg.went_back ~= nil then
		state.back = msg.went_back and state.current and { title = msg.went_back.title, version = msg.went_back.version, replaced = msg.went_back.replaced, mended = msg.went_back.mended, n = state.current } :: any or nil
	elseif msg.topic == "app/broken" then
		state.broken = if #msg.value > 0 then msg.value else nil
	elseif msg.undo then
		return state, { { to = `ui-bookmark#versions-{state.current or 0}`, msg = { use = msg.undo, undo = true } } }
	elseif msg.seeded then
		-- What was ticked in the saved UI goes on in the chat's own window.
		return state, { { to = "app:window-restore", msg = { mod = msg.seeded, id = "shown", state = msg.state } } }
	elseif msg.ideas then
		state.ideas = msg.ideas
	elseif msg.topic == "simple/open" then
		return state, navigating.hear(state, msg.value, { fresh = fresh, size = CHAT, tree = trees.ask, home = go_home, history = open_history, open = open })
	elseif msg.topic == "simple/go" or msg.go then -- components/app-go checks it; a window's ask is kept, so cleared
		return state, { { to = "app-go#go", msg = msg.go or msg.value }, msg.value and { to = "topic:simple/go", msg = false } or nil }
	elseif msg.topic == "work/ask" then
		return state, work.hear(state, msg.value, { open = open, fresh = fresh, size = CHAT })
	elseif msg.topic == "app/start-chat" then
		-- As Home does: never with what is drafted for a new chat.
		state.home = true
		return step(state, { start_from = msg.value.text })
	elseif msg.topic == "app/show" then
		return state, shows.show(state, msg.value, SHELL)
	elseif msg.shown_note then
		return state, shows.heard(state, msg.shown_note, SHELL)
	elseif msg.topic == "app/suggested" or msg.topic == "app/keep-chat" or msg.topic == "app/keepers" or msg.topic == "app/poke-chat" or msg.action == "poke" then
		return state, chat_asks.step(state, msg, close_history)
	elseif msg.sidebar ~= nil then
		state.sidebar = msg.sidebar == true
		if state.sidebar then
			state.roomy = true
			return state, { { to = "app:grow", msg = { width = CHAT.width + SIDEBAR, height = CHAT.height } } }
		end
	elseif msg.blank then
		local blank = state.blank or {}
		blank[msg.blank.chat] = if msg.blank.open then (state.placed[msg.blank.chat] or {} :: any).tabs or {} else nil
		state.blank = blank
	elseif msg.panel ~= nil then
		state.panel = msg.panel == true
		if state.panel then
			state.roomy = true
			return state, { { to = "app:grow", msg = { width = msg.width or CHAT.width + PANEL, height = CHAT.height } } }
		end
	elseif msg.subagents then
		shows.yield(state)
		state.agents = { n = (if state.agents then state.agents.n else 0) + 1, chat = msg.subagents, pick = msg.pick, job = msg.job }
		local shown = current(state)
		local sends: { any } = {}
		-- A chat beside an app has no panel of its own: it shows as itself.
		if state.app or not shown or shown.chat ~= msg.subagents then
			state.app = nil
			sends = open(state, { chat = msg.subagents, window = msg.window }, false)
		end
		state.panel, state.roomy = true, true
		table.insert(sends, { to = "app:grow", msg = { width = (if state.sidebar then SIDEBAR else 0) + CHAT.width + PANEL, height = CHAT.height } })
		return state, sends
	elseif msg.example then
		return state, open_shared(state, "example", msg.example)
	elseif msg.start_from then
		seats.begin(state, msg, fresh)
		return state, nil
	elseif msg.msg == "resized" then
		state.panel_width = msg.sizes[2]
	elseif msg.msg == "sidebar_resized" then
		state.sidebar_width = msg.sizes[1]
	elseif msg.opened or msg.copy then
		return state, open_shared(state, "copy", msg.opened or msg.copy)
	elseif msg.delete_copy then
		if state.copy == msg.delete_copy then
			state.copy = nil
		end
		return state, { { to = "provider:chat", msg = { delete_copy = msg.delete_copy } } }
	elseif msg.open then
		-- A click wakes its agent; a package or an agent only shows the chat.
		-- One carried on from another app has no window here: 0 is nobody's.
		local number = msg.open.window or look.window_number(msg.open.cwd) or 0
		return state, open(state, { window = number, chat = msg.open.chat, title = msg.open.title }, true)
	elseif msg.tight then
		-- Its window asks for room again.
		local chat = current(state)
		if chat then
			chat.room = (chat.room or 0) + 1
		end
		return state, nil
	elseif type(msg.deleted_chats) == "table" then
		return state, navigating.deleted(state, msg.deleted_chats)
	elseif msg.action == "keep_chat" then
		-- What a plugin asked to keep was deleted while it was off.
		return state, if msg.gone then { { to = "topic:shell/closed-chat", msg = msg.chat } } else nil
	elseif msg.action == "favorite" or msg.action == "close" or msg.action == "start" then
		state.refused = if msg.ok then nil else msg.error
		return state, if msg.ok and msg.action == "start" then open(state, { window = 0, chat = msg.chat, title = msg.reply }, false) else nil
	elseif msg.started then
		local number = look.window_number(msg.cwd)
		local sends: { any } = revoke({ { to = "app:grow", msg = CHAT } }, number, false)
		state.roomy = true
		if number then
			if work.started(state, msg.started, msg.chat, number, msg.prompt or "") then table.insert(sends, work.told(state) :: any) end
			local name = `window-{number}`
			if state.opened then
				table.insert(sends, { to = "app:window-state", msg = { mod = state.opened, id = "shown", reply = { seeded = name } } })
			elseif msg.state then
				table.insert(sends, { to = "app:window-restore", msg = { mod = name, id = "shown", state = msg.state } })
			end
		end
		-- The news are told once their chat started, not before.
		if seats.started(state, msg.started) then table.insert(sends, { to = "app:update", msg = "seen" }) end
		fresh(state)
		state.current = msg.started
		-- One at work in a worktree writes no window: 0 is nobody's.
		table.insert(state.chats, 1, { n = msg.started, window = number or 0, chat = msg.chat, title = look.first_line(msg.prompt or "") })
		return state, sends
	elseif msg.msg == "link" then
		if string.match(msg.url or "", "^https?://") then
			return state, { { to = "app:open", msg = msg.url } }
		end
	elseif msg.carry_on then -- From `provider:past`, for the chat picked in `chats-window` or the app Agents.
		state.app = nil
		return state, { { to = "provider:chat", msg = { start = msg.carry_on.app, load = msg.carry_on.session, cwd = msg.carry_on.cwd, id = msg.carry_on.title } } }
	elseif msg.forget then
		return forget(state, msg.forget, msg.window or look.window_number(msg.cwd))
	end
	return nil, nil
end

local OFFERS: any = simple_commands { data = true }

return mod<<State>> {
	-- It may start agents (providers/chat), and the windows they write may
	-- not: those can't message it or its chat.
	guarded = true,

	agents = { view = "ask", commands = OFFERS.commands, tools = popups.tools, plugins = true, tells = tells, question = question },

	window = { titlebar = "hidden", traffic_lights = { x = 14, y = 14 }, size = { width = LAUNCHER.width, height = LAUNCHER.height }, min_size = { width = 640, height = LAUNCHER.height }, remember = "first", stay_open = true },

	about = {
		version = "0.1",
		description = "A small chat whose agent builds the window you need.",
		website = "https://github.com/moonframehq/moonframe",
		copyright = "MIT licensed",
	},

	menus = OFFERS.menus,

	init = function(previous: any, _: any, restored: boolean)
		local state = previous or {}
		state.last = state.last or 0
		if restored and not state.reopens then
			-- Left by a version that opened each launch on a new chat, in the
			-- launcher: no size was kept, so it does once more.
			state.current = nil
			seats.skip(state)
			state.history = false
			state.roomy = false
		end
		state.reopens = true
		state.refused = nil
		if restored then state.branch = nil; popups.restore(state) end
		state.chats = state.chats or {}
		for _, chat in state.chats do
			chat.window = chat.window or chat.n
		end
		state.history = state.history == true
		state.start = state.start or "last"
		-- The files that come back start the shell over: not only a launch does.
		state.back, state.broken = if restored then nil else state.back, nil -- what broke is told again
		if restored and state.start ~= "last" then
			fresh(state)
			seats.skip(state)
			state.history = false
			state.home = state.start ~= "new"
		end
		if restored then state.note, state.launches = nil, (state.launches or 0) + 1 end
		state.place, state.palette, state.workflow = pages.kept(state), nil, nil
		trails.clear()
		state.placed = state.placed or {}
		state.seen = state.seen or {}
		state.usual = state.usual or {}
		state.favorites = state.favorites or {}
		-- A question not yet in its chat is dropped; one that waits there keeps its note.
		if state.begin then seats.leave(state); state.begin, state.aside = nil, nil end
		state.loading, state.opening = nil, nil
		state.active = true
		state.viewing, state.behind = nil, nil
		state.alone = state.alone == true
		state.sidebar = state.sidebar ~= false
		state.heard = state.heard or 0
		state.roomy = state.roomy == true or state.home == true
		-- The panel opens closed.
		state.tools = false
		local sends: { any } = { navigating.told(state), work.told(state) }
		if restored and state.home then table.insert(sends, { to = "app:grow", msg = ROOM }) end
		local left = restored and current(state)
		-- One behind Earlier Chats isn't seen, so its agent waits.
		if left and not state.history then
			table.insert(sends, loading(state, left.chat, true))
		end
		if state.copy then
			table.insert(sends, { to = "provider:chat", msg = { show_copy = state.copy } })
		end
		if state.example then
			table.insert(sends, { to = "provider:chat", msg = { show_example = state.example } })
		end
		state.stages = state.stages or {}
		state.progress, state.questions, state.progress_front = nil, {}, false
		viewing(state, sends)
		return state, sends
	end,

	subscribe = { "app/window", "simple/arranged", "simple/open", "simple/go", "simple/stage", "app/suggested", "app/show", "app/start-chat", "app/keep-chat", "app/keepers", "app/poke-chat", "app/broken", "work/ask", "app/stop", "app/go" },

	-- While no text field has the keyboard: a chat's window may have a ⌘F of
	-- its own.
	keys = { ["secondary-f"] = "find" },

	update = function(state, msg)
		local out: { any } = {}
		if type(msg) == "table" then
			-- Showing a page leaves navigation unchanged. Don't broadcast the chat list again.
			if msg.topic == "simple/stage" then
				stages.hear(state.stages, msg.value)
				return state
			end
			if msg.progress_snapshot then state.progress = msg.progress_snapshot; return state end
			if msg.progress_questions then state.questions = msg.progress_questions; return state end
			if msg.progress_front ~= nil then state.progress_front = msg.progress_front; return state end
			if msg.welcome_keep then state.welcome = msg.welcome_keep; return state end
			local mine, sends = popups.hear(state, msg)
			if mine then return state, sends end
			if trails.stopped(state, msg) then return state end
		end
		if type(msg) == "table" and msg.topic == "app/window" then
			-- Told of every resize too, which may leave no room for the others.
			local active = msg.value.active ~= false and not msg.value.hidden
			out = layouts.sized(state, msg.value) or out
			if active ~= state.active then
				state.active, state.viewing = active, nil
			end
		else
			local went, sends = trails.hear(state, msg, SHELL)
			if not went then sends = select(2, palette.hear(state, msg, { step = step, back = give_back, history = open_history, room = CHAT })) end
			shows.tidy(state)
			layouts.follow(state)
			trails.follow(state, msg)
			out = sends or {}
			table.insert(out, (navigating.told(state)))
		end
		viewing(state, out)
		-- Those are beside the navigation, which only the view knows the width of.
		for _, send in out do
			if send.to == "app:grow" and type(send.msg) == "table" then state.barred, send.to, send.msg = true, "room-check#room", { room = send.msg } end
		end
		return state, out
	end,

	view = function(state, app)
		loaded_mods = app.mods
		local n = state.current or state.last + 1
		local chat = current(state)
		local home = state.home and not state.history
		local service = app.chat
		local saved = home and not state.plain and entry(service and service.saved, state.start)
		local custom = if saved and table.find(app.mods, saved.id) then saved else nil
		local copy = entry(service and service.copies, state.copy)
		local example = if state.example then entry((look.examples(service, app) or {}).list, state.example) else nil
		-- A new chat may start from a saved UI, beside it or to copy, unless
		-- that was deleted since.
		local empty = not chat and not copy and not example and not state.home
		local opened: any = if empty then entry(service and service.saved, state.opened) else nil
		if opened and not table.find(app.mods, opened.id) then
			opened = nil
		end
		local seed: any = opened or (if empty then entry(service and service.saved, state.seed) else nil)
		local written = chat ~= nil and table.find(app.mods, `window-{chat.window}`) ~= nil
		local live = chat and record(app, chat.chat)
		-- What someone sent, an example or a chat elsewhere runs as a mod of its own, or of the app's.
		local received = if copy and copy.window then `received:{copy.id}` elseif example then example.mod or `received:example-{example.id}` elseif live and live.host then live.host.mod else nil
		local window_mod = if received and table.find(app.mods, received) then received elseif written and chat then `window-{chat.window}` elseif opened then opened.id else nil
		local shown = if opened then kind_of(app, opened.id) else chat and window_of(app, chat.window)
		local raw_place = if example and example.mod then (kind_of(app, example.mod) or {}).props elseif received and window_mod then app.received and app.received[window_mod] else shown and shown.props
		local place = if type(raw_place) == "table" then raw_place else {}
		-- What of it is not in windows of its own (components/window-places).
		local placed = written and chat and state.placed[chat.chat]
		local out: { [string]: boolean } = if placed then placed.out else {}
		local panes: { any } = if placed then placed.panes else {}
		local main_view = opened ~= nil or (window_mod ~= nil and place.window ~= false and not out.main)
		-- A standalone copy has no chat to show instead of its window or tabs.
		local standalone = copy ~= nil and copy.messages ~= nil and #copy.messages == 0 and (copy.earlier or 0) == 0
		local tabs, primary_tabs = look.window_tabs(window_mod and place.tabs, out, standalone and not main_view)
		-- An agent may show only tabs, and no window of the chat's own.
		local staged = app.regions and app.regions.stage and stages.has(state.stages, app.regions.stage, chat and navigating.page_key(chat)) or false
		local there = staged or main_view or #panes > 0
		local hidden = there and state.alone and not standalone
		local beside = there and not hidden and not state.history
		-- Only packages add these; without one nothing of them shows.
		local regions: any = app.regions or {}
		local function filled(region: string): boolean
			return #(regions[region] or {}) > 0
		end
		local has_sidebar = not home and filled "sidebar"
		local agent_tabs = #tabs > 0
		local has_tabs = filled "right" or agent_tabs
		-- A chat's agent can be asked for one.
		local has_panel = not home and (has_tabs or chat ~= nil)
		local wanted = state.panel == true or (has_tabs and state.panel == nil)
		local has_status = filled "status" or filled "status-right"
		local apps: any = simple_apps { app = app, chats = all_chats(state, app), open = state.app }
		-- A launcher has no room for it; its button makes some.
		local launcher = empty and not opened and (app.window.height or CHAT.height) < 300
		local navigation: any = simple_navigation { app = app, state = state }
		local left_side = navigation.shown
		local framed = not launcher and (state.app ~= nil and apps.all[state.app] ~= nil or left_side.mod ~= nil or (left_side.id == "icons" and apps.any))
		local rail = if framed then left_side.width else 0
		local open = framed and state.app and apps.all[state.app] or nil
		local sidebar = has_sidebar and state.sidebar and not launcher
		local status = has_status and not launcher
		local line = status and { id = "status", height = STATUS, left = regions.status or {}, right = regions["status-right"] or {} }
		-- In a window too narrow for it too, its button makes room.
		local beside_panel = rail + (if sidebar then SIDEBAR else 0) + (if beside then BOTH_BESIDE_PANEL else BESIDE_PANEL)
		local panel = has_panel and wanted and not launcher and (app.window.width or CHAT.width) >= beside_panel + PANEL
		-- What packages show takes, once there is room.
		local around = rail + (if has_sidebar and state.sidebar then SIDEBAR else 0) + (if has_panel and wanted then PANEL else 0)
		local mac = app.window.platform == "macos" and not app.window.fullscreen
		local title = if chat then title_of(live, chat) elseif copy then copy.title elseif example then example.title elseif opened then opened.name else nil

		local versions = chat and written and versions_of(app, chat)
		local blank = chat ~= nil and state.blank ~= nil and state.blank[chat.chat] ~= nil
		local working = live and live.view and live.view.status == "working"
		local side = rail + (if sidebar then state.sidebar_width or SIDEBAR else 0)
		local taken = { width = side + (if panel then math.min(state.panel_width or PANEL, (app.window.width or CHAT.width) - side - 280) else 0), height = if status then STATUS else 0, wanted = around }
		local progress = if chat and state.progress and state.progress.board and state.progress.window == `window-{chat.window}` then { data = state.progress, questions = state.questions, chat = chat.chat, window = chat.window, agents = live and live.view and live.view.subagents, folded = panel and state.progress_front } else nil
		local layout: any = simple_layout { app = app, state = state, window = beside, alone = launcher or home or state.history or received ~= nil or copy ~= nil or opened ~= nil, taken = taken }
		local body = simple_body { app = app, apps = apps, layout = layout, standalone = standalone, primary_tabs = primary_tabs, progress = progress, custom = custom, state = state, n = n, chat = chat, copy = copy, example = example, seed = seed, linked = opened ~= nil, mod = window_mod, there = there, staged = staged, main = not chat or main_view, panes = panes, shown = beside, place = if staged then stages.place else place, launcher = launcher, blank = blank and panel, taken = taken, roomy = ROOM, size = CHAT }
		local lights = ui.row { width = if mac then 76 else 0, shrink = false }
		local swap = navigation.brought ~= nil and not launcher and icon_button { icon = "compass", size = "small", tooltip = if navigation.brought then "Use my usual navigation" else "Use the navigation this chat brings", active = navigation.brought, msg = "usual-navigation" }
		local toggle = has_sidebar and icon_button { icon = "panel-left", asks = false, size = "small", tooltip = if sidebar then "Hide the sidebar" else "Show the sidebar", msg = { sidebar = not sidebar } }
		local with_panel = math.max(beside_panel, rail + (if sidebar then SIDEBAR else 0) + CHAT.width) + PANEL
		local trail = trails.told(state, app, open or { title = title, icon = shown and shown.icon })
		-- Over the window and the panel alike.
		local bar = if open
			then app_bar { app = open, trail = trail, back = state.from, chats_button = left_side.id ~= "icons", lights = ui.row { align = "center", lights, swap }, accounts = app.accounts, chats = state.chats, live = app.chat and app.chat.chats, update = app.update }
			else simple_bar {
				app = app, trail = trail, back = state.opened and state.from,
				-- Without the frame, it is beside the sidebar.
				width = (app.window.width or CHAT.width) - (if framed then 0 else side),
				left = if framed or not sidebar then ui.row { align = "center", lights, toggle, swap } else swap,
				favorites = if empty and not state.history then state.favorites else nil,
				title = if custom then custom.name else title,
				home = home, custom = custom and custom.id,
				joined = (beside or panel) and not framed,
				hidden = hidden,
				places = { id = "places", chat = chat and chat.chat, mod = if shown and written and chat then `window-{chat.window}` else nil, title = shown and shown.title, place = place, taken = around, room = ROOM.width, width = app.window.width, hidden = state.history },
				star = if live and not state.history then { id = live.id, on = live.favorite == true } else nil,
				chat = if chat then { n = chat.n, id = chat.chat, title = title_of(live, chat), duplicate = chat.window > 0 and live ~= nil and not live.host, mod = if written then `window-{chat.window}` else nil, kept = (apps.all[`window-{chat.window}`] or {}).kept } else nil,
				listed = state.history, apps = pages.shown(state),
				versions = if chat and versions then { version = versions, busy = working == true, icon = shown and shown.icon } else nil,
				topics = state.chats,
				layout = layout, muted = if chat and not state.mute_popups and popups.muted(state, `window-{chat.window}`) then `window-{chat.window}` else nil,
				panel = if has_panel then { open = panel, width = with_panel - rail, lit = agent_tabs } else nil,
			}
		local main = ui.column {
			grow = true,
			gap = "none",
			state.refused and ui.row { class = "simple-refused", shrink = false, justify = "center", ui.text { state.refused, size = "small", tone = "warning", wrap = true } },
			body,
			layout.ask and history_watch(layout.ask),
			state.adding and new_worktree { id = `new-worktree-{state.adding.n}`, repo = state.adding.repo, projects = app.projects },
			simple_helpers {
				service = service, chats = state.chats, broken = state.broken, shown = not state.history and chat and chat.chat or nil, hidden = app.window.hidden,
				fresh = not chat and not state.history and not home, begin = state.begin ~= nil, tight = (app.window.width or ROOM.width) - taken.width <= CHAT.width, beside = navigation.usual_width,
				keeper = if chat and versions then { id = `keep-{chat.window}-{versions.current}-{if working then "on" else "off"}`, chat = chat.chat, mod = `window-{chat.window}`, version = versions.current } else nil,
				-- Until the window is another again: there is nothing to undo then.
				back = if state.back and state.back.n == state.current and versions and versions.current == state.back.version and not state.history then state.back else nil,
				asked = if state.room then { id = `asked-{state.room}`, width = ROOM.width + around, height = ROOM.height + (if has_status then STATUS else 0) } else nil,
				-- As a chat's first tab shows; its window asks for more itself.
				tabs = if window_mod and agent_tabs and wanted and not there then { id = `room-{if copy then `copy-{copy.id}` elseif example then `example-{example.id}` else n}-{(chat and chat.room) or 0}`, width = with_panel, height = CHAT.height } else nil,
			},
			not framed and line and status_line(line),
		}
		local agents = if chat and (progress or (live and live.view and live.view.subagents)) then (if state.agents and state.agents.chat == chat.chat then state.agents else { n = 0 }) else nil
		local chats = simple_panes { framed = framed, bar = bar, main = main, lights = lights, toggle = toggle, sidebar = sidebar, panel = panel, sizes = { sidebar = SIDEBAR, panel = PANEL }, panel_width = state.panel_width, sidebar_width = state.sidebar_width, kinds = app.kinds, plugins = regions.right, chat = chat and chat.chat, blank = blank, mod = window_mod, listed = tabs, views = placed and placed.views or nil, progress = progress, agents = agents, front = state.front and state.front.at == state.current and state.front or nil }
		return simple_frame {
			framed = framed,
			popups = popups.view(state, if chat and not open and not state.history then `window-{chat.window}` else nil, app.window.height, function() return look.named(state, app) end),
			bar = bar,
			chats = chats,
			apps = apps,
			navigation = left_side, current = chat and chat.chat, heard = state.heard,
			open = open,
			state = state,
			status = line,
			palette = state.palette and simple_palette { id = "palette", app = palette_told { app = app }, apps = apps, used = state.picks, mute_popups = state.mute_popups, current = chat and not state.history and not open and chat.chat or nil, launcher = empty and not state.history and not state.roomy },
			window = app.window, saved = app.chat and app.chat.saved, mods = app.mods, ready = app.chat ~= nil,
		}
	end,
}
