-- A chat someone sent, in Earlier Chats.

local icon_button = use "icon-button"

type Props = { copy: any, selected: boolean? }

return component {
	title = "Copy Row",
	category = "Simple",
	icon = "inbox",
	description = "A chat someone sent, as a row of Earlier Chats: its title and who it says it is from.",
	when = "Simple's shell only: it hears `{ copy = <id> }` and `{ delete_copy = <id> }`.",
	props = {
		["copy"] = "one of `app.chat.copies`",
		["selected"] = "the one shown",
	},
	example = { copy = { id = "a", title = "Three days in Lisbon", from = "Ana" } },

	build = function(props: Props)
		local copy = props.copy
		return ui.row {
			key = `copy-{copy.id}`,
			class = "past-row",
			shrink = false,
			align = "center",
			selected = props.selected == true,
			msg = { copy = copy.id },
			ui.row { width = 22, height = 24, shrink = false, justify = "center", align = "center", ui.icon { name = "inbox", tone = "muted" } },
			ui.text { if copy.title == "" then "A chat" else copy.title, truncate = true },
			ui.spacer(),
			ui.text { if copy.from then `From {copy.from}` else "Received", size = "small", tone = "muted", truncate = true },
			icon_button { icon = "trash-2", size = "small", tooltip = "Delete this copy", msg = { delete_copy = copy.id } },
		}
	end,
}
