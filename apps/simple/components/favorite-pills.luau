-- The favorite chats over a new one, one click away.

local icon_button = use "icon-button"

type Props = { pills: { { chat: any, title: string, icon: string? } } }

-- How many are offered; all of them are in Earlier Chats.
local OFFERED = 4

return component {
	title = "Favorite Pills",
	category = "Simple",
	icon = "star",
	description = "The first favorite chats as pills, and a button for the rest.",
	when = "Simple's shell only: it hears `{ open = chat }` and `history`.",
	props = {
		["pills"] = "the favorites, { chat, title, icon? }",
	},
	example = { pills = { { chat = { chat = "a" }, title = "Three days in Lisbon", icon = "map" } } },

	build = function(props: Props)
		local pills: { any } = {}
		for index = 1, math.min(#props.pills, OFFERED) do
			local pill = props.pills[index]
			table.insert(pills, ui.row {
				key = `favorite-{pill.chat.chat}`,
				class = "favorite",
				max_width = 130,
				align = "center",
				gap = "small",
				tooltip = pill.title,
				msg = { open = pill.chat },
				ui.icon { name = (pill.icon or "star") :: any, size = "small", tone = "accent" },
				ui.text { pill.title, size = "small", truncate = true },
			})
		end
		if #props.pills > OFFERED then
			table.insert(pills, icon_button { icon = "ellipsis", size = "small", tooltip = "All favorites (⌘Y)", msg = "history" })
		end
		return ui.row { class = "favorites", align = "center", gap = "small", table.unpack(pills) }
	end,
}
