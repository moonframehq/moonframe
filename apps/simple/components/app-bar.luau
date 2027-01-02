-- The top bar while an app shows: its name, a link to it and the way to its
-- chat. The chats' buttons are not for it. The pin keeps it in the activity bar
-- or takes it off, as its icon's menu there does. Opened from another app or a
-- saved UI (components/app-go), it leads back there.

local account_asks = use "account-asks"
local app_pin = use "app-pin"
local copy_link = use "copy-link"
local icon_button = use "icon-button"
local install_button = use "install-button"
local simple_trail = use "simple-trail"
local update_button = use "update-button"

type Props = {
	-- One of `simple-apps`.
	app: any,
	-- The way back to what showed before, with its `title`.
	back: any?,
	-- What components/simple-trail told, which leads back instead.
	trail: any?,
	-- The navigation may have no way back to the chats, so the bar has one.
	chats_button: boolean?,
	-- Room for the window's buttons.
	lights: any,
	-- For a chat's question about an account, heard while an app shows too.
	accounts: any,
	chats: { any }?,
	live: { any }?,
	-- `app.update`.
	update: any,
}

return component {
	title = "App Bar",
	category = "Simple",
	icon = "panel-top",
	description = "The top bar over an app of the activity bar.",
	when = "Simple's shell only.",
	props = {
		["app"] = "one of `simple-apps`",
		["trail"] = "where the user was, for the plugins at the left: those lead back in place of `back`",
		["back"] = "what showed before, from `app-go`: a button leads back to it",
		["chats_button"] = "it has a button back to the chats, where the navigation may have none",
		["lights"] = "room for the window's buttons",
		["accounts"] = "`app.accounts`, whose questions show here too",
		["update"] = "`app.update`, offered here too",
	},
	example = { app = { id = "example", title = "Calendar" } },

	build = function(props: Props)
		local found = props.app
		local middle: any
		if found.topbar and type(found.id) == "string" then
			middle = ui.row {
				class = "app-bar-slot",
				grow = true,
				height = 40,
				align = "center",
				gap = "none",
				style = { clip = true },
				ui.mount { found.id, id = "topbar", props = { topbar = true, app = found.id, title = found.title } },
			}
		else
			middle = ui.row {
				grow = true,
				align = "center",
				justify = "center",
				ui.text { found.title, size = "small", tone = "muted", truncate = true },
			}
		end
		return ui.row {
			class = "simple-bar",
			drag = true,
			height = 40,
			shrink = false,
			align = "center",
			props.lights or false,
			props.trail and simple_trail { trail = props.trail },
			props.back and props.back.title and not props.trail and ui.button { props.back.title, icon = "arrow-left", small = true, variant = "ghost", tooltip = `Back to {props.back.title}`, asks = false, msg = { go = { back = true } } },
			props.chats_button and (props.trail or not (props.back and props.back.title)) and ui.button { "Chats", icon = "arrow-left", small = true, variant = "ghost", tooltip = "Back to the chats", asks = false, msg = { activity = false } },
			middle,
			-- The same one as `simple-bar`'s, so it stays open from one to the other.
			update_button { id = "update", update = props.update },
			props.accounts and account_asks { accounts = props.accounts, chats = props.chats or {}, live = props.live or {} },
			app_pin { mod = found.id, on = found.kept },
			install_button { id = `install-{found.id}`, mod = found.id, name = found.title, icon = found.icon },
			copy_link { kind = "app", target = found.id },
			found.chat and icon_button { icon = "message-circle", size = "small", tooltip = "Open its chat", msg = { app_chat = found.chat } },
		}
	end,
}
