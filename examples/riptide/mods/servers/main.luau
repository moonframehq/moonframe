local form_grid = use "form-grid"
local loading = use "loading"
local PROVIDER = "provider:torrent"

local function editor(draft: any, generation: number, busy: boolean)
	local function input(key: string, placeholder: string)
		return ui.input {
			id = "server-" .. key, grow = true, value = draft[key] or "",
			change = { edit = key }, placeholder = placeholder,
		}
	end
	local profile = { name = draft.name or "", url = draft.url or "", username = draft.username or "" }
	return ui.column {
		width = 360, gap = "normal", style = { padding = 20 },
		ui.text { "qBittorrent Web UI", weight = "semibold" },
		form_grid {
			label_width = 86,
			rows = {
				{ label = "Name", control = input("name", "Home server") },
				{ label = "Address", control = input("url", "https://seedbox.example") },
				{ label = "Username", control = input("username", "Optional") },
				{ label = "Password", control = ui.input {
					id = `profile-password-{generation}`, grow = true, secret = true, placeholder = "Session only",
					change = { password_for = profile.url }, to = PROVIDER,
				} },
			},
		},
		ui.text { "Save keeps the name, address and username on this Mac. Use HTTPS for remote servers.", tone = "muted", wrap = true },
		ui.row {
			ui.button { "Save", variant = "outline", disabled = profile.name == "" or profile.url == "", msg = { server = profile }, to = PROVIDER },
			ui.button { if busy then "Connecting…" else "Connect", variant = "primary", disabled = busy or profile.url == "", msg = { connection = profile }, to = PROVIDER },
		},
	}
end

return mod<<{ draft: any, generation: number }>> {
	title = "Servers", region = "servers",

	init = function()
		return { draft = {}, generation = 0 }
	end,

	update = function(state, msg)
		if msg == "reset" then
			return { draft = {}, generation = state.generation + 1 }
		elseif type(msg) == "table" then
			if msg.edit then
				state.draft[msg.edit] = msg.value or ""
			elseif msg.profile then
				state.draft = table.clone(msg.profile)
				state.generation += 1
			end
		end
		return state
	end,

	view = function(state, app)
		local data = app.torrent
		if not data or not data.servers then
			return loading { block = true, text = "Loading servers…" }
		end
		local list: { [any]: any } = { scroll = true, grow = true, gap = "normal", style = { padding = 20 } }
		table.insert(list, ui.row {
			align = "center", ui.text { "Servers", size = "large", weight = "bold" }, ui.spacer(),
			ui.button { "New", small = true, icon = "plus", variant = "outline", msg = { profile = {} } },
		})
		table.insert(list, ui.text { "Switching keeps connected engines running. The startup server is set in provider.toml.", wrap = true, tone = "muted" })
		for _, item in data.servers do
			local native = item.url == "native"
			local status = if item.active then (if data.engine.connected then "Active" else "Offline") elseif item.running then "In session" elseif native then "Local" else "Saved"
			table.insert(list, ui.divider())
			table.insert(list, ui.row {
				shrink = false, align = "center",
				ui.icon { native and "hard-drive" or "server", tone = if item.active then "accent" else "muted" },
				ui.column {
					grow = true, gap = "small",
					ui.text { item.name, weight = "semibold", truncate = true },
					ui.text { if native then status else `{status} · {item.url}`, size = "small", tone = "muted", truncate = true },
				},
				if item.active then nil elseif item.running or native then ui.button {
					"Switch", small = true, variant = "primary", to = PROVIDER, msg = { server = { switch = item.url } },
				} else ui.button { "Sign in", small = true, msg = { profile = item }, variant = "outline" },
				if not native and (item.running or item.active) then ui.button { "Edit", variant = "outline", small = true, msg = { profile = item } } else nil,
				if not native and not item.active then ui.button {
					if item.saved then "Forget" else "Disconnect", variant = "ghost", small = true, to = PROVIDER,
					msg = { server = { url = item.url, forget = true } },
				} else nil,
			})
		end
		if data.action_error then
			table.insert(list, ui.text { data.action_error, wrap = true, tone = "danger" })
		end
		return ui.row { grow = true, gap = "none", ui.column(list), ui.divider(), editor(state.draft, state.generation, data.engine.connecting == true) }
	end,
}
