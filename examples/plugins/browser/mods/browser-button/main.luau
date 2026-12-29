-- The button in the line under the chat that opens the page, or puts it away.

local icon_button = use "icon-button"

type State = { window: string?, windows: { string }, asks: number }

return mod<<State>> {
	region = "status-right",
	subscribe = { "simple/chats", "simple/stage" },

	init = function(previous: any)
		return { windows = {}, asks = (previous and previous.asks) or 0 }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "simple/chats" then
			state.window = msg.value and msg.value.window
		elseif msg.topic == "simple/stage" then
			state.windows = msg.value and msg.value.windows or {}
		elseif msg.toggle and state.window then
			state.asks += 1
			return state, { { to = "topic:browser/toggle", msg = { n = state.asks, window = state.window } } }
		end
		return state, nil
	end,

	view = function(state)
		if not state.window then
			return ui.row {}
		end
		local open = table.find(state.windows, state.window) ~= nil
		return icon_button { icon = "globe", size = "small", active = open, tooltip = if open then "Put the browser away" else "Browser, for you and the agent", msg = { toggle = true } }
	end,
}
