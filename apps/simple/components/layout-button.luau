-- How the open chats show together, picked by hand: for the chat shown, or
-- everywhere. Only there once a plugin adds a layout (components/simple-layout).

local icon_button = use "icon-button"
local menu = use "menu"

type Style = { id: string, title: string, icon: string?, about: string? }
type Props = {
	id: string?,
	styles: { Style },
	shown: string,
	usual: string?,
	asked: string?,
}

return component {
	title = "Layout Button",
	category = "Simple",
	icon = "columns-2",
	description = "The button at the top that picks how the open chats show together.",
	when = "Simple's bar only: it sends its parent `{ pick_layout = id }`, for the chat shown, and `{ layout_everywhere = id }`.",
	props = {
		["styles"] = "the layouts there are: { id, title, icon, about }",
		["shown"] = "the one that shows",
		["usual"] = "the user's everywhere",
		["asked"] = "the one the chat's agent asked for",
	},
	example = {
		styles = { { id = "single", title = "One Chat", icon = "square" }, { id = "stacked", title = "Stacked", icon = "gallery-horizontal-end" } },
		shown = "stacked",
		usual = "single",
	},

	init = function()
		return { open = false }
	end,

	update = function(state: { open: boolean }, msg: any): (any, any)
		if msg == "toggle" then
			state.open = not state.open
		elseif msg == "close" then
			state.open = false
		elseif type(msg) == "table" and (msg.pick_layout or msg.layout_everywhere) then
			state.open = false
			return state, { { to = "parent", msg = msg } }
		end
		return state, nil
	end,

	build = function(props: Props, state: { open: boolean }): Element
		local shown: Style? = nil
		local items: { any } = { { heading = "This chat" } }
		for _, style in props.styles do
			shown = if style.id == props.shown then style else shown
			table.insert(items, {
				id = style.id,
				label = style.title,
				icon = style.icon or "columns-2",
				checked = style.id == props.shown,
				detail = if style.id == props.asked then "its agent's" else nil,
				tooltip = style.about,
			})
		end
		local title = if shown then shown.title else "One Chat"
		if props.shown ~= props.usual then
			table.insert(items, "separator")
			table.insert(items, { id = "everywhere", label = `Use {title} in Every Chat`, icon = "check-check", msg = { layout_everywhere = props.shown } })
		end
		return ui.popover {
			class = "dropdown-popover",
			open = state.open,
			dismiss = "close",
			keys = { escape = "close" },
			side = "bottom",
			align = "end",
			gap = 6,
			width = 250,
			content = menu { items = items, event = "pick_layout" },
			icon_button {
				icon = (shown and shown.icon) or "columns-2",
				size = "small",
				tooltip = `Layout: {title}`,
				active = state.open or props.shown ~= "single",
				msg = "toggle",
			},
		}
	end,
}
