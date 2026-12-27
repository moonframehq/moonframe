-- What stands in a video's place while there is none to show: why, and what
-- the user can do about it. It fills the space it gets and changes nothing
-- itself: a button is told to what draws it.

type Action = { label: string, msg: any, icon: string? }
type Props = {
	icon: string?,
	title: string?,
	message: string?,
	actions: { Action }?,
}

return component {
	title = "Clip Notice",
	category = "Feedback",
	icon = "film",
	description = "Why there is no picture where a video should be, with up to two buttons. It fills the space it gets.",
	when = "In the place of a video or a large picture that can't be shown yet. `clip-editor` draws it already. For an empty list or panel use `empty-state`.",
	props = {
		["icon"] = "icon name",
		["title"] = "what is missing, in a few words",
		["message"] = "one or two lines on why or what to do; alone it is a quiet line",
		["actions"] = "buttons, the main one first: { label, msg, icon? }",
	},
	example = { icon = "film", title = "Videos need FFmpeg", message = "A free video tool. It isn't on this Mac yet.", actions = { { label = "Install FFmpeg", icon = "download", msg = "install" }, { label = "Not now", msg = "later" } } },

	build = function(props: Props)
		local buttons: { any } = {}
		for index, action in props.actions or {} do
			-- Under a quiet line, a quiet button.
			local variant = if index > 1 or not props.title then "ghost" else "primary"
			buttons[index] = ui.button { action.label, icon = action.icon :: any, small = props.title == nil, variant = variant, msg = action.msg }
		end
		return ui.column {
			grow = true, align = "center", justify = "center", gap = if props.title then "normal" else "small", padding = "normal",
			props.icon and ui.icon { name = props.icon :: any, tone = "muted" },
			props.title and ui.text { props.title, size = "large", weight = "semibold", wrap = true },
			props.message and ui.text { props.message, size = "small", tone = "muted", wrap = true },
			#buttons > 0 and ui.row { shrink = false, gap = "small", table.unpack(buttons) },
		}
	end,
}
