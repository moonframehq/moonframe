-- Tells new chats how to read the user's calendars and show `calendar-window`.

local AVAILABLE = [==[- `use "calendar-window"`: { id, view? = "day" | "week" | "month" }. The user's own calendar, live. It fetches the events itself: write none in the file. The app asks them before it shows any.
When their schedule matters (what is on this week, when they are free, planning around it), call the tool `calendar_events`: it also says what time it is. The first time, the app and macOS ask them. If they say no, ask them what you need to know instead. You can't add or change events: say so, and give them what to type.
For another look at it, a window of yours sends `{ to = "provider:calendars", msg = { show = { view = "week", at = 0 } } }` from `init` (`view` "day", "week" or "month"; `at` how many of those from now), and its `update` hears `{ calendar = { state, title, days | weeks, events = { { id, day, start, finish, title, time, all_day, calendar, color, place?, people?, url? } } } }` then, and again when they change. `state` is "ready", "asking", "refused" or "unavailable" (with `error`): show each. `start` and `finish` are hours, as `week-calendar` takes them. Never copy their events into the file, nor put them in a web address.]==]

local UNAVAILABLE = [==[You can't read their calendar here: ask them, and don't use `calendar-window`.]==]

type State = { available: boolean }

local function tell(available: boolean): { any }
	return { { to = "app:brief", msg = { text = if available then AVAILABLE else UNAVAILABLE, window = true } } }
end

return mod<<State>> {
	title = "Calendars",
	guarded = true,
	subscribe = { "provider/calendars" },

	init = function()
		return { available = false }, tell(false)
	end,

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "provider/calendars" then
			local available = type(msg.value) == "table" and msg.value.available == true
			if available ~= state.available then
				state.available = available
				return state, tell(available)
			end
		end
		return state, nil
	end,

	view = function()
		return ui.row {}
	end,
}
