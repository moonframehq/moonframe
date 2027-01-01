-- The button over an app of the activity bar that installs it as an app of
-- its own (components/install-app), or changes or uninstalls the one there
-- is. It draws nothing where the system can have none.

local context_menu = use "context-menu"
local icon_button = use "icon-button"
local install_app = use "install-app"

type Props = { mod: string, name: string, icon: string? }
type State = { can: boolean, installed: any, open: boolean, menu: boolean }

local LIST = { to = "app:launcher", msg = { list = true, reply = { launchers = true } } }

return component {
	title = "Install Button",
	category = "Simple",
	icon = "app-window",
	description = "Installs the app that shows as an app of its own, or uninstalls it.",
	when = "Simple's app bar.",
	props = {
		["mod"] = "the app's id",
		["name"] = "its name",
		["icon"] = "its symbol",
	},
	example = { id = "example", mod = "window-1", name = "Budget" },

	init = function(_: any)
		return { can = false, open = false, menu = false }, { LIST }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "press" then
			state.menu = state.installed ~= nil and not state.menu
			state.open = state.installed == nil
		elseif msg == "close" then
			state.menu = false
		elseif msg == "install-close" then
			state.open = false
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.act then
			state.menu = false
			if msg.act == "uninstall" then
				return state, { { to = "app:launcher", msg = { remove = props.mod, reply = { removed = true } } } }
			end
			state.open = true
		elseif msg.install_done or msg.removed then
			state.open = false
			return state, { LIST }
		elseif msg.launchers then
			state.can, state.installed = msg.ok == true, nil
			for _, one in msg.list or {} do
				state.installed = if one.mod == props.mod then one else state.installed
			end
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		if not state.can then
			return ui.row {}
		end
		local button = icon_button {
			icon = "app-window",
			size = "small",
			tooltip = if state.installed then "Installed as an app" else "Install as App…",
			active = state.installed ~= nil,
			msg = "press",
		}
		return ui.row {
			gap = "none", -- the sheet is one of its children
			shrink = false,
			if state.installed
				then context_menu {
					open = state.menu,
					context = "press",
					dismiss = "close",
					event = "act",
					width = 180,
					items = {
						{ id = "change", label = "Change App…", icon = "pencil" },
						{ id = "uninstall", label = "Uninstall App", icon = "trash-2", danger = true },
					},
					button,
				}
				else button,
			state.open and install_app { id = "sheet", mod = props.mod, name = props.name, icon = props.icon, installed = state.installed },
		}
	end,
}
