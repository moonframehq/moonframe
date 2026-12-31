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
	return if table.find(AGENTS, name) then `agent-{name}` else "bot"
end

-- The picker offers installed agents before the first prompt and the
-- running chat's handoffs after it starts.
local function agents(agent: string, choices: { string }?, offers: any, view: any): ({ any }, string, string?, string)
	local options: { any } = {}
	if choices then
		for _, name in choices do
			local offer = offers[name]
			table.insert(options, { id = name, label = if offer then offer.name else name, icon = agent_icon(name) })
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
		table.insert(options, { id = choice.id, label = choice.name, icon = agent_icon(choice.id), disabled = working })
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

-- The modes new chats start in on the computer `host`, or on this one.
local function modes(props: any, host: string?): { [string]: string }
	return (host and props.host_modes and props.host_modes[host]) or props.modes or {}
end

local all = {
	event = event,
	picks_mode = picks_mode,
	agent_icon = agent_icon,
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
