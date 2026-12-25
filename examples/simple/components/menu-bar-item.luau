-- Simple's item in the macOS menu bar, by the clock: a new chat window from
-- whichever app is in front. The shell draws it while the user wants it
-- (Settings, Chats); the item goes once no window of the app draws it. It has
-- nothing of its own in the window.

type State = { hidden: boolean }

local ITEM = {
	symbol = "plus.bubble",
	tooltip = "Simple",
	items = {
		{ label = "New Chat Window", msg = "new-window" },
		{ label = "Show Simple", msg = "show" },
	},
}

return component {
	title = "Menu Bar Item",
	category = "Simple",
	icon = "app-window",
	description = "Simple's item in the macOS menu bar, whose menu opens a new chat window or brings Simple forward.",
	when = "Simple's shell only: it hears `new` when its window, closed but kept, is to show a new chat.",
	props = {},
	example = {},

	subscribe = { "app/window" },

	init = function(previous: any)
		-- Asked again at each start: the item ends with the app.
		return { hidden = previous ~= nil and previous.hidden == true } :: State, { { to = "app:status-item", msg = ITEM } }
	end,

	update = function(state: State, msg: any)
		if type(msg) == "table" and msg.topic == "app/window" then
			state.hidden = msg.value.hidden == true
		elseif msg == "show" then
			return state, { { to = "app:command", msg = "activate" } }
		elseif msg == "new-window" then
			if state.hidden then
				-- The last window, closed: New Window brings that one back, on
				-- the chat it had.
				return state, { { to = "parent", msg = "new" }, { to = "app:command", msg = "activate" } }
			end
			return state, { { to = "app:command", msg = "new-window" } }
		end
		return state
	end,

	build = function()
		return ui.row { width = 0, shrink = false }
	end,
}
