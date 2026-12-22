-- A separate native window. Only the shell can request a new mount.
type State = { generation: number, ticket: number?, op: string?, title: string?, sound: any, hidden: boolean }

local function control(command: string, step: number?, displayed: any?): any
	return { action = "desktop.controls", command = command, step = step,
		displayed_mount = displayed and displayed.mount, revision = displayed and displayed.revision }
end

local function time(frame: number, rate: number): string
	local seconds = math.floor(frame / math.max(rate, 1))
	return string.format("%d:%02d", math.floor(seconds / 60), seconds % 60)
end

return mod<<State>> {
	title = "Listening Room · Controls",
	window = { size = { width = 380, height = 182 }, min_size = { width = 350, height = 178 } },
	keys = {
		["secondary-shift-d"] = control("close"), escape = control("close"),
		["secondary-shift-p"] = control("toggle"),
		left = control("seek", -5), right = control("seek", 5),
		["secondary-shift-h"] = control("visibility"),
	},
	init = function(previous: State?, _, restored: boolean): ...any
		local state: State = { generation = 0, hidden = false, sound = nil }
		-- Keep only the open window's identity. Never reuse a mount or its revision.
		if previous and not restored and previous.ticket and previous.op then
			state.ticket, state.op, state.title = previous.ticket, previous.op, previous.title
			state.hidden = previous.hidden
			state.generation = (previous.generation or 0) + 1
			return state, { { to = "provider:workbench", msg = {
				action = "reconnect", version = 1, op = state.op, ticket = state.ticket, generation = state.generation,
			} } }
		end
		return state
	end,
	update = function(state: State, msg: any): ...any
		if type(msg) ~= "table" then return end
		if msg.ended and msg.ended == state.ticket and msg.op == state.op then
			state.op, state.sound, state.title = nil, nil, nil
			return
		elseif type(msg.start) == "number" and msg.start > (state.ticket or 0) then
			state.generation = 0
			state.ticket, state.op, state.title = msg.start, msg.op, msg.title
			state.hidden, state.sound = false, nil
			return
		end
		local t = state.sound
		if msg.mount then
			if not state.op or msg.generation ~= state.generation or msg.ticket ~= state.ticket
				or msg.op ~= state.op or msg.version ~= 1 or type(msg.revision) ~= "string" then return end
			if t and (t.mount ~= msg.mount or #msg.revision < #t.revision
				or (#msg.revision == #t.revision and msg.revision <= t.revision)) then return end
			state.sound = msg
			return
		end
		if msg.action ~= "desktop.controls" then return end
		local command = msg.command
		if command == "close" then
			return state, { { to = "app:window", msg = { close = "controls" } } }
		end
		if not t or (not t.state and command ~= "visibility") then return end
		local request: any = { mount = t.mount, op = t.op, version = t.version, revision = t.revision }
		if command == "visibility" then
			state.hidden = not state.hidden
			request.visible = not state.hidden
		elseif state.hidden then return
		elseif command == "toggle" then
			command = if t.state == "playing" then "pause" else "resume"
		elseif command == "seek" then
			if msg.phase == "move" or (msg.displayed_mount and msg.displayed_mount ~= t.mount) then return end
			request.revision = msg.revision or t.revision
			local frame = if msg.step then t.position + msg.step * t.sample_rate else msg.value
			if type(frame) ~= "number" then return end
			request.frame = math.clamp(math.floor(frame + 0.5), 0, t.duration)
		else return end
		request.action = command
		return state, { { to = "provider:workbench", msg = request } }
	end,
	view = function(state: State)
		local t = state.sound
		local playing = t and t.state == "playing"
		return ui.column {
			grow = true, justify = "center", style = { padding = 15, gap = 12, background = "background" },
			ui.row { align = "center", gap = "small",
				ui.icon { "audio-lines", tone = "accent" },
				ui.text { state.title or "Player", weight = "semibold", truncate = true },
				ui.spacer(),
				ui.button { if state.hidden then "Show" else "Hide", small = true, variant = "ghost",
					disabled = not t, msg = control("visibility") },
				ui.button { "Close", small = true, variant = "ghost", msg = control("close"), tooltip = "Close controls and keep listening" },
			},
			if state.hidden or not t or not t.state then
				ui.text { if state.hidden then "Controls hidden" else "Connecting to Player…", tone = "muted" }
			else ui.column { gap = "small",
				ui.row { align = "center", gap = "small",
					ui.text { time(t.position, t.sample_rate), size = "small" },
					ui.row { width = 222, height = 18, align = "center", cursor = "pointer",
						pointer = control("seek"), range = { min = 0, max = math.max(1, t.duration), step = 1, value = math.max(0, t.position) },
						ui.row { width = 222, height = 5, style = { background = "accent/20", radius = 3 },
							ui.row { width = math.floor(222 * t.position / math.max(1, t.duration)), height = 5,
								style = { background = "accent", radius = 3 } },
						},
					},
					ui.text { time(t.duration, t.sample_rate), size = "small", tone = "muted" },
				},
				ui.row { align = "center", gap = "small",
					ui.button { "−5s", small = true, variant = "outline", msg = control("seek", -5, t) },
					ui.button { if playing then "Pause" else "Resume", small = true, msg = control("toggle") },
					ui.button { "+5s", small = true, variant = "outline", msg = control("seek", 5, t) },
					ui.spacer(), ui.button { "Reattach", small = true, variant = "ghost", msg = control("close") },
				},
			},
		}
	end,
}
