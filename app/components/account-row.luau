-- One service in a list of accounts: its icon and name, who is signed in
-- (or what it is for, or what went wrong), and a button to sign in or
-- manage it. Open, it shows its children underneath: the service's
-- `sign-in`.

type Props = {
	name: string,
	icon: string?,
	about: string?,
	auth: any,
	open: boolean?,
	connect: string?,
	msg: any,
	to: string?,
	[number]: any,
}

-- What the line under the name says, and in which tone.
local function line(props: Props): (string?, string)
	local auth = props.auth or { status = "checking" }
	local status = auth.status
	if auth.error and status ~= "pending" and status ~= "verifying" then
		return auth.error, "danger"
	elseif status == "signed_in" then
		return auth.login or "Signed in", "muted"
	elseif status == "expired" then
		return "Signed out: sign in again", "warning"
	elseif status == "pending" then
		return "Waiting for you to approve it", "muted"
	elseif status == "verifying" then
		return "Signing in…", "muted"
	end
	return props.about, "muted"
end

return component {
	title = "Account Row",
	category = "Accounts",
	icon = "circle-user-round",
	description = "A service in a list of accounts: icon, name, who is signed in or what is wrong, and Sign in or Manage; its `sign-in` opens under it.",
	when = "A settings page or panel listing what the app can connect to (mail, model providers, forges), one row each. The mod keeps which is open and draws that service's `sign-in` as the child. For any other setting use `settings-row`.",
	props = {
		["name"] = "the service, as the user knows it",
		["icon"] = "icon name",
		["about"] = "what connecting it gives, while signed out",
		["auth"] = "where its sign-in stands, as `sign-in` takes it",
		["open"] = "show the children under the row",
		["connect"] = "what the button says, for one with no sign-in; default \"Sign in\"",
		["msg"] = "message a click sends, to open or close it",
		["to"] = "mod to send `msg` to, if not the drawing one",
		["[children]"] = "shown while open: the service's `sign-in`",
	},
	styles = {
		[".account-row"] = { radius = 10 },
		[".account-row:open"] = { background = "muted/40" },
		[".account-row-head"] = { padding = { 9, 12 }, gap = 12, radius = 10 },
		[".account-row-head:hover"] = { background = "list-hover" },
		[".account-row-icon"] = { width = 32, height = 32, radius = 8, background = "muted" },
		[".account-row-body"] = { padding = { 4, 14, 14, 56 } },
		[".account-row-on"] = { color = "success" },
	},
	example = {
		name = "Fastmail",
		icon = "mail",
		about = "Read and send mail",
		auth = { status = "signed_in", login = "alex@example.com" },
		msg = "fastmail",
	},
	usage = [[local account_row = use "account-row"
local sign_in = use "sign-in"

account_row {
	name = "Fastmail", icon = "mail", about = "Read and send mail",
	auth = app.mail and app.mail.auth,
	open = state.open == "fastmail", msg = { account = "fastmail" },
	sign_in { id = "fastmail", name = "Fastmail", auth = app.mail and app.mail.auth, to = "provider:mail", methods = METHODS },
}]],

	build = function(props: Props)
		local auth = props.auth or { status = "checking" }
		local status = auth.status
		local text, tone = line(props)
		local signed_in = status == "signed_in"
		local busy = status == "checking" or status == "pending" or status == "verifying"
		local open = props.open == true
		return ui.column {
			class = "account-row",
			state = if open then "open" else nil,
			gap = "none",
			shrink = false,
			ui.row {
				class = "account-row-head",
				align = "center",
				msg = props.msg,
				to = props.to,
				ui.row { class = "account-row-icon", shrink = false, align = "center", justify = "center", ui.icon { name = (props.icon or "plug") :: any } },
				ui.column {
					grow = true,
					gap = "none",
					ui.text { props.name, weight = "medium", truncate = true },
					text and ui.text { text, size = "small", tone = tone :: any, truncate = true },
				},
				busy and ui.icon { name = "loader-circle", size = "small", spin = true },
				signed_in and not auth.error and ui.icon { name = "circle-check", class = "account-row-on" },
				if open or busy or signed_in
					then ui.icon { name = if open then "chevron-down" else "chevron-right", size = "small", tone = "muted" }
					else ui.button { props.connect or "Sign in", small = true, variant = "outline", msg = props.msg, to = props.to },
			},
			open and props[1] and ui.column { class = "account-row-body", props[1] },
		}
	end,
}
