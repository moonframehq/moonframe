-- Simple's built-in Home. The provider publishes live chats and a revision
-- for the archive. Ask for just the first page while this view is on screen.
local chat_picks: any = use "chat-picks" {}
local example_field = use "example-field"
local history_watch = use "history-watch"
local progress_question = use "progress-question"
local start_picker = use "start-picker"

type Props = { questions: any?, start: string, width: number?, chats: { any }?, extras: boolean? }
type State = { choosing: boolean, recent: { any }?, problem: string? }

local RECENT = 5

local function row(chat: any, icon: string, detail: string?, active: boolean?, extra: Element?): Element
	return ui.row {
		class = "home-row",
		align = "center",
		msg = { open = { chat = chat.chat, cwd = chat.cwd, title = chat.title } },
		ui.icon { name = icon :: any, size = "small", tone = if active then "accent" else "muted" },
		ui.text { chat.title or "New chat", truncate = true, weight = if active then "medium" else nil },
		ui.spacer(),
		-- A long title gives way, never these.
		detail and ui.row { shrink = false, ui.text { detail, size = "small", tone = "muted" } },
		extra,
	}
end

-- How many sub-agents a chat at work has running, and how long its turn has
-- run. The provider counts the seconds, for every chat at once.
local function progress(agents: number, time: string?): Element
	return ui.row {
		shrink = false,
		align = "center",
		gap = "small",
		agents > 0 and ui.row {
			class = "home-agents",
			align = "center",
			tooltip = if agents == 1 then "1 sub-agent running" else `{agents} sub-agents running`,
			ui.text { tostring(agents), size = "small", tone = "muted" },
			ui.icon { name = "bot", size = "small", tone = "muted" },
		},
		-- One width, so nothing moves as it counts.
		ui.row { width = 56, justify = "end", time and ui.text { time, class = "home-time", size = "small", tone = "muted" } },
	}
end

-- A chat at work, drawn again only when what it says changes: Home hears of
-- each word any chat streams, and a row's time moves once a second.
local function at_work(item: any, agent: string?, view: any): Element
	local agents = view.running_subagents or 0
	local time = view.working_for
	return ui.memo(`work-{item.chat}`, { item.title, item.cwd, agent, agents, time }, function()
		return row(item, "circle-dot", agent, true, progress(agents, time))
	end)
end

local function link(icon: string, title: string, msg: any): Element
	return ui.row {
		class = "home-row",
		align = "center",
		msg = msg,
		ui.icon { name = icon :: any, size = "small", tone = "muted" },
		ui.text { title, truncate = true },
		ui.spacer(),
		ui.icon { name = "chevron-right", size = "small", tone = "muted" },
	}
end

local function activity(service: any, state: State, chats: { any }?, questions: any): Element
	local working: { any }, waiting: { any }, recent: { any } = {}, {}, {}
	local helpers: { Element } = {}
	for _, q in questions or {} do table.insert(helpers, progress_question { question = q }) end
	local live: { [string]: boolean } = {}
	-- One goes by how it began until its session has a title.
	local began: { [string]: string } = {}
	for _, chat in chats or {} do
		began[chat.chat] = chat.title
	end
	for _, chat in service.chats or {} do
		if chat.owner ~= "shell" or chat.status ~= "live" or not string.match(chat.cwd or "", "window%-%d+$") then
			continue
		end
		local view = chat.view or {}
		if not chat.waiting and view.status ~= "working" then
			continue
		end
		live[chat.id] = true
		local item = { chat = chat.id, title = view.title or began[chat.id], cwd = chat.cwd }
		if chat.waiting then
			table.insert(waiting, row(item, "circle-help", "Needs a reply", true))
		else
			table.insert(working, at_work(item, chat.agent and chat_picks.agent_label(chat.agent), view))
		end
	end
	for _, chat in state.recent or {} do
		if not live[chat.chat] then
			table.insert(recent, row(chat, if chat.unread then "mail" else "message-square", chat.time, chat.unread))
		end
	end
	local unread = service.history and service.history.unread or 0
	return ui.column {
		grow = true,
		style = { gap = 22 },
		if #waiting > 0
			then ui.column { gap = "none", ui.text { "Waiting for you", weight = "semibold" }, table.unpack(waiting) }
			elseif #helpers > 0 and unread == 0 then nil
			else ui.column {
				class = "home-summary",
				align = "center",
				gap = "small",
				msg = if unread > 0 then "show-chats" else nil,
				ui.icon { name = if unread > 0 then "mail" else "circle-check", size = "large", tone = "accent" },
				ui.text { if unread > 0 then `{unread} unread {if unread == 1 then "chat" else "chats"}` else "All caught up", weight = "semibold" },
				ui.text { if unread > 0 then "Open earlier chats" else "Chats that need a reply will appear here.", tone = "muted", size = "small", wrap = true },
			},
		#helpers > 0 and ui.column { gap = "small", ui.text { "Questions from helpers", weight = "semibold" }, table.unpack(helpers) },
		#working > 0 and ui.column { gap = "none", ui.text { "Working now", weight = "semibold" }, table.unpack(working) },
		ui.column {
			gap = "none",
			ui.row {
				align = "center",
				ui.text { "Recent chats", weight = "semibold" },
				ui.spacer(),
				ui.button { "All chats", variant = "ghost", small = true, msg = "show-chats" },
			},
			state.problem and ui.text { state.problem, tone = "warning", wrap = true },
			#recent == 0 and not state.problem and ui.text { "Your recent conversations will appear here.", tone = "muted", size = "small", wrap = true },
			table.unpack(recent),
		},
	}
