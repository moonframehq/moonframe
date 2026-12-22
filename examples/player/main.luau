-- One operation belongs to this load of the window. Native code handles
-- file access and sends only the private playback status to the shell.

type Playback = {
	request: string, op: string, seq: string, state: string, code: string?,
	busy: boolean, stopping: boolean,
}
type Transport = {
	mount: string?, op: string?, order: string?, seq: string, version: number, state: string,
	position: number, duration: number, sample_rate: number,
	commands: { [string]: boolean }?, code: string?,
}
type State = {
	enabled: boolean, transport_enabled: boolean, playing: Playback?,
	transport: Transport?, hidden: boolean, detached: boolean, rejected: string?,
}

local failures: { [string]: string } = {
	busy = "Stop playback before dropping another file.",
	denied = "Player can’t read that file. Try a local WAV file.",
	disabled = "Playback is disabled in this window.",
	device_failed = "Check your audio output and try again.",
	invalid = "Drop one valid WAV file.",
	stale = "The file changed. Drop it again.",
	too_large = "This recording is too large to preview.",
	unavailable = "Player couldn’t start. Try again.",
	unsupported = "Drop one WAV file at a time.",
}

local function failure(code: string?): string
	return failures[code or ""] or "Try dropping another WAV file."
end

local function newer_seq(current: string?, incoming: string): boolean
	if not current then return true end
	return #incoming > #current or (#incoming == #current and incoming > current)
end

local function step_frame(t: Transport, delta_seconds: number): number
	local rate = if t.sample_rate > 0 then t.sample_rate else 48000
	local next_frame = math.floor(t.position + delta_seconds * rate + 0.5)
	return math.clamp(next_frame, 0, math.max(0, t.duration))
end

-- Each native drop gets a fresh request. Remember recent acceptances
-- across reply queues without retaining every song played by this window.
local admitted: { string } = {}

local function progress(state: State, reply: any)
	local current = state.playing
	if type(reply.request) ~= "string" or type(reply.op) ~= "string" then return end
	if reply.seq == "1" then
		if table.find(admitted, reply.request) or (current and current.request == reply.request) then return end
		if reply.state ~= "accepted" and reply.state ~= "failed" then return end
		if current and current.busy and reply.state == "failed" then
			-- A rejected second drop has its own request and operation.
			-- Keep Stop bound to the preview that is still playing.
			state.rejected = failure(reply.code)
			return
		end
		if reply.state == "accepted" then
			if #admitted == 16 then table.remove(admitted, 1) end
			table.insert(admitted, reply.request)
		end
		state.rejected = nil
		state.transport = nil
		state.hidden = false
		state.playing = {
			request = reply.request, op = reply.op, seq = reply.seq, state = reply.state,
			code = reply.code, busy = reply.state == "accepted", stopping = false,
		}
		return
	end

	if not current or not current.busy or current.request ~= reply.request or current.op ~= reply.op then return end
	if reply.seq == "2" and current.seq == "1" and reply.state == "running" then
		current.seq, current.state = reply.seq, reply.state
	elseif reply.seq == "3" and (reply.state == "completed" or reply.state == "cancelled"
		or reply.state == "failed" or reply.state == "unknown") then
		current.seq, current.state, current.code = reply.seq, reply.state, reply.code
		current.busy, current.stopping, state.rejected = false, false, nil
	end
end

local function update_transport(state: State, incoming: any)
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
end

local function format_time(frames: number, sample_rate: number): string
	if sample_rate <= 0 then return "0:00.0" end
	local seconds = math.max(0, frames / sample_rate)
	local mins = math.floor(seconds / 60)
	local secs = math.floor(seconds) % 60
	local tenths = math.floor((seconds - math.floor(seconds)) * 10 + 0.0001)
	if tenths >= 10 then tenths, secs = 0, secs + 1 end
	if secs >= 60 then secs, mins = 0, mins + 1 end
	return string.format("%d:%02d.%d", mins, secs, tenths)
end

