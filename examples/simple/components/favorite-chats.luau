-- The favorites over a new chat, one click away. The shell hears a click as
-- `{ open = chat }`, and "history" for the rest of them.

local icon_button = use "icon-button"

type Favorite = { title: string, icon: any, chat: any }
type Props = { chats: { Favorite } }

-- How many show; all of them are in Earlier Chats.
local OFFERED = 4

return component {
	title = "Favorite Chats",
	category = "Simple",
	icon = "star",
	description = "The chats marked as favorites, as pills that open them.",
	when = "Simple's shell only.",
	props = {
		["chats"] = "the favorites: { title, icon?, chat }, `chat` sent back as `open`",
	},
	example = { chats = { { title = "Week in Lisbon", icon = "map", chat = "a" } } },

	build = function(props: Props)
		local pills: { any } = {}
		for index = 1, math.min(#props.chats, OFFERED) do
			local favorite = props.chats[index]
			table.insert(pills, ui.row {
				key = `favorite-{index}`,
				class = "favorite",
				max_width = 130,
				align = "center",
				gap = "small",
				tooltip = favorite.title,
				msg = { open = favorite.chat },
				ui.icon { name = favorite.icon or "star", size = "small", tone = "accent" },
				ui.text { favorite.title, size = "small", truncate = true },
			})
		end
		if #props.chats > OFFERED then
			table.insert(pills, icon_button { icon = "ellipsis", size = "small", tooltip = "All favorites (⌘Y)", msg = "history" })
		end
		return ui.row { class = "favorites", align = "center", gap = "small", table.unpack(pills) }
	end,
}