end

return component {
	title = "Simple Home",
	category = "Simple",
	icon = "house",
	description = "What packages add, chat activity, a way to build a custom home, and what to show at launch.",
	when = "Simple's shell shows it on Home unless a saved UI takes its place.",
	props = {
		["questions"] = "waiting progress decisions",
		["start"] = "the launch choice, as in start-picker",
		["width"] = "space available for the dashboard",
		["chats"] = "the shell's own list, for how each chat began",
		["extras"] = "packages have mods in the region `home`, which show over the rest",
	},
	styles = {
		[".home-page"] = { padding = { 32, 24 }, gap = 28 },
		[".home-summary"] = { padding = { 28, 14 }, radius = 14, border = "all", border_color = "border" },
		[".home-row"] = { padding = { 10, 6 }, gap = 10, radius = 7 },
		[".home-row:hover"] = { background = "list-hover" },
		[".home-agents"] = { padding = { 1, 7 }, gap = 4, radius = 999, background = "secondary" },
		[".home-time"] = { font = "mono" },
		[".home-build"] = { padding = 16, gap = 10, radius = 14, background = "secondary/55" },
	},
	example = { start = "home" },

	init = function(_: any): State
		return { choosing = false }
	end,

	update = function(state: State, msg: any)
		if msg == "choose" or msg == "close" then
			state.choosing = msg == "choose" and not state.choosing
			return state
		end
		if type(msg) == "table" then
			if msg.reply == "home:recent" then
				-- Keep only what the rows show, never a copy of the replies.
				local recent = {}
				for _, chat in msg.rows or {} do
					table.insert(recent, { chat = chat.chat, cwd = chat.cwd, title = chat.title, unread = chat.unread, time = if chat.day == "Yesterday" then chat.day else chat.time })
				end
				state.recent = recent
				state.problem = if msg.ok then nil else msg.error
				return state
			elseif msg.starts then
				state.choosing = false
				msg = { start_with = msg.starts }
			elseif msg.start_from then
				msg = { start_from = `Build a custom home screen for Simple as a window that works on its own. {msg.start_from}` }
			end
		end
		return state, { { to = "parent", msg = msg } }
	end,

	build = function(props: Props, state: State, app: any)
		-- Not a prop: every chat would be copied for each word an agent writes.
		local service = (app and app.chat) or {}
		local revision = service.history and service.history.revision
		local wide = (props.width or 960) >= 740
		local options = ui.column {
			width = if wide then 246 else nil,
			shrink = false,
			style = { gap = 20 },
			ui.column {
				ui.text { "When Simple opens", weight = "semibold" },
				start_picker { open = state.choosing, start = props.start, saved = service.saved, width = 230 },
			},
			ui.column {
				class = "home-build",
				ui.row { align = "center", ui.icon { name = "sparkles", size = "small", tone = "accent" }, ui.text { "Build your home", weight = "semibold" } },
				ui.text { "Describe what you want here. In the new chat, click its title to save the result as your home.", size = "small", tone = "muted", wrap = true },
				example_field { id = "build", placeholder = "My tasks and calendar…" },
			},
			ui.column {
				gap = "none",
				link("bookmark", "Saved UIs", "show-saved"),
				link("blocks", "Apps", "apps"),
				link("settings", "Chat settings", "settings"),
			},
		}
		local chats = activity(service, state, props.chats, props.questions)
		local none = service.available ~= false and service.setup and service.setup.looked and #(service.agents or {}) == 0
		return ui.column {
			grow = true,
			scroll = true,
			align = "center",
			revision and history_watch { id = `recent-{revision % 97}`, msg = { ask = { history = "recent", limit = RECENT, id = "home:recent" } } },
			ui.column {
				class = "home-page",
				width = math.min(944, props.width or 944),
				shrink = false,
				ui.row {
					align = "center",
					ui.text { "Home", size = "title", weight = "semibold" },
					ui.spacer(),
					ui.button { "New chat", icon = "plus", variant = "primary", msg = "new" },
				},
				none and link("bot", "Set up an agent to start chatting", "new"),
				props.extras and ui.region "home",
				if wide then ui.row { align = "start", style = { gap = 44 }, chats, options } else ui.column { gap = "large", options, chats },
			},
		}
	end,
}
