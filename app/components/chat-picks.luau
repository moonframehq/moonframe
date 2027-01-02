-- How `agent-chat` reads a picker's choice and keeps it for a new chat:
-- `chat_picks {}` gives the functions.

-- The key of the message a choice of `control` sends. `mode` marks the one
-- that says when the agent asks, which may be a setting with any id: it is
-- then sent as "modesetting", a setting to all but `picks_mode`.
local function event(control: any, mode: boolean?): string
	local send = if mode and control.send ~= "mode" then "modesetting" else control.send
	return `pick:{send}:{control.id}`
end

-- The agents with an icon of their own, `agent-<name>`.
local AGENTS = {
	-- keep-sorted start
	"amp",
	"antigravity",
	"claude",
	"codex",
	"copilot",
	"cursor",
	"gemini",
	"kimi",
	"muse",
	"omp",
	"opencode",
	"pi",
	"qwen",
	-- keep-sorted end
}

local function agent_icon(agent: string?): any
	local name = string.lower(agent or "")
	if name == "goose" then return "bird" end
	return if table.find(AGENTS, name) then `agent-{name}` else "bot"
end

-- Agent keys are also used for saved access grants. Only the label changes.
local function agent_label(agent: string, name: string?): string
	if agent == "goose" then return "Goose" end
	return if agent == "moltis" or agent == "lumen" then "Lumen" else name or agent
end

local function agent_labels(keys: { string }): string
	local labels = {}
	for _, agent in keys do table.insert(labels, agent_label(agent)) end
	return table.concat(labels, ", ")
end

-- The picker offers installed agents before the first prompt and the
-- running chat's handoffs after it starts.
local function agents(agent: string, choices: { string }?, offers: any, view: any): ({ any }, string, string?, string)
	local options: { any } = {}
	if choices then
		for _, name in choices do
			local offer = offers[name]
			table.insert(options, { id = name, label = agent_label(name, offer and offer.name), icon = agent_icon(name) })
		end
		local offered = offers[agent]
		return options, agent, offered and offered.name, "pick_agent"
	end
	if not view or #(view.agents or {}) <= 1 then
		return options, agent, nil, "pick_agent"
	end
	local working = view.status == "working"
	if working then
		table.insert(options, { heading = "Once this turn ends" })
	end
	local label: string? = nil
	for _, choice in view.agents do
		table.insert(options, { id = choice.id, label = agent_label(choice.id, choice.name), icon = agent_icon(choice.id), disabled = working })
		if choice.current then
			agent, label = choice.id, choice.name
		end
	end
	return options, agent, label, "switch_agent"
end

-- A picker's choice, `{ ["pick:<send>:<setting id>"] = choice }`: how it is
-- sent ("mode", else a setting), the setting's id and the choice.
local function picked(msg: { [any]: any }): (string?, string?, any)
	for key, choice in msg do
		if type(key) == "string" then
			local send, setting = string.match(key, "^pick:(%a+):(.+)$")
			if send then
				return send, setting, choice
			end
		end
	end
	return nil, nil, nil
end

-- Whether `msg` changes when the agent asks: a choice of its mode, or its
-- switch where the mode is one.
local function picks_mode(msg: { [any]: any }): boolean
	local send = picked(msg)
	return send == "mode" or send == "modesetting" or msg.switches_mode == true
end

-- Keeps a choice for a new chat, as `start` takes it.
local function pick(picks: any, send: string?, setting: string, choice: any)
	if send == "mode" then
		picks.mode = choice
	else
		local settings = picks.settings or {}
		if setting == "model" then picks.implicit = nil end
		settings[setting] = choice
		picks.settings = settings
	end
end

-- A number for what a new chat starts with: another agent or setting picked
-- gives another, and an id takes few characters where a setting's may be any.
local function stamp(settings: { [string]: any }?, ...: string): number
	local parts = { ... }
	for id, value in settings or {} do
		table.insert(parts, `{id}={value}`)
	end
	table.sort(parts)
	local hash = 7
	for _, byte in { string.byte(table.concat(parts, "|"), 1, -1) } do
		hash = (hash * 31 + byte) % 2147483647
	end
	return hash
end

-- What a new chat starts with, to show: the picks, else the app's `modes`.
local function start(picks: any, mode: any): any
	if mode and (picks == nil or picks.mode == nil) then
		picks = if picks then table.clone(picks) else {}
		picks.mode = mode
	end
	return picks
end

-- The host's first offered agent is the fallback shown in the composer.
-- Carry only these defaults into update, never the full model catalog.
local function remote_agent(choices: { string }, preferred: string?): string?
	return if preferred and table.find(choices, preferred) then preferred else choices[1]
end

local function draft_hosts(hosts: { any }, preferred: string?): any
	local defaults: any = {}
	for _, host in hosts do
		local lumen = host.controls and host.controls.moltis
		if not lumen then continue end
		defaults[host.id] = {
			agent = remote_agent(host.agents or {}, preferred),
			model = lumen.model and lumen.model.current,
		}
	end
	return defaults
end

local function destination(props: any, host: string?): any
	local hosts = props.start and props.start.draft_hosts
	return host and hosts and hosts[host]
