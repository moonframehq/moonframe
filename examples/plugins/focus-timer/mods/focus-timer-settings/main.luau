-- Focus Timer's page in Settings. The timer keeps the lengths and says them
-- on a topic; this shows them, and tells it what to change.

local number_field = use "number-field"
local settings_row = use "settings-row"

type State = { work: number, rest: number }

return mod<<State>> {
	region = "settings",
	title = "Focus Timer",
	subscribe = { "focus-timer/lengths" },
	styles = { [".focus-settings"] = { padding = { 12, 24 }, gap = 0 } },

	init = function(previous: any)
		return previous or { work = 25, rest = 5 }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "focus-timer/lengths" and msg.value then
			state.work = msg.value.work
			state.rest = msg.value.rest
		elseif msg.length then
			return state, { { to = "focus-timer", msg = { phase = msg.length, minutes = msg.value } } }
		end
	end,

	view = function(state)
		local function length(phase: string, title: string, description: string, value: number)
			return settings_row {
				title = title,
				description = description,
				number_field { id = phase, value = value, min = 1, max = 180, unit = "min", buttons = true, change = { length = phase } },
			}
		end
		return ui.column {
			class = "focus-settings",
			grow = true,
			scroll = true,
			length("work", "Focus", "How long you work before a break.", state.work),
			length("rest", "Break", "How long you rest after it.", state.rest),
		}
	end,
}
