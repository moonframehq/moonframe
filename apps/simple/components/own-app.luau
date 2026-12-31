-- How to connect a service that wants an app of the user's own: where to make
-- it, the address to register, and a field for its client ID. It tells its
-- parent `{ connect = service, client_id, read_only }`. There is no secret to
-- type.

local checkbox = use "checkbox"
local copy_field = use "copy-field"

type Props = {
	service: string,
	name: string,
	app: { console: string, kind: string, callback: string },
	busy: boolean?,
}

type State = { client: string, read_only: boolean }

local function trimmed(text: string): string
	return string.match(text, "^%s*(.-)%s*$") or ""
end

return component {
	title = "Own App",
	category = "Simple",
	icon = "key-round",
	description = "The steps to connect a service with an app of the user's own, a field for its client ID, and whether it may only read.",
	when = "Simple's page of what can be connected, for an MCP server that registers no app by itself.",
	props = {
		["service"] = "its `id`, told back as `connect`",
		["name"] = "the service, as the user knows it",
		["app"] = "`{ console, kind, callback }`: where to make the app, of which kind, and the address to register",
		["busy"] = "it is being added",
	},
	example = {
		service = "x",
		name = "X",
		app = { console = "https://console.x.com", kind = "Native App", callback = "http://127.0.0.1:17823/callback" },
	},

	init = function(previous: State?): State
		return { client = if previous then previous.client else "", read_only = previous ~= nil and previous.read_only == true }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		-- The button sends the word, Enter in the field a message of that name.
		if msg == "connect" or (type(msg) == "table" and msg.msg == "connect") then
			local client = trimmed(state.client)
			if client == "" or props.busy then
				return nil, nil
			end
			return state, { { to = "parent", msg = { connect = props.service, client_id = client, read_only = state.read_only } } }
		elseif type(msg) == "table" and msg.msg == "client" then
			state.client = msg.value or ""
			return state, nil
		elseif msg == "read-only" then
			state.read_only = not state.read_only
			return state, nil
		end
		return nil, nil
	end,

	build = function(props: Props, state: State): any
		local app = props.app
		return ui.column {
			gap = "normal",
			shrink = false,
			ui.text { `{props.name} asks you to connect with an app of your own. In its developer console, make one with OAuth 2.0 as a “{app.kind}”. Use it only here: another program signing in with the same app would sign this one out.`, wrap = true },
			copy_field { label = "Callback address to register, exactly", text = app.callback },
			ui.column {
				gap = "small",
				ui.text { "Client ID", size = "small", weight = "medium", tone = "muted" },
				ui.input { id = "own-app-client", value = state.client, placeholder = "The app's OAuth 2.0 client ID", change = "client", submit = "connect" },
			},
			checkbox { label = "Only let it read", checked = state.read_only, msg = "read-only" },
			ui.text {
				if state.read_only
					then `Every chat can then read what you can on {props.name}, your messages too, and change nothing. To let it post later, remove {props.name} and add it again.`
					else `Every chat can then do all that {props.name} lets the app do as you, posting and messages too.`,
				size = "small",
				tone = "muted",
				wrap = true,
			},
			ui.row {
				gap = "small",
				align = "center",
				ui.button { `Open {props.name}'s console`, icon = "external-link", variant = "outline", small = true, to = "app:open", msg = app.console },
				ui.spacer(),
				ui.button { "Add and sign in", variant = "primary", small = true, disabled = props.busy == true or trimmed(state.client) == "", msg = "connect" },
			},
		}
	end,
}
