-- The top bar while an app shows: its name, and the ways to its chat and to
-- keep it. The chats' buttons are not for it.

local account_asks = use "account-asks"
local icon_button = use "icon-button"

type Props = {
	-- One of `simple-apps`.
	app: any,
	-- Room for the window's buttons.
	lights: any,
	-- For a chat's question about an account, heard while an app shows too.
	accounts: any,
	chats: { any }?,
	live: { any }?,
}

return component {
	title = "App Bar",
	category = "Simple",
	icon = "panel-top",
	description = "The top bar over an app of the activity bar.",
	when = "Simple's shell only.",
	props = {
		["app"] = "one of `simple-apps`",
		["lights"] = "room for the window's buttons",
		["accounts"] = "`app.accounts`, whose questions show here too",
	},
	example = { app = { id = "example", title = "Calendar", kept = false } },

	build = function(props: Props)
		local found = props.app
		return ui.row {
			class = "simple-bar",
			drag = true,
			height = 40,
			shrink = false,
			align = "center",
			props.lights or false,
			ui.spacer(),
			ui.text { found.title, size = "small", tone = "muted", truncate = true },
			ui.spacer(),
			props.accounts and account_asks { accounts = props.accounts, chats = props.chats or {}, live = props.live or {} },
			found.chat and icon_button { icon = "message-circle", size = "small", tooltip = "Open its chat", msg = { app_chat = found.chat } },
			icon_button { icon = "pin", size = "small", tooltip = if found.kept then "Remove from the activity bar" else "Keep in the activity bar", active = found.kept, msg = if found.kept then { drop = found.id } else { keep = found.id } },
		}
	end,
}
