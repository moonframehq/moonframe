-- Only the mounted activity owns the native session. Private snapshots and
-- picker answers never become mod state, topics, agent context or chat data.
local presence = use "audio-studio-presence"
local console = use "audio-studio-console"

type State = {
	covered: boolean?,
	hidden: boolean?,
	narrow: boolean?,
	menu: string?,
	confirm: boolean?,
	pending: string?,
}

local audio: any = nil
local problem: string? = nil
local picker: string? = nil
-- Guarded mods still hear provider replies. A bare "record" from one of
-- those must never open the microphone. Only the current button has its key.
local function key(): string
	return string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
end
local record_key = key()

local function send(state: State, message: any): (State, { any })
	return state, { { to = "provider:audio", msg = message } }
end

local function choose(state: State, kind: string): (State, { any })
	local save = kind == "save"
	picker = key()
	state.confirm, state.pending = nil, kind
	problem = nil
	return state, { { to = "app:pick", msg = {
		kind = kind, types = if save then nil else { "wav" }, prompt = if save then "Save WAV" else "Open WAV",
		name = if save then audio.file_name or "Recording.wav" else nil,
		reply = { picked = picker },
	} } }
end

local function answer(state: State, msg: any): ...any
	if not picker or picker ~= msg.picked then
		return
	end
	local kind = state.pending
	picker = nil
	if msg.cancelled or msg.error then
		state.pending, problem = nil, msg.error
		return
	end
	local path = if kind == "save" then msg.path else msg.paths and msg.paths[1]
	if type(path) ~= "string" or not string.match(string.lower(path), "%.wav$") then
		state.pending, problem = nil, "Choose a file with the .wav extension."
		return
	end
	return send(state, { action = kind, path = path })
end

return mod {
	region = "activity",
	tab = { title = "Audio Studio", icon = "audio-waveform" },
	guarded = true,
	saved = false,
	subscribe = { "app/window", "simple/app-chat-shown" },

	init = function(): State
		audio, picker, problem = nil, nil, nil
		return {}
	end,

	update = function(state: State, msg: any, props: any)
		if not (props and props.shown) then
			return
		end
		local event = if type(msg) == "table" then msg else {}
		if event.topic == "app/window" then
			state.hidden = event.value.hidden
			if state.hidden then
				audio, picker, problem = nil, nil, nil
			end
			return
		elseif event.topic == "simple/app-chat-shown" then
			local value = event.value
			if type(value) == "table" and value.app == "audio-studio" then
				state.covered = value.show == "full"
				if state.covered then
					audio, picker, problem = nil, nil, nil
				end
			end
			return
		end
		if state.covered or state.hidden then
			return
		end
		if msg == "studio-shown" or msg == "reconnect" then
			record_key = key()
			audio, picker, problem = nil, nil, nil
			state.pending, state.menu, state.confirm = nil, nil, nil
			return send(state, "subscribe")
		elseif event.measured then
			state.narrow = event.width < 580
			return
		elseif event.event == "audio" then
			audio = event
			problem = event.error
			if event.confirm_visible and event.state ~= "idle" then
				return send(state, "visible")
			end
			return
		elseif event.reply then
			if not picker and state.pending == event.action then
				state.pending = nil
			end
			if event.ok == false then
				problem = event.error or "Audio device unavailable"
			end
			return
		elseif event.picked then
			return answer(state, event)
		end
		if not audio then
			return
		end

		-- Stop is always reachable, including during the system mic prompt.
		if msg == "stop" and (audio.state ~= "idle" or state.pending == "record" or state.pending == "play") then
			state.pending = "stop"
			return send(state, "stop")
		end
		if state.pending then
			return
		end
		if msg == "pause" and audio.state == "playing" then
			return send(state, "pause")
		end
		if audio.state ~= "idle" then
			return
		end

		local selected = audio.selection ~= nil
		local loaded = audio.duration > 0
		if state.confirm then
			if msg == "discard" then
				return choose(state, "open")
			elseif msg == "cancel" then
				state.confirm = nil
			end
			return
		end
		if msg == "open" then
			if audio.edited then
				state.confirm = true
				return
			end
			return choose(state, "open")
		elseif msg == "save" and loaded then
			return choose(state, "save")
		elseif event.record == record_key then
			record_key = key()
			state.menu, state.pending, problem = nil, "record", nil
			return send(state, "record")
		elseif msg == "play" and loaded then
			state.menu, state.pending, problem = nil, "play", nil
			return send(state, "play")
		elseif msg == "inputs" then
			state.menu = if state.menu == "inputs" then nil else "inputs"
			if state.menu then
				return send(state, "refresh-devices")
			end
		elseif msg == "dismiss" then
			state.menu = nil
		elseif event.device and state.menu == "inputs" then
			state.menu = nil
			return send(state, { action = "set-input", id = event.device })
		elseif (msg == "undo" and audio.can_undo) or (msg == "redo" and audio.can_redo)
			or (selected and (msg == "crop" or msg == "delete" or msg == "clear-selection")) then
			return send(state, msg)
		elseif not loaded then
			return
		elseif msg == "zoom-in" or msg == "zoom-out" or msg == "zoom-fit" or msg == "toggle-loop" then
			return send(state, msg)
		elseif msg == "rewind" or msg == "end" then
			return send(state, { action = "seek", seconds = if msg == "end" then audio.duration else 0, clear_selection = true })
		elseif event.msg == "seek" then
			return send(state, { action = "seek", seconds = event.seconds, clear_selection = true })
		elseif event.msg == "select" and event.phase == "up" then
			-- The editor draws the live drag. Commit just the final selection.
			return send(state, { action = "select", start = event.start, ["end"] = event["end"] })
		elseif event.msg == "zoom" then
			return send(state, { action = "zoom", factor = event.factor, anchor = event.anchor })
		elseif event.msg == "pan" then
			return send(state, { action = "set-view", start = event.view_start, ["end"] = event.view_end })
		end
	end,

	view = function(state: State, app, props: any)
		if not (props and props.shown) or state.covered or app.window.hidden then
			return ui.icon "audio-waveform"
		end
		return ui.column {
			grow = true, gap = "none",
			presence { id = "screen" },
			ui.row { float = { left = 0, right = 0, top = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
			if audio then console { audio = audio, state = state, problem = problem, record = { record = record_key } }
			else ui.column {
				grow = true, align = "center", justify = "center",
				ui.icon { "audio-waveform", size = 32, tone = "muted" },
				ui.text { problem or "Waiting for the native audio provider…", tone = "muted", wrap = true },
				ui.button { "Reconnect", msg = "reconnect", variant = "outline" },
			},
		}
	end,
}