local function transport_panel(t: Transport, detached: boolean, hidden: boolean): Child
	if t.version ~= 1 then
		return ui.row {
			align = "center", gap = "small",
			style = { padding = 10, radius = 10, border = true, border_color = "border", background = "sidebar" },
			ui.icon { "unplug", size = "small", tone = "warning" },
			ui.text { "Playback controls unavailable (unsupported version " .. tostring(t.version) .. ")", size = "small", tone = "muted" },
		}
	end
	local cmds: { [string]: boolean } = t.commands or {}
	local playing = t.state == "playing"
	local duration = math.max(0, t.duration)
	local position = math.clamp(t.position, 0, duration)
	local fraction = if duration > 0 then math.clamp(position / duration, 0, 1) else 0
	local can_seek = duration > 0 and cmds.seek == true
	local track_w = 240
	return ui.column {
		shrink = false, height = if hidden then 90 else 122, justify = "center",
		style = { padding = 12, radius = 10, gap = 10, border = true, border_color = "border", background = "sidebar" },
		ui.row {
			align = "center", gap = "small",
			ui.icon { if playing then "audio-waveform" else "pause", size = "small", tone = "accent" },
			ui.text { if playing then "Playing" else "Paused", weight = "semibold" },
			ui.spacer(),
			ui.text { format_time(position, t.sample_rate) .. " / " .. format_time(duration, t.sample_rate), size = "small", tone = "muted", style = { font = "mono" } },
		},
		if not hidden then ui.column {
			gap = "small",
			ui.row {
				align = "center", justify = "center",
				ui.row {
					width = track_w, height = 12, shrink = false,
					pointer = if can_seek then { action = "desktop.transport", command = "seek" } else nil,
					range = if can_seek then { min = 0, max = duration, step = 1, value = position } else nil,
					cursor = if can_seek then "pointer" else nil,
					ui.row {
						width = track_w, height = 4, gap = "none",
						style = { background = "muted-foreground/25", radius = 999, clip = true },
						float = { top = 4, left = 0 },
						ui.row { width = fraction * track_w, height = 4, style = { background = "accent", radius = 999 } },
					},
					ui.row {
						width = 12, height = 12,
						style = { background = "background", border = "all", border_color = "accent", radius = 999 },
						float = { top = 0, left = math.clamp(fraction * track_w - 6, 0, track_w - 12) },
					},
				},
			},
			ui.row {
				align = "center", gap = "small",
				if playing then ui.button { "Pause", icon = "pause", small = true, variant = "outline", disabled = cmds.pause ~= true, msg = { action = "desktop.transport", command = "pause" } }
				else ui.button { "Resume", icon = "play", small = true, variant = "outline", disabled = cmds.resume ~= true, msg = { action = "desktop.transport", command = "resume" } },
				ui.button { "-5s", small = true, variant = "ghost", disabled = not can_seek, msg = { action = "desktop.transport", command = "step-back" } },
				ui.button { "+5s", small = true, variant = "ghost", disabled = not can_seek, msg = { action = "desktop.transport", command = "step-forward" } },
				ui.button { "Stop", icon = "square", small = true, variant = "outline", disabled = cmds.stop ~= true, msg = { action = "desktop.transport", command = "stop" } },
				ui.spacer(),
				ui.button { "Hide", small = true, variant = "ghost", msg = { action = "desktop.transport", command = "visibility" } },
				ui.button { if detached then "Controls Window" else "Detach", icon = "external-link", small = true, variant = "ghost", msg = { action = "desktop.detach" } },
			},
		} else ui.row {
			align = "center", gap = "small",
			ui.text { "Controls hidden", size = "small", tone = "muted" },
			ui.spacer(),
			ui.button { "Show", small = true, variant = "ghost", msg = { action = "desktop.transport", command = "visibility" } },
		},
	}
end

local function presentation(active: Playback?): (IconName, string, string)
	if not active then
		return "audio-lines", "Drop a WAV file here", "Playback starts when you drop the file."
	elseif active.stopping then
		return "square", "Stopping…", "Waiting for playback to stop."
	elseif active.state == "accepted" then
		return "file-music", "Loading audio…", "Preparing your WAV file."
	elseif active.state == "running" then
		return "audio-waveform", "Playing", "Press Esc to stop playback."
	elseif active.state == "failed" then
		return "circle-alert", "Couldn’t play audio", failure(active.code)
	elseif active.state == "unknown" then
		return "unplug", "Player disconnected", "Check playback before trying again."
	end
	local title = if active.state == "completed" then "Playback finished" else "Stopped"
	return "circle-check", title, "Drop another WAV file to play it."
end

