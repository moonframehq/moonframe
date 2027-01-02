-- A whole conversation with a coding agent (Claude, Codex, OpenCode, pi, Gemini…) run
-- through Sheprd's sheprd-acp by the `chat` provider: the transcript with folded tool runs
-- and thoughts, handoffs between agents, what the agent is doing and for how long, its
-- sub-agents and shells (each stoppable), its permission questions and questions with
-- choices, the prompts queued behind the running turn (steered in, sent now or taken back),
-- Stop and Resume, the pull requests it worked on, pickers for the agent (switched
-- mid-conversation), mode, model, effort and more, auto-accept (all of them also before the
-- first prompt), what the agent suggests sending next, with Auto, and a composer that grows
-- with its lines, sends on Enter, recalls earlier prompts with Up, completes `/` commands,
-- runs `!` ones and takes pasted or dropped files.
--
-- It draws one chat of `app.chat` from the view the provider prepares, so it
-- parses nothing itself. The mod must be in providers/chat's `starters`.

type Props = {
	id: string?,
	asks: boolean?,
	chat: string?,
	agent: string?,
	remember_agent: boolean?,
	deciding: boolean?,
	cwd: string?,
	context: string?,
	brief: string?,
	recipes: boolean?,
	modes: { [string]: string }?, host_modes: { [string]: { [string]: string } }?,
	compact: boolean?,
	machines: boolean?,
	remote_brief: string?,
	room: any?,
	continued: boolean?,
	warm: boolean?,
	placeholder: string?,
	suggestions: { any }?,
	start: any,
	chip: { icon: string?, label: string, msg: any }?,
	pin: { id: string?, icon: string?, label: string, text: string?, by: string?, msg: any }?,
	suggested: any,
	card: { key: string, element: any }?,
	setup: { card: any, waits: string?, agent: string?, chat: string?, later: boolean? }?,
	empty: any,
	above: { any }?,
	tools: any,
	voice: any,
	no_agents: boolean?,
	title: string?,
	subtitle: string?,
	note: string?,
	icon: string?,
	started: any,
	link: any,
	to: string?,
	view: any,
	focus: boolean?,
}

type State = {
	chat: string?,
	-- The agent picked for a new chat.
	agent: string?,
	-- The other computer picked for it; none is this one.
	host: string?,
	-- What was picked for a new chat, by agent: `chat-controls`' `picks`.
	picks: { [string]: any }?,
	servers: any, -- the user's MCP servers picked for it, by `props.tools`
	draft: string,
	-- The draft holds words the user didn't type, so it runs no `!` command.
	borrowed: boolean?,
	files: { string },
	sent: { string },
	-- A prompt waiting for the chat `start` makes.
	waiting: { prompt: string, files: { string }, typed: boolean?, agent: string?, context: string?, has_context: boolean? }?,
	deliveries: { any }?,
	folds: { [string]: boolean },
	copied: string?, -- the message copied last, by key
	output: any,
	open: string,
	pick: number,
	seq: number,
	error: string?,
	-- A prompt was not sent, as there is no agent yet.
	unsent: boolean?,
	undecided: (boolean | string)?, -- what was sent before the provider knew the agent (see chat-held)
	connecting: boolean?, -- the user asked for `setup`'s card, with nothing sent
	-- The answer whose suggestions were sent or put away, with its chat.
	put_away: string?,
	-- The chat whose Auto was told a draft is being written here.
	held: string?,
	-- The last suggestion of a package heard, whose words are in the draft,
	-- and one that waits as the draft holds something else.
	heard: number?,
	from: string?,
	said: { string }?,
	offer: any,
	-- A pinned context chip dismissed locally (when `pin.msg` is not set).
	unpinned: string?,
	-- Long pastes still being saved, which what is sent waits for.
	saving: number?,
	bypass_known: boolean?, -- no first-time note any more: `chat-bypass`
}

-- About how tall a row of the conversation is, until it is drawn.
local ROW = 90
-- Prompts the composer recalls.
local HISTORY = 100

local chat_actions = use "chat-actions"
local chat_box = use "chat-box"
local chat_bypass: any = use "chat-bypass" {}
local chat_connect = use "chat-connect"
local chat_commands: any = use "chat-commands" {}
local chat_context: any = use "chat-context" {}
local chat_controls = use "chat-controls"
local chat_copy = use "chat-copy"
local chat_draft: any = use "chat-draft" {}
local chat_drops: any = use "chat-drops" {}
local chat_held: any = use "chat-held" {}
local chat_earlier: any = use "chat-earlier" {}
local chat_empty = use "chat-empty"
local chat_files = use "chat-files"
local chat_machine = use "chat-machine"
local chat_markdown = use "chat-markdown"
local chat_mark = use "chat-mark"
local chat_next = use "chat-next"
local chat_notice = use "chat-notice"
local chat_picks: any = use "chat-picks" {}
local agent_icon = chat_picks.agent_icon
local chat_prompt = use "chat-prompt"
local chat_tool_ask = use "chat-tool-ask"
local chat_pulls = use "chat-pulls"
local chat_rows: any = use "chat-rows" {}
local chat_shell = use "chat-shell"
local chat_status = use "chat-status"
local chat_suggested = use "chat-suggested"
local chat_waiting = use "chat-waiting"
local chat_decided = use "chat-decided"
local chat_warm = use "chat-warm"
local connect_card = use "connect-card"
local dropdown = use "dropdown"
local thinking = use "thinking"
local tool_group = use "tool-group"