end

-- A Simple draft belongs to the destination displayed when the user
-- began writing. Keep even an unavailable choice until they pick another.
local function bind(state: any, props: any, agent: string, text: string)
	if agent ~= "moltis" or state.chat or props.chat then return end
	local all = state.picks or {}
	local picks = all[agent] or {}
	local settings = picks.settings or {}
	if text == "" and #state.files == 0 then
		if picks.implicit then settings.model, picks.implicit = nil, nil end
		return
	end
	-- A changed default on restart must never redirect these words to
	-- another agent, even if Lumen has disappeared from the inventory.
	state.agent = agent
	local remote = destination(props, state.host)
	local model = if state.host then remote and remote.model else props.start and props.start.draft_model
	if settings.model or not model or model == "" then return end
	settings.model, picks.implicit = model, true
	picks.settings, all[agent], state.picks = settings, picks, all
end

-- A rejected start still owns its text and attachments. An intervening edit
-- stays in the box too, and combined text may never run as a typed command.
local function restore(state: any)
	local waiting = state.waiting
	if not waiting then return end
	if state.draft == "" then
		state.draft, state.borrowed = waiting.prompt, not waiting.typed or nil
	else
		state.draft, state.borrowed = `{waiting.prompt}\n{state.draft}`, true
	end
	for _, file in state.files do table.insert(waiting.files, file) end
	state.files, state.waiting = waiting.files, nil
end

-- The composer clears before the provider acknowledges a prompt. Keep
-- only its text and file references in the same private component state
-- as an ordinary draft. A delivery receipt never carries the text.
local function prompt(state: any, props: any, chat: string, agent: string?, draft: any): any
	local ticket = "agent-chat"
	-- Only a typed bang without files runs locally. Paths such as
	-- /usr/bin/env and borrowed bangs are ordinary prompt text.
	local track = agent == "moltis" and not props.to and not props.view
	local shell = track and draft.typed and #draft.files == 0 and string.match(draft.prompt, "^!%s*%S")
	local word = track and string.match(draft.prompt, "^/(%S+)")
	local slash = word and string.match(word, "^[%w_%.:%-]+$")
	if track and not shell and not slash then
		ticket = string.format("prompt-%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
		local deliveries = state.deliveries or {}
		table.insert(deliveries, { ticket = ticket, chat = chat, prompt = draft.prompt, files = draft.files })
		state.deliveries = deliveries
	end
	return {
		prompt = draft.prompt, files = if #draft.files > 0 then draft.files else nil,
		typed = draft.typed, context = props.context, chat = chat, id = ticket,
	}
end

local function receipt(state: any, reply: any): boolean
	if not state.deliveries or not reply.reply then return false end
	for index, item in state.deliveries do
		if item.ticket ~= reply.reply then continue end
		if reply.ok then
			table.remove(state.deliveries, index)
		else
			item.review = true
			state.error = reply.error
		end
		return true
	end
	return false
end

-- A missing acknowledgment does not prove failure. Never queue a retry
-- or mix these words into a newer draft. Recovery requires a separate Send.
local function review(state: any, chat: string?, action: any?): any
	if not state.deliveries then return nil end
	for index, item in state.deliveries do
		if not item.review or item.chat ~= chat then continue end
		local empty = state.draft == "" and #state.files == 0
		if action then
			if action.ticket ~= item.ticket then return nil end
			if action.recover then
				if not empty then return nil end
				state.draft, state.files, state.borrowed = item.prompt, item.files, true
				state.seq += 1
			end
			table.remove(state.deliveries, index)
			state.error = nil
			return nil
		end
		return ui.row {
			wrap = true,
			ui.text { "Delivery unconfirmed. Check the chat before resending.", size = "small", wrap = true },
			ui.button { "Restore draft", small = true, disabled = not empty, msg = { ticket = item.ticket, recover = true } },
			ui.button { "Dismiss", small = true, variant = "ghost", msg = { ticket = item.ticket, dismiss_draft = true } },
		}
	end
	return nil
end

-- The modes new chats start in on the computer `host`, or on this one.
local function modes(props: any, host: string?): { [string]: string }
	return (host and props.host_modes and props.host_modes[host]) or props.modes or {}
end

local all = {
	bind = bind,
	remote_agent = remote_agent,
	draft_hosts = draft_hosts,
	destination = destination,
	prompt = prompt,
	receipt = receipt,
	review = review,
	restore = restore,
	event = event,
	picks_mode = picks_mode,
	agent_icon = agent_icon,
	agent_label = agent_label,
	agent_labels = agent_labels,
	agents = agents,
	modes = modes,
	start = start,
	picked = picked,
	pick = pick,
	stamp = stamp,
}

return component {
	title = "Chat Picks",
	category = "Data",
	icon = "sliders-horizontal",
	description = "The functions that read a choice made in `chat-controls` and keep it for a chat not started yet; it draws nothing.",
	when = "Inside `agent-chat` only, or a composer of your own that starts chats with `chat-controls`.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Reads a picker's choice", tone = "muted" } else all
	end,
}
