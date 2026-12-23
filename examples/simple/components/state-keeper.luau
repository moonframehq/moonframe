-- Hands the chat provider what a chat's window keeps and how it looks, for
-- the version it is now (crates/moonframe-chat/src/versions.rs), as it is
-- drawn: the shell gives it another `id` as a version comes and as the agent
-- starts on the next, so going back brings the ticks of then. It draws nothing.

type Props = { id: string?, chat: string, mod: string, version: string }

return component {
	title = "State Keeper",
	category = "Simple",
	icon = "bookmark",
	description = "Keeps what a window holds with its version, once as it is drawn.",
	when = "Simple's shell only: only a shell may read what a window keeps.",
	props = {
		["chat"] = "the `app.chat` chat",
		["mod"] = "its window's mod",
		["version"] = "the version it is now",
	},
	example = { id = "example", chat = "example", mod = "window-1", version = "1" },

	-- Each time, and not once for good: the same version may come again.
	init = function(_: any, props: Props)
		return {}, { { to = "app:window-state", msg = { mod = props.mod, id = "shown", sketch = true, reply = { kept = props.version } } } }
	end,

	update = function(state, msg: any, props: Props)
		if type(msg) == "table" and msg.kept then
			return state, { { to = "provider:chat", msg = { keep_state = props.chat, version = msg.kept, state = msg.state, sketch = msg.sketch } } }
		end
		return state
	end,

	build = function()
		return ui.row { width = 0, shrink = false }
	end,
}
