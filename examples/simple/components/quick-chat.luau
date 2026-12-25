-- A new chat window from whichever app is in front: from Simple's item in the
-- macOS menu bar, or by a shortcut the whole system hears. The shell draws one
-- of these for each the user wants (Settings, General), and what it asked of
-- the system ends once no window of the app draws it. It has nothing of its own
-- in the window.

type Props = { id: string?, keys: string? }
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
	title = "Quick Chat",
	category = "Simple",
	icon = "app-window",
	description = "Opens a new chat window from any app: Simple's item in the macOS menu bar, or a system-wide shortcut.",
	when = "Simple's shell only: it hears `new` when its window, closed but kept, is to show a new chat.",
	props = {
		["id"] = "another for another shortcut: it is asked for once",
		["keys"] = "the shortcut, such as \"ctrl-alt-n\"; the menu bar item without",
	},
	example = {},

	subscribe = { "app/window" },

	init = function(previous: any, props: Props)
		-- Asked again at each start: the system forgets it with the app.
		local ask: any = if props.keys then { to = "app:hotkey", msg = { keys = props.keys, msg = "new-window" } } else { to = "app:status-item", msg = ITEM }
		return { hidden = previous ~= nil and previous.hidden == true } :: State, { ask }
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
