-- Back and forward at the left of Simple's header. The shell keeps where the
-- user was and hands it over as `props.trail`; this draws it, and asks to go.

local icon_button = use "icon-button"
local menu = use "menu"

type Stop = { n: number, title: string, icon: string, of: string? }
type Way = "back" | "forward"
type State = {
	-- The button whose list shows.
	open: Way?,
}
type Props = { trail: { back: { Stop }, forward: { Stop } }? }

-- What the window grows to, at least, for ten lines to fit under a button.
local ROOM = { width = 680, height = 480 }

local WAYS: { { way: Way, icon: string, title: string, mac: string, other: string } } = {
	{ way = "back", icon = "chevron-left", title = "Back", mac = "⌘[", other = "Ctrl+[" },
	{ way = "forward", icon = "chevron-right", title = "Forward", mac = "⌘]", other = "Ctrl+]" },
}

return mod<<State>> {
	region = "header-start",
	guarded = true,
	tab = { title = "Back and Forward", icon = "arrow-left-right" },

	init = function(): State
		return { open = nil }
	end,

	update = function(state, msg)
		if msg == "close" then
			state.open = nil
			return state
		elseif type(msg) ~= "table" then
			return nil
		elseif msg.list then
			state.open = msg.list
			return state, { { to = "app:grow", msg = ROOM } }
		elseif msg.by then
			state.open = nil
			return state, { { to = "app:go", msg = { by = msg.by } } }
		elseif msg.pick then
			state.open = nil
			return state, { { to = "app:go", msg = { n = msg.pick } } }
		end
		return nil
	end,

	view = function(state, app, props: Props)
		local trail = (props and props.trail) or { back = {}, forward = {} }
		local mac = app.window ~= nil and app.window.platform == "macos"
		local buttons: { any } = {}
		for _, one in WAYS do
			local stops: { Stop } = if one.way == "back" then trail.back else trail.forward
			local next_one = stops[1]
			local open = state.open == one.way and next_one ~= nil
			local keys = if mac then one.mac else one.other
			local button = icon_button {
				icon = one.icon,
				size = "small",
				tooltip = if next_one then `{one.title} to {next_one.title} ({keys})\nHold for more` else one.title,
				active = open,
				disabled = next_one == nil,
				msg = { by = if one.way == "back" then -1 else 1 },
				hold = { list = one.way },
				context = { list = one.way },
			}
			if open then
				local items: { any } = { { heading = one.title } }
				for _, stop in stops do
					table.insert(items, { id = stop.n, label = stop.title, icon = stop.icon, detail = stop.of })
				end
				button = ui.popover {
					class = "dropdown-popover",
					open = true,
					dismiss = "close",
					side = "bottom",
					align = "start",
					gap = 6,
					width = 300,
					content = menu { items = items },
					button,
				}
			end
			table.insert(buttons, button)
		end
		return ui.row { gap = "none", align = "center", shrink = false, table.unpack(buttons) }
	end,
}
