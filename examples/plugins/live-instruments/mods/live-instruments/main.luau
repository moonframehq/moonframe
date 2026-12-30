local instruments = use "live-instruments"
local session = use "live-instruments-session"

type State = {
	session: number?,
	exposure: number,
	parade: boolean,
	linear: boolean,
	width: number?,
	stats: any,
}

local function request(state: State, message: any)
	return state, { { to = "provider:signalbench", msg = message } }
end

return mod<<State>> {
	region = "activity",
	tab = { title = "Live Instruments", icon = "activity" },
	guarded = true,
	saved = false,

	init = function(previous: State?)
		return { exposure = 1, parade = true, linear = false, width = previous and previous.width }
	end,

	update = function(state: State, msg: any, props: any)
		if not (props and props.shown) or type(msg) ~= "table" then
			return
		end
		local action = msg.instrument
		if action == "start" then
			-- A stale provider publication or late Stop must never own a new run.
			state.session = math.random(1, 0x7fffffff)
			state.stats = nil
			return request(state, { start = state.session, exposure = state.exposure })
		elseif action == "stop" then
			-- Dropping the session sends Stop, just as on unmount.
			state.session, state.stats = nil, nil
		elseif action == "exposure" and type(msg.value) == "number" and msg.value >= 0.25 and msg.value <= 2 then
			if state.exposure == msg.value then
				return
			end
			state.exposure = msg.value
			if state.session then
				return request(state, { session = state.session, exposure = state.exposure })
			end
		elseif action == "parade" then
			state.parade = not state.parade
		elseif action == "linear" then
			state.linear = not state.linear
		elseif msg.measured and type(msg.width) == "number" then
			state.width = msg.width
		elseif state.session and msg.viewer == state.session then
			state.stats = { fps = msg.fps, skipped = msg.skipped, latency = msg.latency, live = msg.live }
		end
	end,

	view = function(state: State, app: any, props: any)
		if not (props and props.shown) or (app.window and app.window.hidden) then
			return ui.icon "activity"
		end
		local run = app.providers and app.providers.signalbench
		local failed = run and run.state == "stopped"
		-- This is the only read that demands the process, after a Start.
		local signal: any = if state.session and not failed then app.signalbench else nil
		local current = type(signal) == "table" and signal.session == state.session
		local live = current and signal.running == true and type(signal.frame) == "number"
			and signal.frame >= 1 and (signal.rate == 8 or signal.rate == 24)
		local waiting = state.session and not current and not failed
		local native = live and app.window and app.window.platform == "macos" and app.capabilities.video
			and not (state.stats and state.stats.live == false)
			and type(signal.ring) == "string" and string.match(signal.ring, "^mfsi_%x%x%x%x%x%x%x%x%x%x%x%x$")
		local note = if failed then "Engine unavailable · Check Python 3.8+ and reload the plugin"
			elseif waiting then "Starting local engine…"
			elseif live and native then (if state.stats and state.stats.live then "Native video" else "Waiting for native video…")
			elseif live then "Portable preview · Native video unavailable"
			elseif current then "Signal stopped · Press Start to resume"
			else "Idle · Local Python 3.8+ required"
		local width = (state.width or (app.window and app.window.width) or 860) - 32
		-- Change the measure message four times per second. No Luau timer,
		-- subscription or redraw loop remains when the activity goes away.
		local drawn = if live then 1 + math.floor((signal.frame - 1) / (signal.rate / 4)) else nil
		return ui.column {
			grow = true, gap = "normal", style = { padding = 16 },
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
			(live or waiting) and session { id = "run", session = state.session, drawn = drawn },
			ui.row {
				align = "center", gap = "normal", shrink = false,
				if live or waiting then ui.button { "Stop", icon = "square", msg = { instrument = "stop" } }
					else ui.button { "Start", icon = "play", variant = "primary", disabled = failed, msg = { instrument = "start" } },
				ui.text { note, size = "small", tone = if failed then "danger" else "muted", wrap = true },
			},
			instruments {
				source = "Synthetic test card", width = width, controls = true,
				parade = state.parade, linear = state.linear, exposure = state.exposure,
				reading = live and signal, stats = native and state.stats,
				provenance = ui.text { if live then "Measured · RGB8" else "No signal", tone = if live then "accent" else "muted", size = "small" },
				video = if native then ui.video { source = signal.ring :: string, stats = { viewer = state.session } } else nil,
			},
		}
	end,
}
