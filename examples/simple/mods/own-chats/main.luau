-- The window of the example "Find any chat you had" (examples/own-chats): the
-- user's own chats, as `chats-window` shows them in any chat's window. It is a
-- mod of the app because an example's own window runs confined, and could show
-- none. Nothing is asked for until the example is opened.

local chats_window = use "chats-window"

type State = { look: string }

return mod {
	title = "Your Chats",
	guarded = true,
	tab = { title = "Your Chats", icon = "messages-square", props = { chat = "right", width = 340 } },
	-- What the example's conversation says next (components/example-chat).
	subscribe = { "simple/example" },

	init = function(previous: State?)
		return previous or { look = "console" }
	end,

	update = function(state: State, msg: any)
		if type(msg) == "table" and msg.topic == "simple/example" and msg.value and msg.value.id == "own-chats" then
			state.look = (msg.value.set and msg.value.set.look) or "console"
		end
		return state
	end,

	view = function(state: State, _: any, props: any)
		-- Only the one the shell shows beside the example.
		return if props and props.shown then chats_window { id = "own", days = 0, look = state.look } else ui.column {}
	end,
}
