-- What the user can do with the chats they ticked in Earlier Chats: a bar
-- under the list, there while they pick.

local icon_button = use "icon-button"

type Props = { count: number, some: boolean?, busy: boolean? }

return component {
	title = "History Picked",
	category = "Simple",
	icon = "list-checks",
	description = "Under Earlier Chats while the user picks some: how many, all or none, and a way to delete them.",
	when = "Simple's `chat-history` only: it hears `picking` (to stop), `pick-all`, `pick-none` and `delete-picked`.",
	props = {
		["count"] = "how many are ticked",
		["some"] = "a search found more than it lists, so \"all\" is only those listed",
		["busy"] = "older chats are still being read, to tick them too",
	},
	styles = {
		[".history-picked"] = { padding = { 8, 12 }, gap = 8, border = "top", border_color = "border", background = "card" },
	},
	example = { count = 3 },

	build = function(props: Props)
		local none = props.count == 0
		return ui.row {
			class = "history-picked",
			shrink = false,
			align = "center",
			icon_button { icon = "x", size = "small", tooltip = "Stop selecting (Esc)", msg = "picking" },
			ui.text { if none then "Select chats" else `{props.count} selected`, weight = "medium", truncate = true },
			props.busy and ui.icon { name = "loader-circle", size = "small", tone = "muted", spin = true },
			ui.spacer(),
			not none and ui.button { "None", small = true, variant = "ghost", msg = "pick-none" },
			ui.button { if props.some then "All Listed" else "All", small = true, variant = "ghost", disabled = props.busy, msg = "pick-all" },
			ui.button { "Delete…", icon = "trash-2", small = true, variant = "danger", disabled = none or props.busy, msg = "delete-picked" },
		}
	end,
}
