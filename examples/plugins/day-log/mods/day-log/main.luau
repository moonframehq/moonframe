-- What another plugin says happened, written down: it follows the stream
-- `cups/cup`, which the Cups plugin publishes. This one needs nothing from
-- Cups but the stream's name and what its README says is in it.
--
-- Events come one at a time, each until it is acknowledged, those from while
-- this plugin was off too.

local empty_state = use "empty-state"

local STREAM = "cups/cup"
-- Lines kept.
local MOST = 100

type State = {
	lines: { string },
	-- The last event written down: one may come twice.
	last: number,
	missed: number,
}

local function written(data: any): string
	-- Another author's plugin: what it sends may not be what it says.
	if type(data) ~= "table" or type(data.count) ~= "number" then
		return "Something else"
	end
	return `Cup {data.count}`
end

return mod<<State>> {
	region = "right",
	title = "Day Log",
	tab = { title = "Day Log", icon = "scroll-text" },
	-- Only the app tells it of events, not another mod in its name.
	guarded = true,

	init = function(previous: any)
		local state = previous or {}
		state.lines = state.lines or {}
		state.last = state.last or 0
		state.missed = state.missed or 0
		-- At each launch. The first time, also what was published before.
		return state, { send "provider:events" { follow = STREAM, from = "start" } }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" or type(msg.event) ~= "table" then
			return
		end
		local event: any = msg.event
		if event.stream ~= STREAM then
			return
		end
		if event.seq > state.last then
			state.last = event.seq
			state.missed += event.missed or 0
			table.insert(state.lines, 1, `{written(event.data)}, says {event.by}`)
			if #state.lines > MOST then
				table.remove(state.lines)
			end
		end
		return state, { send "provider:events" { ack = STREAM, seq = event.seq } }
	end,

	view = function(state)
		if #state.lines == 0 then
			return empty_state { icon = "scroll-text", title = "Nothing yet", message = "What Cups counts is written here." }
		end
		local rows: { any } = {}
		for _, line in state.lines do
			table.insert(rows, ui.text { line, truncate = true })
		end
		if state.missed > 0 then
			table.insert(rows, ui.text { `{state.missed} more were too old to read`, tone = "muted" })
		end
		return ui.column { grow = true, scroll = true, gap = "small", style = { padding = { 12, 16 } }, table.unpack(rows) }
	end,
}
