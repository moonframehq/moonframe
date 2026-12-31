-- The user's other computers, in `learn-year`: chats they had with agents there
-- can be copied here and learned from too. None is reached before its button is
-- pressed. The `past` provider copies (crates/moonframe-past/src/elsewhere.rs).

local icon_button = use "icon-button"

type Host = { id: string, name: string, state: "new" | "copying" | "copied", sync: boolean?, at: number?, chats: number?, agents: { string }?, age: string?, error: string? }

type State = { hosts: { Host }, problem: string? }

type Props = { hosts: { Host }? }

local PROVIDER = "provider:past"
-- Agents named in full.
local NAMED = 3

-- Only completed copy changes affect which projects can be learned from.
local function changed(before: { Host }, after: { Host }): boolean
	local times: { [string]: number } = {}
	for _, host in before do
		times[host.id] = host.at
	end
	for _, host in after do
		if times[host.id] ~= host.at then
			return true
		end
		times[host.id] = nil
	end
	return next(times) ~= nil
end

local function detail(host: Host): (string, any)
	if host.state == "copying" then
		return "Copying what was said there. This can take a few minutes.", "muted"
	elseif host.error then
		return host.error, "warning"
	elseif host.state ~= "copied" then
		return "Not copied yet", "muted"
	end
	local agents = host.agents or {}
	local said = { `{host.chats} {if host.chats == 1 then "chat" else "chats"}` }
	if #agents > 0 then
		local more = #agents - NAMED
		table.insert(said, table.concat(agents, ", ", 1, math.min(#agents, NAMED)) .. if more > 0 then ` and {more} more` else "")
	end
	if host.age then
		table.insert(said, if host.age == "now" then "copied just now" else `copied {host.age}{if string.find(host.age, "^%d") then " ago" else ""}`)
	end
	return table.concat(said, " · "), "muted"
end

return component {
	title = "Learn Computers",
	category = "Simple",
	icon = "server",
	description = "The user's other computers, each with a button that copies what was said in their chats with agents there.",
	when = "Inside `learn-year`. It asks the `past` provider for the computers itself, draws nothing while there are none, and tells the one that draws it `computers-changed` once chats came or went.",
	props = {
		["hosts"] = "only to show it without the provider: what `{ hosts = true }` answers",
	},
	example = {
		hosts = {
			{ id = "a", name = "studio", state = "copied", chats = 214, agents = { "OpenCode", "Claude Code" }, age = "2 h" },
			{ id = "b", name = "framework", state = "copying" },
			{ id = "c", name = "homelab", state = "new" },
		},
	},

	init = function(previous: State?, props: Props): (State, { any }?)
		if props.hosts then
			return { hosts = props.hosts }, nil
		end
		return previous or { hosts = {} }, { { to = PROVIDER, msg = { hosts = true, watch = true, id = if previous then "hosts" else "initial-hosts" } } }
	end,

	update = function(state: State, msg: any): (State?, { any }?)
		if type(msg) ~= "table" then
			return nil, nil
		elseif msg.refresh then
			return nil, { { to = PROVIDER, msg = { hosts = true, watch = true, id = "hosts" } } }
		elseif msg.reply == "initial-hosts" or msg.reply == "hosts" or msg.reply == "sync" then
			if msg.reply == "sync" then
				state.problem = if msg.ok then nil else msg.error
			end
			local refresh = msg.reply ~= "initial-hosts" and msg.hosts and changed(state.hosts, msg.hosts)
			state.hosts = msg.hosts or state.hosts
			return state, if refresh then { { to = "parent", msg = "computers-changed" } } else nil
		elseif msg.reply == "copied" then
			if msg.ok then
				state.hosts = msg.hosts or state.hosts
				return state, { { to = "parent", msg = "computers-changed" } }
			end
			-- Which failed, and why, is said of each.
			return nil, { { to = PROVIDER, msg = { hosts = true, watch = true, id = "hosts" } } }
		end
		local id = msg.copy or msg.forget or msg.sync
		local host: Host? = nil
		for _, candidate in state.hosts do
			if candidate.id == id then
				host = candidate
				break
			end
		end
		if not host or host.state == "copying" then
			return nil, nil
		elseif msg.sync then
			if host.state ~= "copied" or type(msg.on) ~= "boolean" or msg.on == (host.sync == true) then
				return nil, nil
			end
			return nil, { { to = PROVIDER, msg = { sync = host.id, on = msg.on, id = "sync" } } }
		elseif msg.forget then
			return nil, { { to = PROVIDER, msg = { forget = host.id, id = "copied" } } }
		end
		host.state, host.error = "copying", nil
		return state, { { to = PROVIDER, msg = { import = host.id, id = "copied" } } }
	end,

	build = function(_: Props, state: State): any
		if #state.hosts == 0 then
			return ui.row { height = 0, shrink = false }
		end
		local rows: { any } = {}
		for _, host in state.hosts do
			local copied = host.chats ~= nil
			local said, tone = detail(host)
			table.insert(rows, ui.row {
				key = `host-{host.id}`,
				align = "center",
				shrink = false,
				gap = "small",
				ui.icon { name = "server", size = "small", tone = "muted" },
				ui.column {
					grow = true,
					gap = "none",
					ui.text { host.name, truncate = true },
					ui.text { said, size = "small", tone = tone, wrap = true },
				},
				copied and ui.button {
					if host.sync then "Stop Sync" else "Sync Hourly",
					small = true,
					variant = "outline",
					disabled = host.state == "copying",
					msg = { sync = host.id, on = not host.sync },
				},
				copied and host.state ~= "copying" and icon_button { icon = "trash-2", size = "small", tooltip = "Delete the copy on this computer", msg = { forget = host.id } },
				ui.button {
					if host.state == "copying" then "Copying…" elseif copied then "Update" else "Import",
					small = true,
					variant = "outline",
					disabled = host.state == "copying",
					msg = { copy = host.id },
				},
			})
		end
		return ui.column {
			shrink = false,
			gap = "small",
			state.problem and ui.text { state.problem, size = "small", tone = "warning", wrap = true },
			ui.text { "Chats on your other computers", size = "small", tone = "muted", weight = "medium" },
			ui.column { scroll = true, max_height = 170, shrink = false, gap = "small", table.unpack(rows) },
			ui.text { "Import copies what was said in the last year's chats to this computer. Choose Sync Hourly after importing to keep the copy up to date while Simple is running.", size = "small", tone = "muted", wrap = true },
		}
	end,
}
