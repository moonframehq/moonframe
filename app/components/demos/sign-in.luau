-- Sign in to a mail server and a model provider that this demo plays itself:
-- the browser and the code go through after a click, any key that starts with
-- "sk-" is taken, any other is refused. "Shows" jumps to any state.
local segmented = use "segmented"
local sign_in = use "sign-in"

type State = { service: string, auth: any }

local SERVICES: { [string]: any } = {
	mail = {
		name = "Fastmail",
		icon = "mail",
		login = "alex@example.com",
		about = "Lets this app read and send your mail.",
		methods = {
			{ kind = "browser" },
			{
				kind = "fields",
				label = "Use an app password",
				about = "An app password, not the one you sign in to Fastmail with.",
				help = { label = "Make one", url = "https://app.fastmail.com/settings/security/integrations" },
				fields = {
					{ id = "user", label = "Email", placeholder = "you@example.com" },
					{ id = "password", label = "App password", secret = true },
				},
			},
		},
	},
	model = {
		name = "Anthropic",
		icon = "brand-anthropic",
		login = "sk-…3f9a",
		about = "Runs chats on your own API key.",
		methods = {
			{ kind = "token", placeholder = "sk-…", help = { label = "Get a key", url = "https://console.anthropic.com/settings/keys" } },
			{ kind = "cli", label = "Use Claude Code's sign-in" },
		},
	},
	forge = {
		name = "GitHub",
		icon = "brand-github",
		login = "alexkim",
		about = "Shows pull requests and issues.",
		methods = { { kind = "device", icon = "brand-github", label = "Sign in with GitHub" }, { kind = "token", label = "Paste a token" } },
	},
}

return mod {
	init = function(): State
		return { service = "mail", auth = { status = "signed_out" } }
	end,

	update = function(state: State, msg: any)
		if type(msg) ~= "table" then
			return nil
		end
		local service = SERVICES[state.service]
		if msg.select and SERVICES[msg.select] then
			state.service = msg.select
			state.auth = { status = "signed_out" }
		elseif msg.select then
			state.auth = { status = msg.select, login = if msg.select == "signed_in" then service.login else nil }
		elseif msg.token and not string.match(msg.token, "^sk%-") then
			state.auth = { status = "signed_out", error = `{service.name} did not take that key.` }
		elseif msg.token or msg.fields or msg.use_cli then
			state.auth = { status = "signed_in", login = service.login, detail = "Kept in the Keychain" }
		elseif msg.sign_in then
			local code = msg.method == "device"
			state.auth = {
				status = "pending",
				host = if code then "github.com" else nil,
				code = if code then "WDJB-MJHT" else nil,
				url = "https://moonframe.dev",
			}
		elseif msg.cancel or msg.sign_out then
			state.auth = { status = "signed_out" }
		end
		return state
	end,

	view = function(state: State)
		local service = SERVICES[state.service]
		return ui.column {
			gap = "large",
			width = 400,
			segmented {
				selected = state.service,
				small = true,
				options = { { id = "mail", label = "Mail" }, { id = "model", label = "Model" }, { id = "forge", label = "Forge" } },
			},
			sign_in {
				id = state.service,
				name = service.name,
				icon = service.icon,
				about = service.about,
				auth = state.auth,
				methods = service.methods,
			},
			ui.column {
				gap = "small",
				ui.text { "Shows", size = "small", tone = "muted" },
				segmented {
					selected = state.auth.status,
					small = true,
					options = {
						{ id = "signed_out", label = "Out" },
						{ id = "pending", label = "Waiting" },
						{ id = "verifying", label = "Checking" },
						{ id = "signed_in", label = "In" },
						{ id = "expired", label = "Expired" },
					},
				},
			},
		}
	end,
}
