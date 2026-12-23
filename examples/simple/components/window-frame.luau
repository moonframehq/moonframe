-- Shows one chat's window, the mod its agent wrote, and asks once for the
-- room it needs: a chat opens small, and a map or an editor needs more.

type Props = { id: string?, mod: string, width: number, height: number, small: boolean? }

return component {
	title = "Window Frame",
	category = "Simple",
	icon = "app-window",
	description = "One chat's window beside the chat; the app's window grows as it first shows.",
	when = "Simple's shell only.",
	props = {
		["mod"] = "the mod to show",
		["width"] = "how wide the app's window grows, at least",
		["height"] = "how high it grows, at least",
		["small"] = "leave the app's window the size it is",
	},
	example = { id = "example", mod = "chat", width = 1180, height = 760, small = true },

	init = function(previous: any, props: Props)
		-- Once: the app's window reopens as large as it was, and keeps the
		-- size the user gives it. The shell gives another `id` to ask again.
		if previous then
			return previous
		end
		local state = { asked = true }
		if props.small then
			return state
		end
		return state, { { to = "app:grow", msg = { width = props.width, height = props.height } } }
	end,

	update = function(state)
		return state
	end,

	build = function(props: Props)
		-- An instance, so its `init` runs as it is shown, not at launch.
		return ui.column { grow = true, gap = "none", ui.mount { props.mod, id = "shown", props = { shown = true } } }
	end,
}
