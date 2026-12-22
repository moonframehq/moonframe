-- The settings window's "Connection to the server" page: the qBittorrent
-- Web UI to drive and how to sign in (what File > Settings did before the
-- settings window), or what the built-in engine is. Connect goes straight
-- to the provider from the button.
local form_grid = use "form-grid"

local PROVIDER = "provider:torrent"

local function field(draft: any, key: string, hint: string)
	return ui.input {
		id = "riptide-" .. key, grow = true, value = draft[key] or "", placeholder = hint,
		change = { edit = key },
	}
end

return component {
	title = "Riptide server connection",
	category = "Data",
	icon = "server",
	description = "The qBittorrent Web UI Riptide drives and its sign-in, or a note on the built-in engine.",
	props = { data = "Torrent provider (`app.torrent`)", draft = "What was typed: url, username" },
	example = {
		data = { engine = { kind = "qbittorrent", connected = true, url = "http://localhost:8080", name = "qBittorrent", version = "v5.1" } },
		draft = {},
	},
	build = function(props: any)
		local data, draft = props.data, props.draft or {}
		local engine = data and data.engine
		if not engine then
			return ui.text { "Riptide's provider is not running.", tone = "muted" }
		end
		local state = if engine.connected then `Connected to {engine.name} {engine.version}` else (engine.error or "Not connected")
		local servers = ui.row { ui.button { "Manage servers", icon = "server", small = true, variant = "outline", msg = { activity = "servers" }, to = "shell" } }
		if engine.kind ~= "qbittorrent" then
			return ui.column { gap = "normal",
				ui.text { "Riptide's built-in engine runs inside the app, on libtorrent. There is nothing to sign in to.", wrap = true },
				ui.text { state, tone = "muted", size = "small" },
				servers,
			}
		end
		local url = draft.url or engine.url
		return ui.column { gap = "normal",
			form_grid { label_width = 112, rows = {
				{ label = "Web UI", control = field(draft, "url", engine.url) },
				{ label = "Username", control = field(draft, "username", "Blank for no authentication") },
				{ label = "Password", control = ui.input {
					id = "server-secret", secret = true, grow = true, placeholder = "Session only",
					change = { password_for = url }, to = PROVIDER,
				} },
				{ label = "Session", hint = "Use HTTPS outside localhost. Plain HTTP sends your password unencrypted.",
					control = ui.button { "Connect", small = true, variant = "outline", to = PROVIDER,
						msg = { connection = { url = url, username = draft.username or "" } } } },
			} },
			ui.text { state, tone = if engine.connected then "muted" else "warning", size = "small" },
			servers,
		}
	end,
}
