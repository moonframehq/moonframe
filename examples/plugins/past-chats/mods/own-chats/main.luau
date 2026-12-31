-- The window of the example "Find any chat you had" (examples/own-chats): the
-- user's own chats, as `chats-window` shows them in any chat's window. It is a
-- mod of the app because an example's own window runs confined, and could show
-- none. Nothing is asked for until the example is opened.

local BRIEF = [==[- `use "chats-window"`: { id, days? = 7, from? = "2026-12-01", to?, words?, project?, look? = "console" | "comfortable" }. Every chat the user had with an agent, live: theirs in this app, and those Claude Code, Codex, Copilot, Gemini, OpenCode and Pi keep on this computer, read where they are. For "show me a table of this week's chats", "find the chat about the login bug", "what did I ask Codex": build it straight away, without asking first and without looking for their chats yourself. `days` counts back from today (1, 7 or 30; 0 for every chat), or give `from` and `to`; `words` starts a search of what was said. It asks for them itself, counts each day or month, searches, filters, and shows a chat to read: write no chats in the file. The window is told nothing of them. `look` is how dense it is and has no button, so tell them they can ask, and suggest it as a next message, the one it isn't: "Make it comfortable" or "Make it compact" ("console"). Use `tab = { title = "Chats", icon = "messages-square", props = { chat = "right", width = 340 } }`.]==]

type State = { look: string }

return mod<<State>> {
	title = "Your Chats",
	guarded = true,
	tab = { title = "Your Chats", icon = "messages-square", props = { chat = "right", width = 340 } },
	-- What the example's conversation says next (components/example-chat).
	subscribe = { "simple/example" },

	init = function(previous: State?, props: any?)
		local state = previous or { look = "console" }
		if props == nil then
			return state, { { to = "app:brief", msg = { text = BRIEF, window = true } } }
		end
		return state
	end,

	update = function(state: State, msg: any)
		if type(msg) == "table" and msg.topic == "simple/example" and msg.value and msg.value.id == "own-chats" then
			state.look = (msg.value.set and msg.value.set.look) or "console"
		end
		return state
	end,

	view = function(state: State, _: any, props: any)
		-- Only the one the shell shows beside the example.
		if not (props and props.shown) then
			return ui.column {}
		end
		local chats_window = use "chats-window"
		return chats_window { id = "own", days = 0, look = state.look }
	end,
}
