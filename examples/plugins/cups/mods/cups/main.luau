-- The cups you drink today, in the status line: a click adds one. Each is
-- published as an event on `cups/cup`, for any plugin that wants to know.
--
-- An event is kept here until the app says it is on disk, and sent again at
-- the next launch if it never did. Its key makes that safe: the stream takes
-- each key once.

type Cup = { key: string, day: number, count: number }

type State = {
	-- The clock's day the count is of.
	day: number?,
	count: number,
	-- Published, not known to be on disk yet.
	waiting: { Cup },
}

local function publish(cup: Cup): any
	return send "provider:events" {
		publish = "cup",
		key = cup.key,
		id = cup.key,
		data = { day = cup.day, count = cup.count },
	}
end

return mod<<State>> {
	region = "status-right",
	title = "Cups",
	order = 45,
	-- Only its own button adds a cup.
	guarded = true,
	subscribe = { "provider/clock" },

	init = function(previous: any)
		local state = previous or {}
		state.count = state.count or 0
		state.waiting = state.waiting or {}
		local sends = {}
		for _, cup in state.waiting do
			table.insert(sends, publish(cup))
		end
		return state, sends
	end,

	update = function(state, msg)
		if msg == "add" and state.day then
			state.count += 1
			local cup = { key = `{state.day}-{state.count}`, day = state.day, count = state.count }
			table.insert(state.waiting, cup)
			return state, { publish(cup) }
		elseif type(msg) ~= "table" then
			return
		elseif msg.events == "publish" and msg.ok then
			for index, cup in state.waiting do
				if cup.key == msg.id then
					table.remove(state.waiting, index)
					break
				end
			end
		elseif msg.topic == "provider/clock" then
			local day = msg.value and msg.value.day
			if day and day ~= state.day then
				state.day = day
				state.count = 0
			end
		end
	end,

	view = function(state)
		return ui.button {
			icon = "coffee",
			tostring(state.count),
			variant = "ghost",
			small = true,
			tooltip = "Add a cup",
			msg = "add",
		}
	end,
}
