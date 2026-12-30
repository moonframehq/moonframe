-- The clock belongs to the host. It reports minutes, then seconds for the last minute.
local progress = use "progress"
local function display(left: number): string
	if left >= 60 then return `{math.ceil(left / 60)} min` end
	return string.format("0:%02d", left)
end

local function request(id: string, seconds: number?, ends: number?): any
	return { to = "provider:clock", msg = { start = id, seconds = seconds, ends = ends } }
end

return mod<<any>> {
	tab = { title = "Focus", icon = "timer", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		local state = previous or { minutes = 25, rest = false, rounds = 0, left = 1500, label = "", due = "60" }
		local requests = {}
		if state.finish then table.insert(requests, request("interval", nil, state.finish))
		else state.running = false end
		if state.deadline then table.insert(requests, request("deadline", nil, state.deadline)) end
		return state, requests
	end,
	update = function(state, msg)
		if msg.clock == "interval" then
			if msg.error then
				state.error, state.running, state.finish = msg.error, false, nil
			elseif msg.stopped then
				if state.pausing then state.left, state.pausing = math.max(1, msg.left or state.left), false end
			elseif state.running then
				if msg.done then
					if not state.rest then state.rounds += 1 end
					state.rest, state.running, state.finish = not state.rest, false, nil
					state.left = if state.rest then 300 else state.minutes * 60
				elseif msg.left then state.left, state.finish = msg.left, msg.ends end
			end
		elseif msg.clock == "deadline" then
			if msg.error then state.error, state.deadline = msg.error, nil
			elseif msg.done then state.remaining, state.deadline = 0, nil
			elseif not msg.stopped and msg.left then state.remaining, state.deadline = msg.left, msg.ends end
		elseif msg.label then state.label = msg.value
		elseif msg.due then state.due = msg.value
		elseif msg.schedule then
			local minutes = tonumber(state.due)
			if not minutes or minutes < 1 or minutes > 10080 or minutes ~= math.floor(minutes) then
				state.error = "Enter whole minutes from 1 to 10080."
				return
			end
			state.error = nil
			return state, { request("deadline", minutes * 60, nil) }
		elseif msg.cancel then
			state.remaining, state.deadline = nil, nil
			return state, { send "provider:clock" { stop = "deadline" } }
		elseif msg.start then
			state.running, state.error, state.pausing = true, nil, false
			return state, { request("interval", state.left, nil) }
		elseif msg.pause then
			state.running, state.finish, state.pausing = false, nil, true
			return state, { send "provider:clock" { stop = "interval" } }
		elseif msg.skip or msg.reset or msg.minutes then
			if msg.skip then state.rest = not state.rest end
			if msg.minutes then state.minutes, state.rest = msg.minutes, false end
			state.left = if state.rest then 300 else state.minutes * 60
			local stop = state.running
			state.running, state.finish, state.pausing = false, nil, false
			if stop then return state, { send "provider:clock" { stop = "interval" } } end
		end
	end,
	view = function(state, app)
		local length = if state.rest then 300 else state.minutes * 60
		return ui.column { grow = true, scroll = true, padding = "large", align = "center", gap = "large",
			ui.text { if state.rest then "Short break" else "Focus", size = "title" },
			ui.text { display(state.left), size = "display", weight = "semibold" },
			progress { value = math.clamp(1 - state.left / length, 0, 1) },
			ui.row {
				if state.running then ui.button { "Pause", msg = { pause = true } }
				else ui.button { if state.left < length then "Resume" else "Start", disabled = not app.clock, variant = "primary", msg = { start = true } },
				ui.button { "Skip", msg = { skip = true } }, ui.button { "Reset", msg = { reset = true } },
			},
			ui.row { ui.button { "15 min", msg = { minutes = 15 } }, ui.button { "25 min", msg = { minutes = 25 } }, ui.button { "45 min", msg = { minutes = 45 } } },
			ui.text { `{state.rounds} rounds completed`, tone = "muted" },
			ui.column { max_width = 420,
				ui.text { "Next deadline", weight = "semibold" },
				ui.input { id = "label", placeholder = "Deadline name", value = state.label, change = { label = true } },
				ui.text { "Minutes from now", size = "small" },
				ui.input { id = "due", value = state.due, change = { due = true } },
				ui.button { "Set countdown", msg = { schedule = true }, disabled = not app.clock },
				state.remaining and ui.text { if state.remaining == 0 then "Due now" else `Due in {display(state.remaining)}` },
				state.remaining and ui.button { "Clear countdown", msg = { cancel = true } },
				not app.clock and ui.text { "Clock unavailable · you can still plan intervals.", tone = "muted" },
				state.error and ui.text { state.error, tone = "danger" },
			},
		}
	end,
}
