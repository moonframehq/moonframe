-- Riptide in the menu bar: a shield that says whether the VPN guard holds,
-- the speeds beside it while anything moves, and a menu to stop every
-- torrent or bring Riptide forward. Menu bar lines reach mods only, so it
-- passes "stop" on to the provider, which takes that from any mod (stopping
-- never exposes anything); it is not among the provider's writers.
-- It follows the torrent provider (`provider/torrent`) and asks the app
-- again only when what the item shows has changed. Nothing in the window
-- draws it.

type State = { shown: string }

local SYMBOLS = {
	protected = "lock.shield",
	binding = "shield",
	blocked = "exclamationmark.shield",
	leak = "exclamationmark.shield",
	exposed = "exclamationmark.shield",
	off = "arrow.up.arrow.down.circle",
}

local WORDS = {
	protected = "VPN guard: protected",
	binding = "VPN guard: binding…",
	blocked = "VPN down: torrents stopped",
	leak = "Leak: torrents stopped",
	exposed = "VPN down, kill switch off",
	off = "VPN guard off",
}

-- What each menu line asks of the provider: only what any mod may ask.
local ACTIONS: { [any]: any } = {
	["stop-all"] = { stop = "all" },
}

-- The item for the provider's data (nil until it first publishes), and a
-- key that changes when what it shows does.
local function item(torrent: any): (any, string)
	local vpn = torrent and torrent.vpn
	local state = (vpn and vpn.state) or "off"
	local status = torrent and torrent.status
	local title: string? = nil
	if status and (status.down ~= "0 B/s" or status.up ~= "0 B/s") then
		title = `↓{status.down} ↑{status.up}`
	end
	local items: { any } = {
		{ label = WORDS[state] or WORDS.off },
	}
	if vpn and vpn.state == "protected" then
		table.insert(items, { label = `{vpn.interface} · {vpn.address}{vpn.port and " · port " .. vpn.port or ""}` })
	end
	table.insert(items, "-")
	table.insert(items, { label = "Stop Every Torrent", msg = "stop-all" })
	table.insert(items, "-")
	table.insert(items, { label = "Show Riptide", msg = "show" })
	local labels = {}
	for _, line in items do
		table.insert(labels, if type(line) == "table" then `{line.label}{line.checked and "*" or ""}` else line)
	end
	return {
		symbol = SYMBOLS[state] or SYMBOLS.off,
		title = title,
		tooltip = "Riptide",
		items = items,
	}, `{state}|{title or ""}|{table.concat(labels, "|")}`
end

return mod {
	subscribe = { "provider/torrent" },

	init = function(): (State, { any })
		local look, shown = item(nil)
		return { shown = shown }, { { to = "app:status-item", msg = look } }
	end,

	update = function(state: State, msg: any)
		if msg == "show" then
			return state, { { to = "app:command", msg = "activate" } }
		elseif ACTIONS[msg] then
			-- Menu bar lines reach mods only: send the provider the action
			-- the line names, never a message passed in.
			return state, { { to = "provider:torrent", msg = ACTIONS[msg] } }
		elseif type(msg) == "table" and msg.topic == "provider/torrent" then
			local look, shown = item(msg.value)
			if shown ~= state.shown then
				state.shown = shown
				return state, { { to = "app:status-item", msg = look } }
			end
		end
		return state
	end,

	view = function()
		return ui.column {}
	end,
}
