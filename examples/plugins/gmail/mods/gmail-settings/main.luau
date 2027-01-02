-- Gmail's page in Settings: signing in with an app password. The provider
-- keeps the password and the mail; Settings' own Connections page says how
-- much mail is here, and lets the user stop the agents or disconnect.
-- `guarded`, as the provider takes a sign-in from no other mod.

local sign_in = use "sign-in"

local METHODS = {
	{
		id = "app-password",
		kind = "fields",
		help = { label = "Make an app password", url = "https://myaccount.google.com/apppasswords" },
		fields = {
			{ id = "email", label = "Address", placeholder = "you@gmail.com" },
			{ id = "password", label = "App password", placeholder = "abcd efgh ijkl mnop", secret = true },
		},
	},
}

return mod {
	title = "Gmail",
	region = "settings",
	guarded = true,
	tab = { title = "Gmail", icon = "mail" },
	styles = {
		[".gmail-settings"] = { padding = { 12, 24, 20, 24 }, gap = 14 },
		[".gmail-settings-note"] = { size = "small", color = "muted-foreground" },
	},

	view = function(_, app)
		local gmail: any = app.gmail
		if gmail == nil then
			return ui.column {
				class = "gmail-settings",
				ui.text { "This build has no Gmail in it. Build the app with its `gmail` feature.", wrap = true },
			}
		end
		-- Another open copy of the app has the account, or its files fail.
		if gmail.without then
			return ui.column {
				class = "gmail-settings",
				ui.text { `{gmail.without}.`, wrap = true },
			}
		end
		local signed_in = gmail.auth.status == "signed_in"
		return ui.column {
			class = "gmail-settings",
			grow = true,
			scroll = true,
			sign_in {
				id = "gmail",
				name = "Gmail",
				icon = "mail",
				about = "Chats can search your mail, once you allow it, from a copy kept on this computer. Nothing in Gmail is ever sent, changed or deleted.",
				auth = gmail.auth,
				methods = METHODS,
				to = "provider:gmail",
			},
			ui.text {
				if signed_in
					then "The newest mail comes first and can be searched at once. Connections shows how much is here. Signing out deletes the copy."
					else "Google makes app passwords once 2-Step Verification is on. Some work and school accounts can't use them.",
				class = "gmail-settings-note",
				wrap = true,
			},
		}
	end,
}
