-- A focus timer in the status line: work, then a break, each as long as you
-- like. A click opens it; it tells you when the time is up, whatever app is
-- in front.
--
-- Mods have no clock. The app's own (`provider:clock`) keeps the time and
-- says what is left each minute, then each second of the last one, so
-- nothing is drawn between those.

local segmented = use "segmented"

-- The timer's name at the clock.
local TIMER = "focus"

type Phase = "work" | "rest"

type State = {
	open: boolean,
	phase: Phase,
	-- "running" needs `ends` (unix seconds); "paused" needs `left`.
	status: "idle" | "running" | "paused",
	left: number,
	ends: number?,
	minutes: { [Phase]: number },
	-- How long the phase begun last is, in minutes: `minutes` may change
	-- while it runs.
	length: number?,
	-- Work finished on `day` (the clock's), to count the day's.
	finished: number,
	day: number?,
}

local LENGTHS: { [Phase]: { number } } = {
	work = { 15, 25, 45, 60 },
	rest = { 5, 10, 15, 30 },
}

local NAMES: { [Phase]: string } = { work = "Focus", rest = "Break" }

-- What the settings page (`focus-timer-settings`) shows; kept by the app.
local function lengths_now(state: State): any
	return { to = "topic:focus-timer/lengths", msg = { work = state.minutes.work, rest = state.minutes.rest } }
end

local function shown(left: number): string
	return if left > 60 then `{math.ceil(left / 60)} min` else `{math.ceil(left)} s`
end

local function begin(state: State, seconds: number)
	state.status = "running"
	state.left = seconds
	state.ends = nil
	return state, { send "provider:clock" { start = TIMER, seconds = seconds } }
end

-- Back to the start of `phase`.
local function rest_at(state: State, phase: Phase)
	state.phase = phase
	state.status = "idle"
	state.left = state.minutes[phase] * 60
	state.ends = nil
end

return mod<<State>> {
	region = "status-right",
	title = "Focus Timer",
	order = 40,

	styles = {
		[".focus-timer"] = { padding = { 2, 6 }, gap = 5, radius = 6, color = "muted-foreground" },
		[".focus-timer:hover"] = { background = "list-hover" },
		[".focus-timer-on"] = { color = "accent" },
		-- Not the status line's own color.
		[".focus-timer-sheet"] = { color = "foreground" },
		[".focus-timer-left"] = { size = 34, weight = "light" },
		[".focus-timer-note"] = { size = "small", color = "muted-foreground" },
	},

	init = function(previous: any)
		local state = previous or {}
		state.open = false
		state.minutes = state.minutes or { work = 25, rest = 5 }
		state.phase = state.phase or "work"
		state.status = state.status or "idle"
		state.finished = state.finished or 0
		state.left = state.left or state.minutes[state.phase] * 60
		if state.status == "running" then
			-- The clock forgets as the app quits: it takes the same end again,
			-- or says at once that it has passed.
			if state.ends then
				return state, { send "provider:clock" { start = TIMER, ends = state.ends }, lengths_now(state) }
			end
			state.status = "paused"
		end
		return state, { lengths_now(state) }
	end,

	update = function(state, msg, _props)
		if msg == "toggle" then
			state.open = not state.open
		elseif msg == "close" then
			state.open = false
		elseif msg == "start" then
			if state.status == "idle" then
				state.length = state.minutes[state.phase]
			end
			return begin(state, state.left)
		elseif msg == "pause" and state.status == "running" then
			state.status = "paused"
			return state, { send "provider:clock" { stop = TIMER } }
		elseif msg == "reset" or msg == "skip" then
			local other: Phase = if state.phase == "work" then "rest" else "work"
			rest_at(state, if msg == "skip" then other else state.phase)
			return state, { send "provider:clock" { stop = TIMER } }
		elseif type(msg) ~= "table" then
			return
		elseif msg.minutes then
			-- The settings page names the phase; the sheet sets the one shown.
			local phase: Phase = if msg.phase == "work" or msg.phase == "rest" then msg.phase else state.phase
			local minutes = tonumber(msg.minutes)
			if minutes and minutes >= 1 and minutes <= 180 and (msg.phase or state.status == "idle") then
				state.minutes[phase] = math.floor(minutes)
				if state.status == "idle" and phase == state.phase then
					state.left = state.minutes[phase] * 60
				end
				return state, { lengths_now(state) }
			end
		elseif msg.clock == TIMER then
			if msg.stopped then
				-- To the second, for a pause.
				if state.status == "paused" then
					state.left = math.max(msg.left or state.left, 1)
				end
			elseif msg.error then
				state.status = "paused"
			elseif state.status ~= "running" then
				-- Said before the stop reached it.
				return
			elseif msg.done then
				local worked = state.phase == "work"
				if worked then
					state.finished += 1
				end
				rest_at(state, if worked then "rest" else "work")
				-- One that ended while the app was closed is old news.
				if (msg.late or 0) < 120 then
					return state, {
						{
							to = "app:notify",
							msg = {
								id = "focus-timer",
								title = if worked then "Time for a break" else "Break over",
								body = if worked then `{state.length or state.minutes.work} minutes of focus done.` else "Ready for the next one?",
							},
						},
					}
				end
			elseif msg.left then
				state.left = msg.left
				state.ends = msg.ends
			end
		elseif msg.topic == "provider/clock" then
			-- A new day counts from nothing.
			local day = msg.value and msg.value.day
			if day and day ~= state.day then
				state.finished = 0
				state.day = day
			end
		end
	end,

	subscribe = { "provider/clock" },

	view = function(state, app)
		-- An older Moonframe has no clock.
		if not app.clock then
			return ui.row {}
		end
		local on = state.status ~= "idle"
		local lengths: { any } = {}
		for _, minutes in LENGTHS[state.phase] do
			table.insert(lengths, { id = tostring(minutes), label = `{minutes}` })
		end
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "top",
			align = "end",
			width = 248,
			ui.row {
				class = if state.status == "running" then { "focus-timer", "focus-timer-on" } else "focus-timer",
				align = "center",
				msg = "toggle",
				tooltip = if state.open then nil else "Focus Timer",
				ui.icon { name = if state.phase == "rest" then "coffee" elseif state.status == "paused" then "pause" else "timer", size = "small" },
				ui.text { if on then shown(state.left) else NAMES[state.phase], size = "small" },
			},
			content = ui.column {
				class = "focus-timer-sheet",
				gap = "normal",
				align = "center",
				ui.text { NAMES[state.phase], weight = "semibold" },
				ui.text { shown(state.left), class = "focus-timer-left" },
				state.status == "idle" and segmented {
					options = lengths,
					selected = tostring(state.minutes[state.phase]),
					event = "minutes",
				},
				ui.row {
					gap = "small",
					if state.status == "running"
						then ui.button { "Pause", icon = "pause", msg = "pause" }
						else ui.button { if on then "Resume" else "Start", icon = "play", variant = "primary", msg = "start" },
					on and ui.button { "Reset", variant = "ghost", msg = "reset" },
					ui.button { if state.phase == "work" then "Break" else "Focus", icon = "skip-forward", variant = "ghost", msg = "skip" },
				},
				state.finished > 0 and ui.text { `{state.finished} done today`, class = "focus-timer-note" },
			},
		}
	end,
}