-- Static declaration checked by the trusted host before binding the helper.
return mod {
	desktop = {
		commands = {
			{
				id = "audio.play-object",
				title_key = "player.play",
				scope = "app",
				accepts = { kind = "audio", representation = "audio/wav" },
				effect = "preview",
			},
		},
		components = {
			{
				id = "player.transport",
				version = 1,
				title_key = "player.transport",
				size = {
					min_width = 280, min_height = 160,
					default_width = 360, default_height = 180,
					max_width = 640, max_height = 320,
				},
				state_schema = {
					name = "player.transport",
					version = 1,
					fields = { "state", "position", "duration", "sample_rate", "op", "seq" },
				},
				commands = { "pause", "resume", "seek", "stop" },
			},
		},
	},
	window = { size = { width = 640, height = 400 } },
	subscribe = { "provider/desktop" },
	keys = {
		escape = { action = "desktop.cancel", id = "selection" },
		["secondary-space"] = { action = "desktop.transport", command = "toggle" },
		left = { action = "desktop.transport", command = "step-back" },
		right = { action = "desktop.transport", command = "step-forward" },
	},
	init = function(): State
		-- A new generation cannot control the previous generation’s preview.
		return { enabled = false, transport_enabled = false, hidden = false, detached = false }
	end,
	update = function(state: State, msg: any)
		if msg == "transport-closed" then
			state.detached = false
			return
		end
		if type(msg) ~= "table" then return end
		if msg.topic == "provider/desktop" then
			local flags = msg.value
			state.enabled = flags ~= nil and flags.available == true and flags.features.drop_playback == true
			state.transport_enabled = flags ~= nil and flags.available == true and flags.features.transport == true
			if not state.enabled then
				state.playing, state.transport, state.rejected, state.hidden, state.detached = nil, nil, nil, false, false
			end
		elseif state.enabled and type(msg.desktop) == "table" then
			if type(msg.desktop.transport) == "table" then
				update_transport(state, msg.desktop.transport)
			else
				progress(state, msg.desktop)
			end
		elseif state.enabled and msg.action == "desktop.cancel" then
			local current = state.playing
			-- Esc targets the current selection. A queued click belongs to its original preview.
			if current and current.busy and not current.stopping
				and (msg.id == "selection" or msg.id == current.request) then
				current.stopping, state.rejected = true, nil
				return state, { { to = "app:desktop", msg = {
					method = "cancel", request = current.request, op = current.op,
				} } }
			end
		elseif state.enabled and state.transport_enabled and msg.action == "desktop.detach" then
			local t = state.transport
			if t and t.op and (t.state == "playing" or t.state == "paused") then
				state.detached = true
				return state, {
					{ to = "app:window", msg = { open = "transport", closed = "transport-closed" } },
					{ to = "app:desktop", msg = { method = "mount", component = "player.transport", op = t.op, target = "transport" } },
				}
			end
		elseif state.enabled and state.transport_enabled and msg.action == "desktop.transport" then
			local t = state.transport
			if not t or not t.mount then return end
			if msg.command == "visibility" then
				state.hidden = not state.hidden
				return state, { { to = "app:desktop", msg = { method = "visibility", mount = t.mount, visible = not state.hidden } } }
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
	view = function(state: State, app)
		local enabled = app.desktop.available and app.desktop.features.drop_playback == true
		local active = if enabled then state.playing else nil
		local transport = if enabled and app.desktop.features.transport == true then state.transport else nil
		local icon, title, detail = presentation(active)
		if not enabled then
			icon, title, detail = "headphones", "Player", "Select a WAV file in Cabinet and choose Play with Player."
		end
		if transport and active and active.busy and not active.stopping then
			if state.hidden then
				icon, title, detail = "headphones", "Playback controls hidden", "Show controls to see the current position."
			elseif transport.state == "paused" then
				icon, title, detail = "pause", "Paused", "Resume here or in the controls window."
			end
		end
		local problem = active and (active.state == "failed" or active.state == "unknown")
		local show_transport = transport ~= nil and (transport.state == "playing" or transport.state == "paused")
		return ui.column {
			grow = true, surface = "background", style = { padding = 14, gap = 12 },
			ui.column {
				grow = true, align = "center", justify = "center",
				drop = if enabled then { desktop_command = "audio.play-object" } else nil,
				style = {
					radius = 14, padding = 14, gap = 14, border = true,
					border_color = if enabled then "accent/35" else "border",
					background = if enabled then "accent/5" else "muted-foreground/4",
				},
				ui.row {
					width = 64, height = 64, align = "center", justify = "center", shrink = false,
					style = { radius = 32, background = if enabled then "accent/12" else "muted-foreground/8" },
					ui.icon { icon, size = 32, tone = if problem then "warning" elseif enabled then "accent" else "muted" },
				},
				ui.column {
					align = "center", style = { gap = 5 },
					ui.text { title, size = 20, weight = "semibold" },
					ui.text { state.rejected or detail, tone = if state.rejected then "warning" else "muted" },
				},
				if active and active.busy and not show_transport then ui.button {
					"Stop", icon = "square", variant = "outline", disabled = active.stopping,
					tooltip = "Stop playback (Esc)", msg = { action = "desktop.cancel", id = active.request },
				} else nil,
			},
			if show_transport and transport then transport_panel(transport, state.detached, state.hidden) else nil,
		}
	end,
}
