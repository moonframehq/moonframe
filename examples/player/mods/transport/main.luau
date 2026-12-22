-- Detached playback transport mod window. Subscribes only to the mounted
-- transport state delivered privately by `app:desktop`, and sends authorized
-- pause, resume, seek and stop commands. Closing unmounts without stopping audio.

local player_transport = use "player-transport"

type Transport = {
	mount: string?, op: string?, order: string?, seq: string, version: number, state: string,
	position: number, duration: number, sample_rate: number,
	commands: { [string]: boolean }?, code: string?,
}
type State = { transport: Transport?, hidden: boolean, title: string? }

local function newer_seq(current: string?, incoming: string): boolean
	if not current then return true end
	return #incoming > #current or (#incoming == #current and incoming > current)
end

local function step_frame(t: Transport, delta_seconds: number): number
	local rate = if t.sample_rate > 0 then t.sample_rate else 48000
	local next_frame = math.floor(t.position + delta_seconds * rate + 0.5)
	return math.clamp(next_frame, 0, math.max(0, t.duration))
end

return mod {
	title = "Playback Controls",
	window = { size = { width = 360, height = 180 }, min_size = { width = 280, height = 160 } },
	subscribe = { "provider/desktop" },
	keys = {
		["secondary-space"] = { action = "desktop.transport", command = "toggle" },
		left = { action = "desktop.transport", command = "step-back" },
		right = { action = "desktop.transport", command = "step-forward" },
		escape = { action = "desktop.transport", command = "close" },
	},
	init = function(): State
		return { hidden = false }
	end,
	update = function(state: State, msg: any)
		if type(msg) ~= "table" then return end
		if msg.topic == "provider/desktop" then
			local flags = msg.value
			if not (flags and flags.available and flags.features.transport == true) then
				state.transport = nil
				state.hidden = false
			end
			return
		end
		if type(msg.title) == "string" then
			state.title = msg.title
			return
		end
		if type(msg.desktop) == "table" and type(msg.desktop.transport) == "table" then
			local incoming = msg.desktop.transport
			local seq = if type(incoming.seq) == "string" then incoming.seq else "0"
			local current = state.transport
			local order = if type(incoming.order) == "string" then incoming.order else nil
			if current and order and not newer_seq(current.order, order) then return end
			if current and current.mount and incoming.mount == current.mount and incoming.op == current.op and seq ~= "0" and not newer_seq(current.seq, seq) then
				return
			end
			state.transport = {
				order = order,
				mount = if type(incoming.mount) == "string" then incoming.mount else nil,
				op = if type(incoming.op) == "string" then incoming.op else nil,
				seq = seq,
				version = if type(incoming.version) == "number" then incoming.version else 1,
				state = if type(incoming.state) == "string" then incoming.state else "unavailable",
				position = if type(incoming.position) == "number" then incoming.position else 0,
				duration = if type(incoming.duration) == "number" then incoming.duration else 0,
				sample_rate = if type(incoming.sample_rate) == "number" then incoming.sample_rate else 0,
				commands = if type(incoming.commands) == "table" then incoming.commands else {},
				code = if type(incoming.code) == "string" then incoming.code else nil,
			}
			return
		end
		if msg.action == "desktop.transport" then
			local t = state.transport
			if msg.command == "close" then
				local sends: { any } = {}
				if t and t.mount then
					table.insert(sends, { to = "app:desktop", msg = { method = "unmount", mount = t.mount } })
				end
				state.transport = nil
				state.hidden = false
				table.insert(sends, { to = "app:window", msg = { close = "transport" } })
				return state, sends
			elseif msg.command == "visibility" and t and t.mount then
				state.hidden = not state.hidden
				return state, { { to = "app:desktop", msg = { method = "visibility", mount = t.mount, visible = not state.hidden } } }
			elseif not t or not t.mount then
				return
			elseif msg.command == "pause" or msg.command == "resume" or msg.command == "stop" then
				return state, { { to = "app:desktop", msg = { method = "control", mount = t.mount, command = msg.command } } }
			elseif msg.command == "toggle" then
				local cmd = if t.state == "playing" then "pause" else "resume"
				return state, { { to = "app:desktop", msg = { method = "control", mount = t.mount, command = cmd } } }
			elseif msg.command == "seek" and type(msg.value) == "number" then
				if msg.phase == "move" then return end
				local frame = math.clamp(math.floor(msg.value + 0.5), 0, math.max(0, t.duration))
				return state, { { to = "app:desktop", msg = { method = "control", mount = t.mount, command = "seek", frame = frame } } }
			elseif msg.command == "step-back" then
				return state, { { to = "app:desktop", msg = { method = "control", mount = t.mount, command = "seek", frame = step_frame(t, -5) } } }
			elseif msg.command == "step-forward" then
				return state, { { to = "app:desktop", msg = { method = "control", mount = t.mount, command = "seek", frame = step_frame(t, 5) } } }
			end
		end
	end,
	view = function(state: State)
		local t = state.transport
		return ui.column {
			grow = true,
			surface = "background",
			style = { padding = 10 },
			player_transport {
				version = if t then t.version else 1,
				state = if t then t.state else "unavailable",
				position = if t then t.position else 0,
				duration = if t then t.duration else 0,
				sample_rate = if t then t.sample_rate else 0,
				title = state.title,
				code = if t then t.code else nil,
				commands = if t then t.commands else nil,
				hidden = state.hidden,
				pause_msg = { action = "desktop.transport", command = "pause" },
				resume_msg = { action = "desktop.transport", command = "resume" },
				seek_msg = { action = "desktop.transport", command = "seek" },
				seek_back_msg = { action = "desktop.transport", command = "step-back" },
				seek_forward_msg = { action = "desktop.transport", command = "step-forward" },
				stop_msg = { action = "desktop.transport", command = "stop" },
				toggle_visibility_msg = { action = "desktop.transport", command = "visibility" },
				close_msg = { action = "desktop.transport", command = "close" },
			},
		}
	end,
}
