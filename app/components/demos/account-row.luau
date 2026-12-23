-- The accounts of an app: click one to open its sign-in under it. This demo
-- plays the services; signing in to any of them goes through.
local account_row = use "account-row"
local sign_in = use "sign-in"

type State = { open: string?, auth: { [string]: any } }

local SERVICES = {
	{
		id = "fastmail",
		name = "Fastmail",
		icon = "mail",
		about = "Read and send mail",
		login = "alex@example.com",
		methods = { { kind = "browser" }, { kind = "token", label = "Use an API token" } },
	},
	{
		id = "anthropic",
		name = "Anthropic",
		icon = "brand-anthropic",
		about = "Run chats on your own API key",
		login = "sk-…3f9a",
		methods = {
			{ kind = "token", placeholder = "sk-…", help = { label = "Get a key", url = "https://console.anthropic.com/settings/keys" } },
			{ kind = "cli", label = "Use Claude Code's sign-in" },
		},
	},
	{
		id = "calendar",
		name = "Calendar",
		icon = "calendar",
		about = "See your week",
		login = "alex@example.com",
		methods = { { kind = "browser" } },
	},
	{ id = "github", name = "GitHub", icon = "brand-github", about = "Pull requests and issues", login = "alexkim", methods = { { kind = "device" } } },
}

return mod {
	init = function(): State
		return {
			open = "anthropic",
			auth = {
				fastmail = { status = "signed_in", login = "alex@example.com" },
				anthropic = { status = "signed_out" },
				calendar = { status = "expired" },
				github = { status = "signed_out" },
			},
		}
	end,

	update = function(state: State, msg: any)
		if type(msg) ~= "table" then
			return nil
		end
		if msg.show then
			state.open = if state.open == msg.show then nil else msg.show
			return state
		end
		for _, service in SERVICES do
			if service.id == msg.account then
				local out = msg.sign_out or msg.cancel
				state.auth[service.id] = if out then { status = "signed_out" } else { status = "signed_in", login = service.login }
				return state
			end
		end
		return nil
	end,

	view = function(state: State)
		local rows: { any } = {}
		for _, service in SERVICES do
			table.insert(rows, account_row {
				name = service.name,
				icon = service.icon,
				about = service.about,
				auth = state.auth[service.id],
				open = state.open == service.id,
				msg = { show = service.id },
				state.open == service.id and sign_in {
					id = service.id,
					name = service.name,
					icon = service.icon,
					auth = state.auth[service.id],
					methods = service.methods :: any,
				},
			})
		end
		return ui.column { width = 440, gap = "small", table.unpack(rows) }
	end,
}
