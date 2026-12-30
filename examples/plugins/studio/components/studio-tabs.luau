-- Top workspace tabs rendered inside Simple's top bar (`topbar = "own"`).

type WorkspaceTab = { id: string, title: string, icon: string?, closable: boolean? }

type Props = {
	tabs: { WorkspaceTab },
	active: string,
}

return component {
	title = "Studio Tabs",
	category = "Studio",
	icon = "panel-top",
	description = "Top workspace tab strip for the Studio plugin.",
	props = {
		["tabs"] = "ordered workspace tabs `{ id, title, icon?, closable? }`",
		["active"] = "id of the active workspace tab",
	},
	example = {
		active = "film",
		tabs = {
			{ id = "studio", title = "Studio", icon = "layout-grid" },
			{ id = "film", title = "Film Workshop", icon = "film", closable = true },
		},
	},

	build = function(props: Props)
		local pills: { any } = {}
		for _, tab in props.tabs do
			local current = tab.id == props.active
			table.insert(pills, ui.row {
				align = "center",
				gap = "small",
				shrink = false,
				msg = { tab_pick = tab.id },
				style = {
					padding = { 4, 10 },
					radius = 6,
					background = if current then "card" else nil,
					border = if current then "all" else nil,
				},
				ui.icon { tab.icon or "file", tone = if current then "accent" else "muted" },
				ui.text {
					tab.title,
					size = "small",
					weight = if current then "medium" else "normal",
					tone = if current then nil else "muted",
					truncate = true,
				},
				tab.closable and ui.button {
					icon = "x",
					small = true,
					variant = "ghost",
					tooltip = `Close {tab.title}`,
					msg = { tab_close = tab.id },
				},
			})
		end
		table.insert(pills, ui.button {
			icon = "plus",
			small = true,
			variant = "ghost",
			tooltip = "New workspace tab",
			msg = "tab_new",
		})
		return ui.row {
			grow = true,
			height = 40,
			align = "center",
			gap = "small",
			scroll = "x",
			scrollbar = false,
			style = { padding = { 0, 6 } },
			table.unpack(pills),
		}
	end,
}