-- The chat this instance draws, from the stand-in or `app.chat`.
local function find(props: Props, state: State, app: any): any
	if props.view then
		return props.view
	end
	local id = props.chat or state.chat
	local service = app and app.chat
	if id == nil or service == nil then
		return nil
	end
	for _, chat in service.chats or {} do
		if chat.id == id then
			return chat
		end
	end
	return nil
end

local function chat_id(props: Props, state: State): string?
	return props.chat or state.chat or (props.view and props.view.id)
end

-- A message for the chat provider (or, in a demo, the mod).
local function tell(props: Props, msg: any): any
	return { to = props.to or "provider:chat", msg = msg }
end

-- Tells the provider as a draft begins and ends, Auto on or not: another
-- view of the chat may turn it on.
local function hold(props: Props, state: State, sends: { any })
	local id = if chat_draft.composing(state) and not props.view then chat_id(props, state) else nil
	if state.held and state.held ~= id then
		table.insert(sends, tell(props, { auto_hold = false, chat = state.held }))
	end
	if id and state.held ~= id then
		table.insert(sends, tell(props, { auto_hold = true, chat = id }))
	end
	state.held = id
end

-- Auto in the chat drawn, nil while it is off.
local function auto_of(props: Props, state: State, service: any): any
	if props.view then
		return props.view.auto
	end
	local id = chat_id(props, state)
	return id and service and service.auto and service.auto[id] or nil
end

-- The id of the other computer a new chat starts on, and what
-- `app.chat.hosts` says of it.
local function host_of(props: Props, state: State): string?
	return if props.machines then state.host else nil
end

local function machine_of(props: Props, state: State, service: any): any
	local picked = host_of(props, state)
	for _, host in if picked and service then service.hosts or {} else {} do
		if host.id == picked then
			return host
		end
	end
	return nil
end

-- The agent a new chat starts; empty for the provider's default, or, on
-- another computer, for one that is there.
local function new_agent(props: Props, state: State): string
	local host = host_of(props, state)
	local destination = chat_picks.destination(props, host)
	return state.agent or (if host then destination and destination.agent else props.agent) or ""
end

-- What was picked for a new chat with it, to change.
local function picks_of(props: Props, state: State): any
	local all = state.picks or {}
	local agent = new_agent(props, state)
	all[agent] = all[agent] or {}
	state.picks = all
	return all[agent]
end

-- How a new chat starts, whichever agent it is.
local function start_of(props: Props, state: State): any
	local agent = new_agent(props, state)
	local picks = (state.picks or {})[agent] or {}
	local host = host_of(props, state)
	return {
		host = host,
		prefers = if host then props.agent else nil,
		modes = if host then chat_picks.modes(props, host) else nil,
		cwd = props.cwd,
		mode = picks.mode or chat_picks.modes(props, host)[agent],
		settings = picks.settings,
		auto_accept = picks.auto_accept,
	}
end

-- Names the chat to start ahead: another agent or setting picked is another,
-- and as the user begins to write it is asked for again.
local function chat_warm_id(props: Props, state: State): string
	local start = start_of(props, state)
	return `warm-{chat_picks.stamp(start.settings, new_agent(props, state), start.mode or "", tostring(start.auto_accept == true), tostring(state.draft ~= ""))}`
end

-- Setup for the local composer, scoped to the same chat or new draft.
local function setup_of(props: Props, state: State): any
	local setup = props.setup
	if not setup or setup.chat ~= chat_id(props, state) or host_of(props, state) then return nil end
	return if not setup.agent or setup.agent == new_agent(props, state) then setup else nil
end

-- Whether it is still being found which agent a new chat starts.
local function undecided(props: Props, state: State): boolean
	return props.deciding == true and new_agent(props, state) == "" and chat_id(props, state) == nil and host_of(props, state) == nil
end

