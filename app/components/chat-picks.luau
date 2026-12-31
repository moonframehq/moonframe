-- How `agent-chat` reads a picker's choice and keeps it for a new chat:
-- `chat_picks {}` gives the functions.

-- A picker's choice, `{ ["pick:<send>:<setting id>"] = choice }`: how it is
-- sent ("mode" or "setting"), the setting's id and the choice.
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
