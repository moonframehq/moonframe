-- Passes a plugin's chat requests on for Simple's shell (`app/suggested`,
-- `app/keep-chat`, `app/keepers`, `app/poke-chat`) and publishes poke results
-- on `simple/poked`. It draws nothing.

local function step(state: any, msg: any, close_history: (any) -> { any }?): { any }?
	if msg.topic == "app/suggested" then
		local last = state.suggested
		-- Its box shows: a copy, an example or an app of the bar may be over it.
		state.copy, state.example, state.home, state.app = nil, nil, nil, nil
		state.suggested = { n = (if last then last.n else 0) + 1, seat = state.current or state.last + 1, text = msg.value.text, by = msg.value.by } :: any
		return close_history(state)
	elseif msg.topic == "app/keep-chat" or msg.topic == "app/keepers" then
		return { { to = "provider:chat", msg = if msg.topic == "app/keepers" then { keep_only = msg.value } else { keep_chat = msg.value.chat, on = msg.value.on, by = msg.value.by } } }
	elseif msg.topic == "app/poke-chat" then
		return { { to = "provider:chat", msg = { poke = msg.value.chat, text = msg.value.text, by = msg.value.by, id = { chat = msg.value.chat, by = msg.value.by, key = msg.value.key } } } }
	elseif msg.action == "poke" then
		-- For the plugin that asked. `n`: a topic keeps its last value.
		state.poked = (state.poked or 0) + 1
		local asked: any = msg.reply
		return { { to = "topic:simple/poked", msg = { n = state.poked, chat = asked.chat, by = asked.by, key = asked.key, ok = msg.ok, error = msg.error } } }
	end
	return nil
end

local all = { step = step }

return component {
	title = "Plugin Chats",
	category = "Simple",
	icon = "messages-square",
	description = "Forwards plugins' chat keep and poke requests to the chat provider; it draws nothing.",
	when = "Simple's shell only.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "Forwards plugin chat requests", tone = "muted" }
	end,
}