-- Sends the draft: to the chat, or a new chat first. `typed` is what the
-- user wrote and sent, which alone may run as a `!` command.
local function send_prompt(props: Props, state: State, text: string, typed: boolean?): { any }
	if state.waiting and state.waiting.agent == "moltis" then return {} end
	local card = setup_of(props, state)
	state.unsent = card ~= nil and card.waits ~= nil
	if state.unsent then
		state.draft = text
		state.borrowed = not typed or nil
		return {}
	end
	local prompt = string.gsub(text, "%s+$", "")
	-- A pasted text still being saved goes with what is sent, so it waits.
	if state.saving or (prompt == "" and #state.files == 0) then
		return {}
	end
	if undecided(props, state) then
		return chat_held.hold(state, text, typed)
	end
	chat_held.gone(state)
	local sends: { any } = {}
	local files = state.files
	local active_pin = chat_context.active(props.pin, state.unpinned)
	local context = chat_context.merge(props.context, active_pin)
	local recalled = prompt ~= "" and (typed == true or string.sub(prompt, 1, 1) ~= "!")
	if recalled and state.sent[#state.sent] ~= prompt then
		table.insert(state.sent, prompt)
		if #state.sent > HISTORY then
			table.remove(state.sent, 1)
		end
	end
	local id = chat_id(props, state)
	if id then
		table.insert(sends, tell(props, { focus = id }))
		local draft = { prompt = prompt, files = files, typed = typed, context = context, has_context = true }
		table.insert(sends, tell(props, chat_picks.prompt(state, props, id, props.chat and props.agent or state.agent or props.agent, draft)))
	else
		local agent = new_agent(props, state)
		chat_picks.bind(state, props, agent, prompt)
		local start = start_of(props, state)
		for key, value in props.start or {} do
			if key ~= "draft_model" and key ~= "draft_hosts" then start[key] = value end
		end
		start.start = agent
		local start_brief = if start.host then props.remote_brief or props.brief
			elseif props.recipes then (use "chat-recipes" { brief = props.brief, prompt = prompt } :: any) else props.brief
		local first_ctx, prompt_ctx, has_ctx = chat_context.first_turn(start_brief, props.context, active_pin)
		start.context, start.id, start.servers = first_ctx, "agent-chat-start", state.servers
		state.waiting = { prompt = prompt, files = files, typed = typed, agent = agent, context = prompt_ctx, has_context = has_ctx }
		table.insert(sends, tell(props, start))
	end
	state.draft = ""
	state.from = nil
	state.borrowed = nil
	state.files = {}
	state.open = ""
	state.error = nil
	state.seq += 1
	return sends
end

local function row_element(row: any, state: State, props: Props, diagrams: { any }?, owners: { [string]: string }, memories: any): any
	local kind = row.type
	if kind == "user" then
		local prompt = chat_prompt { text = row.text, files = row.files, guest = row.guest, auto = row.auto, poke = row.poke, context = row.context ~= nil and row.context ~= false }
		return chat_copy { key = row.key, text = row.text, mine = true, copied = state.copied == row.key, prompt }
	elseif kind == "answer" then
		return chat_copy {
			key = row.key, text = if row.streaming then nil else chat_markdown { plain = row.text or "" } :: any, pending = row.streaming, copied = state.copied == row.key,
			chat_markdown { id = if row.key ~= nil then tostring(row.key) else nil, text = row.text, cursor = row.streaming, link = props.link and "link" },
		}
	elseif kind == "thought" then
		local open = state.folds[row.key] == true
		return ui.column {
			key = row.key,
			thinking {
				label = if row.streaming then "Thinking…" elseif row.gist ~= "" then row.gist else "Thought",
				open = open,
				text = row.text,
				msg = { fold = row.key },
			},
		}
	elseif kind == "tools" then
		local open = state.folds[row.key]
		if open == nil then
			-- A small chat keeps what the agent does to its one line.
			open = row.live and props.compact ~= true
		end
		return ui.column {
			key = row.key,
			tool_group {
				group = row,
				open = open,
				inspect = true,
				output = if state.output and state.output.chat == chat_id(props, state) then state.output else nil,
				msg = { fold = row.key, open = not open },
				diagrams = diagrams,
				cards = owners,
				memories = memories,
				chat = chat_id(props, state),
			},
		}
	elseif kind == "shell" then
		return chat_shell { key = row.key, row = row, open = state.folds[row.key] == true }
	elseif kind == "notice" or kind == "handoff" then
		return chat_notice {
			key = row.key,
			row = row,
			icon = if kind == "handoff" then agent_icon(row.to) else nil,
			open = state.folds[row.key] == true,
		}
	elseif kind == "turn" or kind == "image" then
		return chat_mark { row = row }
	end
	return nil
end

local function composer(props: Props, state: State, view: any, chat: any, service: any): any
	-- Before the first prompt, what the agent picked offered as it last ran.
	local offered_commands = if chat == nil and host_of(props, state) == nil and service
		then (service.commands or {})[state.agent or props.agent or service.default or "claude"]
		else nil
	local found = chat_commands.found(state.draft, view, offered_commands)
	local completing = #found > 0 and state.open ~= "no-complete"
	local working = view ~= nil and view.status == "working"
	local accepts = chat == nil or view == nil or view.accepts
	local keys: { [string]: any }? = nil
	if completing then
		keys = chat_commands.keys(found, state.pick)
	elseif working then
		keys = { escape = "stop" }
	end
	local compact = props.compact == true
	local agent = state.agent or props.agent or (service and service.default) or "claude"
	-- What there is to pick is what the computer picked has.
	local machine = if chat then nil else machine_of(props, state, service)
	local source = machine or service or {}
	local choices, offers = source.agents or {}, source.controls or {}
	if machine and state.agent == nil and #choices > 0 then
		agent = chat_picks.remote_agent(choices, props.agent or agent)
	end
	local show = chat == nil and (#choices > 1 or (#choices == 1 and (compact or machine or choices[1] ~= agent)))
	local agents, selected, agent_name, agent_event = chat_picks.agents(agent, if show then choices else nil, offers, view)
	-- Of the running chat, else of the one the first prompt starts.
	local controls = view
	if chat == nil and state.waiting == nil then
		controls = offers[agent]
	end
	local field = ui.input {
		id = "prompt",
		value = state.draft,
		caret = "end",
		placeholder = props.placeholder or "Ask anything, / for commands",
		multiline = true,
		enter = "submit",
		rows = 1,
		-- All of a suggestion shows, however narrow the chat.
		max_rows = if state.from then 26 else 10,
		history = state.sent,
		change = "draft",
		submit = "send",
		paste = "paste",
		paste_long = #state.files < chat_drops.MOST, -- else it is typed, not lost
		drop = "drop-in", -- in the text; beside it, `drop` below
		marks = chat_drops.marks(state.draft, state.files),
		keys = keys,
		focus = props.focus ~= false,
		grow = true,
		disabled = not accepts,
		class = "agent-chat-field",
	}
	local picker = #agents > 0 and dropdown {
		icon = agent_icon(selected),
		value = chat_picks.agent_label(selected, agent_name),
		selected = selected,
		options = agents,
		open = state.open == "agent",
		toggle = { open = if state.open == "agent" then "" else "agent" },
		dismiss = { open = "" },
		event = agent_event,
		plain = compact,
		side = "top",
	}
	local on = (chat and chat.host or (props.machines and chat == nil and state.waiting == nil)) and chat_machine {
		hosts = service and service.hosts,
		picked = state.host,
		host = chat and chat.host,
		chat = chat,
		open = state.open == "machine",
		toggle = { open = if state.open == "machine" then "" else "machine" },
		plain = compact,
	}
	local note = chat_bypass.notes(view, state.bypass_known)
	local settings = chat_controls {
		controls = controls,
		picks = if view then nil else chat_picks.start((state.picks or {})[new_agent(props, state)], chat_picks.modes(props, host_of(props, state))[agent]),
		agent = if view then nil else agent,
		open = state.open,
		compact = compact,
		strong = note,
	}
	local asks = note and (use "chat-bypass" { note = true, mode = view.mode and view.mode.current_name } :: any)
	local box = field
	if compact then
		box = chat_box {
			field = field,
			settings = { on or false, picker or false, if not chat and setup_of(props, state) and #choices == 0 then chat_connect { setup = props.setup, open = state.unsent or state.connecting } else settings, state.undecided and ui.text { "Finding your agent…", size = "small", tone = "muted" } or false }, tools = not state.host and props.tools or nil, starting = state.waiting ~= nil, note = asks,
			voice = props.voice,
			typed = string.match(state.draft, "%S") ~= nil or #state.files > 0,
			working = working,
			accepts = accepts,
			usage = view and view.usage,
		}
	end
	local completed = chat_commands.popover(found, state.pick, completing, box)
	local bang = chat_commands.bang(state.draft, service and service.runs and not state.borrowed)
	local pin = chat_context.active(props.pin, state.unpinned)
	local files = (props.chip or pin or #state.files > 0) and chat_files { files = state.files, start = props.chip, pin = pin, pin_open = state.open == "pin" and pin ~= nil }
	if compact then
		return ui.column { gap = "small", files, completed, bang }
	end
	return ui.column {
		class = "agent-chat-composer",
		gap = "small",
		files,
		completed,
		bang,
		ui.row {
			gap = "small",
			align = "center",
			wrap = true,
			on,
			picker,
			settings,
			asks,
			ui.spacer(),
			chat_actions { usage = view and view.usage, working = working, accepts = accepts },
		},
	}
end

return component {
	-- What it sends counts as typed (`!` runs): no other mod may message it.
	guarded = true,
	subscribe = { "chat/bypass-known" },
	title = "Agent Chat",
	category = "Data",
	icon = "messages-square",
	description = "A whole conversation with a coding agent through Sheprd's sheprd-acp: transcript with folded tool runs and handoffs, what the agent is doing with its stoppable sub-agents and shells, permission questions and questions with choices, a queue to steer or send now, Stop and Resume, pull requests, pickers for the agent (switched mid-conversation), mode, model, effort and other settings, auto-accept, the agent's suggested next messages with Auto to follow them, and a multiline composer with history, / commands and attachments.",
	when = "Give an app a chat with Claude, Codex, OpenCode, pi or Gemini on the `chat` provider (crates/moonframe-chat) in a few lines; the mod must be in providers/chat's `starters`. For one run of an agent the app starts itself use `agent-run`; for a static message use `chat-message`; for a send box alone use `composer`.",
	props = {
		["id"] = "the instance's id (one per chat drawn)",
		["chat"] = "the `app.chat` chat to draw; without it the first prompt starts one, and `started` says which",
		["agent"] = "the agent a new chat starts (default `app.chat.default`); the composer offers the others",
		["deciding"] = "with no `agent`, a first prompt waits until this is over: `app.chat.deciding`",
		["remember_agent"] = "remember local picks and successful handoffs in `app.chat.preferred_agent`",
		["cwd"] = "the folder a new chat starts in (default the provider's)",
		["context"] = "text put before every prompt for the agent (what the user is looking at); never shown in the user's bubble",
		["brief"] = "text for the agent before the first prompt of a chat it starts, once: what the app is and what it may do; needs no `context`, which goes with every prompt instead",
		["recipes"] = "add layout ideas matching the first local prompt to the brief",
		["modes"] = "by agent, the mode a new chat starts in unless the user picks another (ids from `app.chat.controls`)",
		["host_modes"] = "the same for each other computer, by its id; `modes` where one is left out",
		["continued"] = "show a resumed session's conversation from before right away, not behind a button",
		["room"] = "sent when more shows than the empty field on its line (a menu, files, a longer prompt, the chat starting), for a window that opens only as high as that",
		["sending"] = "sent to the mod as a first prompt asks for a new chat, before `started` says it did",
		["asks"] = "false where there is no room for a `connect-card`, what the app asks before its agents read an account (default true)",
		["warm"] = "starts the agent while the chat is still empty, so the first prompt does not wait for it; one not used within ten minutes is ended, and started again as the user types",
		["machines"] = "a new chat may start on another of the user's computers (`app.chat.hosts`), picked beside the agent",
		["remote_brief"] = "the `brief` of an agent there, as what is said of this computer is not true of it; `{machine}` in it becomes that one's name",
		["compact"] = "a small window's look: the field on one line with its buttons, and under it one quiet line with the model, the effort and what the chat used",
		["placeholder"] = "the composer's grey text",
		["suggestions"] = "chips on the empty chat: strings, or { label, prompt }; { label, icon?, msg, to = \"parent\" } sends the mod `msg` instead",
		["start"] = "more for the `start` a first prompt sends (such as `seed`), but not for `warm`",
		["chip"] = "what a new chat starts from, over the field like a file: { icon?, label, msg }, `msg` sent to the mod by its ×",
		["pin"] = "live surface context chip over the field: { id?, icon?, label, text?, by?, msg? }; extra `text` shows visibly under the chips, removable with ×, merged into context as untrusted app data when the user sends",
		["suggested"] = "what the app's shell heard on `app/suggested`, { n, text, by }: an installed package's words for the box, which the user sends",
		["card"] = "more under one row of the conversation, { key, element }: `key` is the row's in `app.chat`, such as a card for what a tool found",
		["setup"] = "{ card, waits?, agent?, chat?, later? }: an element scoped to the agent and chat in place of the empty chat, such as installing the agent it needs; with `waits`, why, nothing is sent meanwhile and the draft stays; with `later`, the card waits until a prompt was held back so, or its button under the field is pressed",
		["empty"] = "an element in place of the empty chat's title and suggestions, such as a welcome",
		["above"] = "elements right over the message box, in a list, such as what another chat asks",
		["tools"] = "with `compact`, an element at the end of what the chat runs with, such as which tools it has; not while another computer is picked for a new one. What it sends its parent as `{ picked_servers }` goes with the `start` of a new chat; its `starting` prop is true from then until the chat is there",
		["voice"] = "with `compact`, an element beside Send, such as a mic; `{ spoken = text }` it sends its parent is sent as a prompt, and what is typed stays",
		["focus"] = "false leaves the keyboard where it is as it appears, for one of several that show (default true)",
		["no_agents"] = "leave running sub-agents out of the status line, for an app that shows a chat view's `subagents` itself",
		["title"] = "the empty chat's heading (default \"Ask the agent\")",
		["subtitle"] = "optional muted line under the empty chat's heading",
		["note"] = "optional visible note shown in the empty chat before the first message",
		["icon"] = "optional Lucide icon shown over the empty chat's heading",
		["started"] = "sent to the mod with `chat` set to the id of a chat it started, `cwd` to the folder it works in, `prompt` to its first words and `state` to what a `seed` keeps",
		["link"] = "sent to the mod with `url` when a link in an answer is clicked",
		["to"] = "where its commands go (default \"provider:chat\"; \"parent\" sends them to the mod, as a demo does)",
		["view"] = "stands in for the `app.chat` chat { id, status, error?, session?, view }, for a preview or demo",
	},
	styles = {
		[".agent-chat"] = { gap = 0 },
		[".agent-chat-transcript"] = { padding = { 16, 20, 31, 20 }, gap = 14 },
		[".agent-chat-file"] = { background = "muted", radius = 6, padding = { 2, 8 } },
		["text-mark"] = { background = "accent/20" },
		[".agent-chat-bottom"] = { padding = { 0, 16, 14, 16 }, gap = 8 },
		[".agent-chat-composer"] = { background = "background", border = true, border_color = "border", radius = 14, padding = { 8, 10 }, shadow = "0 2px 8px #0000000d" },
		[".agent-chat-field"] = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } },
		[".agent-chat-error"] = { color = "danger" },
	},
	example = {
		id = "example",
		title = "Ask Claude about this repository",
		suggestions = { "What does this app do?", "Find the slowest test" },
		to = "parent",
	},
	usage = [[local agent_chat = use "agent-chat"

-- in view: a chat on the mod's state.chat, started by the first prompt
agent_chat {
	id = "assistant",
	chat = state.chat,
	agent = "claude",
	context = `The user is reading: {state.subject}`,
	placeholder = "Ask about this message…",
	suggestions = { "Summarize it", "Draft a reply" },
	started = "chat-started",
}

-- in update: keep the chat it started
if msg.msg == "chat-started" then
	state.chat = msg.chat
end
]],

	init = function(previous: State?, props: any, restored: boolean)
		local state: State = previous or { draft = "", files = {}, sent = {}, folds = {}, open = "", pick = 1, seq = 0 }
		if restored then
			state.open, state.saving, state.connecting = "", nil, nil
			chat_held.restored(state)
			-- The app quit before the chat started: its prompt is a draft again.
			chat_picks.restore(state)
			for _, item in state.deliveries or {} do item.review = true end
			if not state.agent and state.picks and state.picks.moltis and chat_draft.composing(state) then state.agent = "moltis" end
		end
		local id = props.chat or state.chat
		if id and not props.view then
			-- One of several, it goes behind the one that has the keyboard.
			local sends = { tell(props, { focus = id, beside = if props.focus == false then true else nil }) }
			state.held = nil -- A new provider was not told.
			hold(props, state, sends)
			return state, sends
		end
		-- What the agents offer may have changed since another chat ran.
		if not props.view and not props.to then
			return state, { tell(props, { refresh = true }) }
		end
		return state
	end,

	-- A draft no longer shown holds nothing: drawn again with it, `init` does.
	leave = function(state: State, props: any): { any }
		return if state.held then { tell(props, { auto_hold = false, chat = state.held }) } else {}
	end,

	update = function(state: State, msg: any, props: any)
		local id = chat_id(props, state)
		local fitted, idle = not chat_draft.needs_room(state), state.waiting == nil
		local sends: { any } = {}
		local function chat_msg(fields: any)
			if id then
				fields.chat = fields.chat or id
				table.insert(sends, tell(props, fields))
			end
		end
		local kind = if type(msg) == "table" then msg.msg else msg
		local news = chat_bypass.hears(state, msg, sends)
		-- What is picked for a new chat is for the agent shown then.
		if type(msg) == "table" and msg.picks_for then
			state.agent = msg.picks_for
		end
		if kind == "draft" then
			state.draft = msg.value or ""
			state.from = if state.draft == "" then nil else state.from
			state.borrowed = if state.draft == "" then nil else state.borrowed
			state.pick = 1
			if state.draft == "" then
				chat_held.gone(state)
			end
			if state.open == "no-complete" then
				state.open = ""
			end
		elseif kind == "send" or kind == "send-draft" then
			local text = if type(msg) == "table" then msg.value else nil
			sends = send_prompt(props, state, text or state.draft, not (state.from or state.borrowed))
		elseif kind == "decided" then
			sends = chat_held.decided(state, id == nil, function(text: string, typed: boolean?)
				return send_prompt(props, state, text, typed)
			end)
		elseif kind == "connect" then
			state.connecting, state.unsent = not (state.unsent or state.connecting), nil
		elseif news or kind == "next-shown" then -- Only for `hold`, below.
		elseif type(msg) == "table" and msg.spoken then
			sends = chat_held.speak(state, msg.spoken, undecided(props, state), function(text: string)
				return send_prompt(props, state, text)
			end)
		elseif kind == "paste" or (type(msg) == "table" and msg.drop) then
			if msg.long then
				local saving = (state.saving or 0) + (if msg.saving then 1 else -1)
				state.saving = if saving > 0 then saving else nil
			end
			chat_drops.add(state.files, msg.files or msg.paths, msg.long)
		elseif kind == "drop-in" then
			sends = { chat_drops.dropped(state.files, msg, "prompt") }
		elseif kind == "attach" then
			table.insert(sends, { to = "app:pick", msg = { kind = "open", multiple = true, prompt = "Add", reply = { drop = true } } })
		elseif type(msg) == "table" and msg.unfile then
			state.draft = chat_drops.remove(state.files, msg.unfile, state.draft)
		elseif type(msg) == "table" and type(msg.unpin) == "string" then
			state.unpinned = msg.unpin
			if state.open == "pin" then
				state.open = ""
			end
		elseif type(msg) == "table" and msg.suggest and not state.saving then
			-- Gone at once, so a second click sends nothing.
			state.put_away = if msg.entry then `{id}/{msg.entry}` else state.put_away
			sends = send_prompt(props, state, msg.suggest)
		elseif type(msg) == "table" and msg.edit_next then
			state.draft, state.seq, state.borrowed = msg.edit_next, state.seq + 1, true
		elseif type(msg) == "table" and msg.put_away then
			state.put_away = `{id}/{msg.put_away}`
		elseif type(msg) == "table" and msg.auto ~= nil then
			state.held = if chat_draft.composing(state) then id else nil
			chat_msg({ auto = msg.auto, held = state.held ~= nil, id = "agent-chat" })
		elseif type(msg) == "table" and msg.suggested ~= nil then
			local suggested = msg.suggested or nil
			state.heard = if suggested then suggested.n else state.heard
			-- The user's own words stay as they are.
			local fits = suggested and (msg.add or not chat_draft.composing(state) and state.waiting == nil)
			if fits then
				chat_draft.add_suggested(state, suggested)
			end
			-- Asked for again while it is still in the box: it is there already.
			local there = suggested and string.find(state.draft or "", suggested.text, 1, true)
			state.offer = if there then nil else suggested
		elseif type(msg) == "table" and msg.picked_servers then
			state.servers = msg.picked_servers
		elseif type(msg) == "table" and msg.close_output then
			state.output = nil
		elseif type(msg) == "table" and msg.inspect then
			local page = msg.page or 0
			local fetch = msg.fetch == true
			state.output = { chat = id, key = msg.inspect, page = page, fetch = fetch }
			if fetch then
				chat_msg({ tool_output = msg.inspect, page = page, id = { output = msg.inspect, page = page, chat = id } })
			end
		elseif type(msg) == "table" and type(msg.reply) == "table" and msg.reply.output then
			local output = state.output
			if output and output.chat == msg.reply.chat and output.key == msg.reply.output and output.page == msg.reply.page then
				if msg.ok then
					output.text = msg.text
					output.more = msg.more
					state.error = nil
				else
					state.error = msg.error
					state.output = nil
				end
			end
		elseif chat_earlier.hears(msg) then
			for _, ask in if id then chat_earlier.update(id, msg) else {} do
				table.insert(sends, tell(props, ask))
			end
		elseif type(msg) == "table" and msg.fold then
			state.folds[msg.fold] = if msg.open ~= nil then msg.open else not state.folds[msg.fold]
		elseif type(msg) == "table" and msg.copied then
			state.copied = if msg.on then msg.copied elseif state.copied == msg.copied then nil else state.copied
		elseif type(msg) == "table" and msg.open then
			state.open = msg.open
		elseif kind == "complete-up" then
			state.pick = math.max(1, state.pick - 1)
		elseif type(msg) == "table" and msg.complete_down then
			state.pick = math.min(state.pick + 1, msg.complete_down)
		elseif kind == "complete-close" then
			state.open = "no-complete"
		elseif type(msg) == "table" and msg.complete_with then
			state.draft, state.seq, state.open = "/" .. msg.complete_with .. " ", state.seq + 1, "no-complete"
		elseif kind == "stop" or kind == "resume" then
			if id then
				table.insert(sends, tell(props, if kind == "stop" then { cancel = id } else { resume = id }))
			end
		elseif type(msg) == "table" and msg.answer then
			if id then
				table.insert(sends, tell(props, { answer = id, permission = msg.answer, option = msg.option }))
			end
		elseif type(msg) == "table" and msg.unqueue then
			chat_msg({ unqueue = msg.unqueue })
		elseif type(msg) == "table" and msg.auto_accept ~= nil then
			if id then
				chat_msg({ auto_accept = msg.auto_accept })
			else
				picks_of(props, state).auto_accept = msg.auto_accept
			end
		elseif type(msg) == "table" and chat_picks.picked(msg) then
			local send, setting, choice = chat_picks.picked(msg)
			if send == "mode" then
				chat_msg({ mode = choice })
			else
				chat_msg({ setting = setting, value = choice })
			end
			if not id and setting then
				chat_picks.pick(picks_of(props, state), send, setting, choice)
				if setting == "model" then state.error = nil end
			end
			state.open = ""
		elseif type(msg) == "table" and msg.toggle_setting then
			chat_msg({ setting = msg.toggle_setting, value = msg.on })
			if not id then
				chat_picks.pick(picks_of(props, state), "setting", msg.toggle_setting, msg.on)
			end
		elseif type(msg) == "table" and msg.machine then
			state.open = ""
			state.host = if msg.machine == "" then nil else msg.machine
			-- One may not have the agent picked for the other.
			state.agent, state.picks = nil, nil
			table.insert(sends, tell(props, { look_host = state.host or true }))
		elseif kind == "try-now" then
			if id then
				table.insert(sends, tell(props, { focus = id, wake = true }))
			end
		elseif type(msg) == "table" and msg.pick_agent then
			state.open = ""
			state.agent = msg.pick_agent
			if props.remember_agent and not host_of(props, state) then
				table.insert(sends, tell(props, { prefer_agent = msg.pick_agent }))
			end
		elseif type(msg) == "table" and msg.switch_agent then
			state.open = ""
			chat_msg({ agent = msg.switch_agent, remember_agent = props.remember_agent, id = "agent-chat" })
		elseif type(msg) == "table" and msg.answer_question then
			if id then
				table.insert(sends, tell(props, { answer = id, permission = msg.answer_question, answers = msg.answers, id = "agent-chat" }))
			end
		elseif type(msg) == "table" and msg.send_now then
			chat_msg({ send_now = msg.send_now, id = "agent-chat" })
		elseif type(msg) == "table" and msg.stop_activity then
			chat_msg({ stop_activity = msg.stop_activity, id = "agent-chat" })
		elseif kind == "link" then
			if props.link ~= nil then
				local forward = if type(props.link) == "table" then table.clone(props.link) else { msg = props.link }
				forward.url = msg.url
				table.insert(sends, { to = "parent", msg = forward })
			end
		elseif type(msg) == "table" and msg.reply == "agent-chat-start" then
			if msg.ok and msg.chat then
				state.chat = msg.chat
				if props.started ~= nil then
					local told = if type(props.started) == "table" then table.clone(props.started) else { msg = props.started }
					told.chat = msg.chat
					told.cwd = msg.cwd
					told.state = msg.state
					told.prompt = state.waiting and state.waiting.prompt
					table.insert(sends, { to = "parent", msg = told })
				end
				-- Its own controls show what was picked from here on.
				state.picks, state.host, state.servers = nil, nil, nil
				local waiting = state.waiting
				state.waiting = nil
				if waiting then
					table.insert(sends, tell(props, chat_picks.prompt(state, props, msg.chat, waiting.agent, waiting)))
				end
			else
				if state.waiting and state.waiting.agent == "moltis" then chat_picks.restore(state) end
				state.error, state.waiting = msg.error or "The chat could not start", nil
				if props.sending ~= nil then table.insert(sends, { to = "parent", msg = { sending_failed = props.sending } }) end
			end
		elseif type(msg) == "table" and (msg.recover or msg.dismiss_draft) then
			chat_picks.review(state, id, msg)
		elseif type(msg) == "table" and chat_picks.receipt(state, msg) then
			-- A prompt has its own receipt, separate from all other commands.
		elseif type(msg) == "table" and msg.reply == "agent-chat" then
			state.error = if msg.ok then nil else msg.error
		else
			return nil
		end
		-- Files and suggestions can start a draft without a text edit, even
		-- after choosing an agent. A pending start still owns its model.
		if not id and not state.waiting then
			chat_picks.bind(state, props, new_agent(props, state), state.draft)
		end
		hold(props, state, sends)
		if props.room ~= nil and fitted and chat_draft.needs_room(state) then
			table.insert(sends, { to = "parent", msg = props.room })
		end
		-- A first prompt just asked for a new chat, which is not there yet.
		if props.sending ~= nil and idle and state.waiting then table.insert(sends, { to = "parent", msg = props.sending }) end
		return state, sends
	end,

	build = function(props: Props, kept: any, app: any)
		local state: State = kept
		local service = app and app.chat
		local chat = find(props, state, app)
		local view = chat and chat.view
		local body: any
		local bottom: { any } = {}
		if chat == nil and state.waiting == nil then
			-- A suggestion may need all the room there is to show whole.
			local setup = setup_of(props, state)
			body = if setup and (state.unsent or state.connecting or not setup.later) then setup.card elseif state.from or state.offer then ui.column { grow = true } else props.empty or chat_empty { title = props.title, subtitle = props.subtitle, note = props.note, icon = (props.icon or agent_icon(props.agent)) :: any, hero = props.icon ~= nil or props.subtitle ~= nil, reason = service and service.available == false and service.reason or nil, suggestions = props.suggestions, compact = props.compact }
		else
			-- What stands in the conversation, in order: an element, or a
			-- row to build once it is near the screen.
			local entries: { any } = {}
			local rows = (view and view.rows) or {}
			local first = 1
			-- What was read from before the view's rows.
			local above = chat_earlier.unread()
			-- A continued session's conversation from before this chat
			-- stays folded until asked for.
			local before = chat_rows.continued(rows, view)
			if before > 0 and not props.continued and not state.folds["continued"] then
				first = before + 1
				table.insert(entries, {
					element = ui.row {
						justify = "center",
						ui.button {
							`Show the conversation before this chat ({before})`,
							icon = "history",
							small = true,
							variant = "ghost",
							msg = { fold = "continued" },
						},
					},
				})
			else
				above = if chat and rows[1] and not props.view then chat_earlier.above(chat.id, view) else chat_earlier.unread(view)
				if above.gap then
					table.insert(entries, { element = above.gap })
				end
			end
			local diagrams = app.diagrams and app.diagrams.diagrams
			local owners = chat_rows.card_owners(rows, first, diagrams, above.cards)
			local memories = app.memories
			for index = first, #rows do
				local row = rows[index]
				if chat_rows.draws(row.type) then
					table.insert(entries, { row = row })
				end
				if props.card and props.card.key == row.key then
					table.insert(entries, { element = props.card.element })
				end
			end
			if state.waiting then
				table.insert(entries, { element = chat_prompt { key = "waiting", text = state.waiting.prompt, context = state.waiting.has_context == true } })
			end
			local status = chat and chat_status { chat = chat, no_agents = props.no_agents, open = state.folds["activities"] == true, toggle = { fold = "activities" } }
			if status then
				table.insert(entries, { element = status })
			end
			body = ui.list {
				id = "transcript",
				class = "agent-chat-transcript",
				grow = true,
				follow = true,
				scroll_end = { seq = state.seq },
				count = above.count + #entries,
				row_height = { estimate = ROW },
				row = function(i)
					local element, older = chat_earlier.at(above, i)
					if element or older then
						return element or row_element(older, state, props, diagrams, owners, memories)
					end
					local entry = entries[i - above.count]
					return entry.element or row_element(entry.row, state, props, diagrams, owners, memories)
				end,
			}
			if view then
				if #(view.pull_requests or {}) > 0 then
					table.insert(bottom, chat_pulls { pulls = view.pull_requests })
				end
				local waiting = chat_waiting {
					view = view,
					agent = chat.agent,
					chat = chat_id(props, state),
					plan_open = state.folds["plan"] == true,
					plan_toggle = { fold = "plan" },
					whole = state.folds,
				}
				if waiting then
					table.insert(bottom, waiting)
				end
			end
		end
		local auto = auto_of(props, state, service)
		local offer = view and not chat_draft.composing(state) and view.suggestions or nil
		if offer and `{chat_id(props, state)}/{offer.entry}` == state.put_away then
			offer = nil
		end
		-- By chat, so it says when another takes this one's place, for `hold`.
		local id = chat_id(props, state)
		if auto or offer or (state.held and state.held ~= id) then
			table.insert(bottom, chat_next { id = `next-{id or ""}`, suggestions = offer, auto = auto, shown = "next-shown" })
		end
		local new = props.suggested and props.suggested.n ~= state.heard and props.suggested or nil
		if new or state.offer or state.from then
			table.insert(bottom, chat_suggested { id = `suggested-{(new and new.n) or state.heard}`, suggestion = new, offer = state.offer, from = state.from, said = state.said, draft = state.draft })
		end
		local machine = if chat then nil else machine_of(props, state, service)
		if machine and machine.error then
			table.insert(bottom, ui.text { machine.error, size = "small", class = "agent-chat-error", wrap = true })
		end
		local review = chat_picks.review(state, id)
		if review then table.insert(bottom, review) end
		if state.error then
			table.insert(bottom, ui.text { state.error, size = "small", class = "agent-chat-error", wrap = true })
		end
		local blocked = setup_of(props, state)
		if state.unsent and blocked and blocked.waits then
			table.insert(bottom, ui.text { blocked.waits, size = "small", tone = "muted", wrap = true })
		end
		for _, element in props.above or {} do
			table.insert(bottom, element)
		end
		table.insert(bottom, chat_tool_ask { chat = chat, to = props.to })
		table.insert(bottom, connect_card { asks = props.asks ~= false and app and app.connections and app.connections.asks })
		table.insert(bottom, composer(props, state, view, chat, service))
		-- Once the agents are known, as what they offer is part of a start.
		local ahead = props.warm and not blocked and host_of(props, state) == nil and chat_id(props, state) == nil and state.waiting == nil and service and #(service.agents or {}) > 0
		return ui.column {
			class = "agent-chat",
			grow = true,
			drop = { drop = true },
			body,
			ui.column { class = "agent-chat-bottom", table.unpack(bottom) },
			state.undecided and not state.saving and not undecided(props, state) and chat_decided {},
			ahead and chat_warm { id = chat_warm_id(props, state), agent = new_agent(props, state), start = start_of(props, state), to = props.to },
		}
	end,
}
