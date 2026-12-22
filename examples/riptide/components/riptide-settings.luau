-- The body of Riptide's settings window (mods/settings): the pages, the
-- search across them and Changed by you, drawn from the provider's
-- `settings`. Every control sends its change straight to the provider; the
-- nav and the search go to the settings mod.

local settings_page = use "settings-page"
local search_field = use "search-field"
local switch = use "switch"
local segmented = use "segmented"
local icon_button = use "icon-button"
local riptide_server = use "riptide-server"

local PROVIDER = "provider:torrent"

type Setting = {
	key: string,
	title: string,
	description: string?,
	-- `switch` (default), `number`, `text`, `choice`, `list`.
	control: string?,
	options: { { id: any, label: string } }?,
	unit: string?,
	words: string?,
}

-- `opens`: a button for settings another dialog keeps, with what it sends.
type Section = { title: string, description: string?, rows: { Setting }?, note: string?, opens: { label: string, to: string, msg: any }? }

type Page = {
	id: string,
	label: string,
	icon: string,
	about: string,
	sections: { Section }?,
}

local RATE = "KiB/s"
local PROTOCOLS = { { id = 0, label = "TCP and uTP" }, { id = 1, label = "TCP" }, { id = 2, label = "uTP" } }
local ENCRYPTION = { { id = 0, label = "Prefer" }, { id = 1, label = "Require" }, { id = 2, label = "Off" } }
local LAYOUTS = { { id = "Original", label = "Original" }, { id = "Subfolder", label = "Subfolder" }, { id = "NoSubfolder", label = "No subfolder" } }

-- The pages, in the order the window lists them.
local ENGINE: { Page } = {
	{ id = "connection", label = "Connection", icon = "plug",
		about = "How the engine listens for peers and how many it talks to at once.",
		sections = {
			{ title = "Listening", rows = {
				{ key = "listen_port", title = "Listening port", control = "number", description = "Peers connect to you on this port. Behind a VPN, use the port it forwards." },
				{ key = "upnp", title = "UPnP and NAT-PMP", description = "Ask the router to forward the port." },
			} },
			{ title = "Connection limits", description = "-1 is no limit.", rows = {
				{ key = "max_connec", title = "Connections in all", control = "number" },
				{ key = "max_connec_per_torrent", title = "Connections per torrent", control = "number" },
				{ key = "max_uploads", title = "Upload slots in all", control = "number" },
				{ key = "max_uploads_per_torrent", title = "Upload slots per torrent", control = "number" },
			} },
			{ title = "Protocol", rows = {
				{ key = "bittorrent_protocol", title = "Peer protocol", control = "choice", options = PROTOCOLS, words = "utp tcp" },
				{ key = "limit_utp_rate", title = "Apply rate limits to uTP", words = "utp" },
				{ key = "limit_lan_peers", title = "Apply rate limits to peers on the LAN", words = "local network" },
				{ key = "limit_tcp_overhead", title = "Count protocol overhead in the rate limits", words = "tcp" },
			} },
		} },
	{ id = "speed", label = "Speed", icon = "gauge",
		about = "Rate limits in KiB/s; 0 is unlimited. The status bar switches to the alternative ones.",
		sections = {
			{ title = "Global limits", rows = {
				{ key = "dl_limit", title = "Download", control = "number", unit = RATE, words = "rate speed" },
				{ key = "up_limit", title = "Upload", control = "number", unit = RATE, words = "rate speed" },
			} },
			{ title = "Alternative limits", rows = {
				{ key = "alt_dl_limit", title = "Download", control = "number", unit = RATE, words = "alternative rate speed" },
				{ key = "alt_up_limit", title = "Upload", control = "number", unit = RATE, words = "alternative rate speed" },
			} },
			-- Phase 8 adds the schedule for the alternative limits here.
			{ title = "Schedule", note = "A schedule for the alternative limits comes with automation." },
		} },
	{ id = "bittorrent", label = "BitTorrent", icon = "share",
		about = "How Riptide finds peers and what it tells them.",
		sections = {
			{ title = "Finding peers", rows = {
				{ key = "dht", title = "DHT", description = "Find peers without a tracker. Private torrents never use it." },
				{ key = "pex", title = "Peer exchange", description = "Learn peers from other peers. Private torrents never use it.", words = "pex" },
				{ key = "lsd", title = "Local peer discovery", description = "Find peers on the local network.", words = "lsd" },
			} },
			{ title = "Privacy", rows = {
				{ key = "encryption", title = "Encryption", control = "choice", options = ENCRYPTION, description = "Require refuses peers that cannot encrypt." },
				{ key = "anonymous_mode", title = "Anonymous mode", description = "Always off: private trackers ban clients that hide their name and port." },
			} },
			{ title = "Queueing and share limits", note = "How many torrents run at once, and when seeding stops. The dialog opens in the main window.",
				opens = { label = "Queue and share limits", to = "toolbar", msg = { panel = "queueing" } } },
		} },
	{ id = "downloads", label = "Downloads", icon = "download",
		about = "Where torrents are saved and how their files are laid out.",
		sections = {
			{ title = "Saving", rows = {
				{ key = "save_path", title = "Default folder", control = "text", words = "save path" },
				{ key = "temp_path_enabled", title = "Keep incomplete torrents in another folder", description = "Moved to the default folder once complete.", words = "temp incomplete" },
				{ key = "temp_path", title = "Incomplete folder", control = "text", words = "temp" },
				{ key = "torrent_content_layout", title = "Content layout", control = "choice", options = LAYOUTS, words = "subfolder" },
				{ key = "add_stopped_enabled", title = "Add torrents stopped", words = "paused" },
				{ key = "start_paused_enabled", title = "Add torrents stopped", words = "paused" },
			} },
			{ title = "Files", rows = {
				{ key = "preallocate_all", title = "Allocate the whole size at once", words = "preallocate disk" },
				{ key = "incomplete_files_ext", title = "Add .!qB to incomplete files", words = "extension" },
				{ key = "excluded_file_names_enabled", title = "Skip files by name", words = "exclude" },
				{ key = "excluded_file_names", title = "Names to skip", control = "list", description = "Patterns such as *.nfo; matching files are not downloaded.", words = "exclude" },
			} },
			{ title = "Categories", rows = {
				{ key = "auto_tmm_enabled", title = "Manage folders by category", description = "A torrent moves to its category's folder when its category changes.", words = "automatic torrent management tmm" },
			} },
		} },
	{ id = "ipfilter", label = "IP filter", icon = "ban",
		about = "Peers Riptide never connects to: a blocklist, and peers you banned.",
		sections = {
			{ title = "Blocklist", rows = {
				{ key = "ip_filter_enabled", title = "Use a blocklist", words = "filter p2p emule" },
				{ key = "ip_filter_path", title = "Blocklist file", control = "text", description = "A P2P or eMule .dat file on the engine's computer.", words = "filter p2p emule dat" },
			} },
			{ title = "Banned peers", rows = {
				{ key = "banned_IPs", title = "Banned addresses", control = "list", description = "One IPv4 or IPv6 address each.", words = "ban block ip" },
			} },
		} },
}

local NAV_GROUPS = {
	{ title = "Engine", pages = ENGINE },
	{ title = "Privacy", pages = { { id = "proxy", label = "Proxy", icon = "shield", about = "" } } },
	{ title = "Riptide", pages = {
		{ id = "server", label = "Server", icon = "server", about = "" },
		{ id = "changed", label = "Changed by you", icon = "history", about = "" },
	} },
}

local function set(key: string, value: any): any
	return { settings = { set = { [key] = value } } }
end

local function same(a: any, b: any): boolean
	if type(a) == "table" and type(b) == "table" then
		return table.concat(a, "\n") == table.concat(b, "\n")
	end
	return a == b
end

local function shown(setting: Setting, value: any): string
	if type(value) == "boolean" then
		return if value then "On" else "Off"
	elseif type(value) == "table" then
		return if #value == 0 then "None" else `{#value} entries`
	end
	for _, option in setting.options or {} do
		if option.id == value then
			return option.label
		end
	end
	if setting.unit and value == 0 then
		return "Unlimited"
	elseif value == "" then
		return "None"
	end
	return tostring(value) .. (if setting.unit then " " .. setting.unit else "")
end

local function control(setting: Setting, value: any, locked: boolean)
	local key = setting.key
	local kind = setting.control or "switch"
	if kind == "switch" then
		-- Anonymous mode can only be turned off.
		local off = locked or (key == "anonymous_mode" and not value)
		return switch { on = value == true, disabled = off, msg = if off then nil else set(key, not value), to = if off then nil else PROVIDER }
	elseif kind == "choice" then
		local options = {}
		for _, option in setting.options or {} do
			table.insert(options, { id = tostring(option.id), label = option.label, msg = set(key, option.id) })
		end
		return segmented { options = options, selected = tostring(value), small = true, to = PROVIDER }
	elseif kind == "list" then
		local items: { [any]: any } = { gap = "small", grow = true }
		for index, entry in value do
			local rest = table.clone(value)
			table.remove(rest, index)
			table.insert(items, ui.row { align = "center", ui.column { grow = true, ui.text { entry, truncate = true } },
				icon_button { icon = "x", tooltip = "Remove", size = "small", msg = set(key, rest), to = PROVIDER } })
		end
		table.insert(items, ui.input { id = "riptide-setting-" .. key, grow = true, placeholder = "Add one, then press Return",
			submit = { settings = { append = key } }, to = PROVIDER })
		return ui.column(items)
	end
	-- Saved on Return, or as focus leaves the field.
	local field = { settings = { field = key } }
	return ui.row { align = "center",
		ui.input { id = "riptide-setting-" .. key, value = tostring(value), disabled = locked,
			width = if kind == "number" then 110 else nil, grow = kind ~= "number",
			submit = field, blur = field, to = PROVIDER },
		setting.unit and ui.text { setting.unit, tone = "muted", size = "small" } or nil,
	}
end

local function row(setting: Setting, settings: any)
	local value = settings.values[setting.key]
	local why = settings.locks[setting.key]
	local kind = setting.control or "switch"
	return {
		title = setting.title, description = setting.description,
		disabled = why ~= nil, reason = why,
		stacked = kind == "list" or kind == "text",
		control = control(setting, value, why ~= nil),
	}
end

local function matches(setting: Setting, query: string): boolean
	local text = string.lower(`{setting.title} {setting.description or ""} {setting.words or ""} {setting.key}`)
	return string.find(text, query, 1, true) ~= nil
end

-- The sections of `page` the engine reports something of, rows filtered by `query`.
local function sections(page: Page, settings: any, query: string?): { any }
	local out = {}
	for _, section in page.sections or {} do
		local rows = {}
		for _, setting in section.rows or {} do
			if settings.values[setting.key] ~= nil and (not query or matches(setting, query)) then
				table.insert(rows, row(setting, settings))
			end
		end
		if #rows > 0 then
			table.insert(out, { title = if query then `{page.label} · {section.title}` else section.title, description = section.description, rows = rows })
		elseif section.opens and (not query or string.find(string.lower(section.title), query, 1, true)) then
			local opens = section.opens
			table.insert(out, { title = section.title, description = section.note, rows = {
				{ title = opens.label, control = ui.button { "Open…", small = true, variant = "outline", msg = opens.msg, to = opens.to } },
			} })
		elseif section.note and not query then
			table.insert(out, { title = section.title, description = section.note })
		end
	end
	return out
end

-- Every shown setting that differs from its default, each with a reset.
local function changed(settings: any): { any }
	local rows = {}
	for _, page in ENGINE do
		for _, section in page.sections or {} do
			for _, setting in section.rows or {} do
				local value, default = settings.values[setting.key], settings.defaults[setting.key]
				if value ~= nil and default ~= nil and not same(value, default) then
					local why = settings.locks[setting.key]
					table.insert(rows, {
						title = setting.title,
						description = `{page.label} · now {shown(setting, value)}, default {shown(setting, default)}`,
						disabled = why ~= nil, reason = why,
						control = ui.button { "Reset", small = true, variant = "outline", msg = set(setting.key, default), to = PROVIDER, disabled = why ~= nil },
					})
				end
			end
		end
	end
	return rows
end

local function find_page(id: string): Page?
	for _, group in NAV_GROUPS do
		for _, page in group.pages do
			if page.id == id then
				return page
			end
		end
	end
	return nil
end

local function title_of(key: string): string
	for _, page in ENGINE do
		for _, section in page.sections or {} do
			for _, setting in section.rows or {} do
				if setting.key == key then
					return setting.title
				end
			end
		end
	end
	return if string.sub(key, 1, 9) == "category:" then `{string.sub(key, 10)} folder` else key
end

local function categories(settings: any)
	local rows = {}
	for _, category in settings.categories or {} do
		table.insert(rows, {
			title = category.name, stacked = true,
			control = ui.input { id = "riptide-category-" .. category.name, value = category.path or "", grow = true,
				placeholder = "Default folder / " .. category.name,
				submit = { settings = { category = category.name } }, blur = { settings = { category = category.name } }, to = PROVIDER },
		})
	end
	return rows
end

local EXAMPLE_VALUES = {
	listen_port = 51413, upnp = true, max_connec = 200, max_connec_per_torrent = 100, max_uploads = 20,
	max_uploads_per_torrent = 4, bittorrent_protocol = 0, limit_utp_rate = true, limit_lan_peers = true,
	limit_tcp_overhead = false, dl_limit = 0, up_limit = 4096, alt_dl_limit = 10, alt_up_limit = 10,
	dht = true, pex = true, lsd = false, encryption = 1, anonymous_mode = false,
}
local EXAMPLE_DEFAULTS = {
	upnp = true, max_connec = 500, max_connec_per_torrent = 100, max_uploads = 20, max_uploads_per_torrent = 4,
	bittorrent_protocol = 0, limit_utp_rate = true, limit_lan_peers = true, limit_tcp_overhead = false,
	dl_limit = 0, up_limit = 0, alt_dl_limit = 10, alt_up_limit = 10, dht = true, pex = true, lsd = true,
	encryption = 0, anonymous_mode = false,
}

return component {
	title = "Riptide settings",
	category = "Data",
	icon = "settings",
	description = "Riptide's settings window: engine settings by page, search across them, and Changed by you.",
	props = {
		data = "Torrent provider (`app.torrent`), its `settings` read while the window is open",
		page = "The page shown: connection, speed, bittorrent, downloads, ipfilter, proxy, server, changed",
		query = "Search text; matching settings from every page replace the page",
		draft = "What was typed on the server page: url, username",
	},
	example = {
		page = "connection", query = "", draft = {},
		data = {
			engine = { kind = "qbittorrent", connected = true, url = "http://localhost:8080", name = "qBittorrent", version = "v5.0.2" },
			settings = {
				values = EXAMPLE_VALUES, defaults = EXAMPLE_DEFAULTS, categories = {},
				locks = { listen_port = "Port 51413 is the one the VPN forwards. Change it under VPN & Privacy.",
					upnp = "Off while the VPN guard binds the engine: UPnP would open a port on the home router." },
				saved = { "max_connec" }, undo = { "max_connec" },
			},
		},
	},
	build = function(props: any)
		local data = props.data
		local settings = data and data.settings
		local query = string.lower((string.gsub(props.query, "^%s+", "")))
		local connected = data ~= nil and data.engine.connected and settings ~= nil and next(settings.values or {}) ~= nil
		local count = if connected then #changed(settings) else 0
		local groups = {}
		for _, group in NAV_GROUPS do
			local items = {}
			for _, page in group.pages do
				local dot = if page.id == "changed" and count > 0 then true else nil
				table.insert(items, { id = page.id, label = if page.id == "changed" and count > 0 then `{page.label} ({count})` else page.label, icon = page.icon, dot = dot })
			end
			table.insert(groups, { title = group.title, items = items })
		end
		local nav = {
			-- The footer's buttons go to the provider; the pages stay here.
			to = "settings",
			groups = groups, selected = if query ~= "" then nil else props.page,
			search = search_field { id = "riptide-settings-search", value = props.query, placeholder = "Search settings", icon = true, change = "search", cancel = "clear-search" },
		}

		local page = find_page(props.page) or ENGINE[1]
		local title, subtitle, body, extra = page.label, page.about, {}, nil
		if query ~= "" then
			title, subtitle = "Search", `Settings matching “{props.query}”`
			if connected then
				for _, each in ENGINE do
					for _, section in sections(each, settings, query) do
						table.insert(body, section)
					end
				end
			end
			if #body == 0 then
				extra = ui.text { "No setting matches.", tone = "muted" }
			end
		elseif page.id == "server" then
			title, subtitle = "Connection to the server", "Which engine Riptide drives, and how it signs in."
			extra = riptide_server { data = data, draft = props.draft }
		elseif page.id == "proxy" then
			subtitle = "Riptide routes peers through the VPN guard, never around it."
			extra = ui.column { gap = "normal",
				ui.text { "A SOCKS5 proxy is one of the VPN guard's two routes, beside binding to the VPN's interface. It is set there, so the guard can check it before anything starts.", wrap = true },
				ui.row { ui.button { "Open VPN & Privacy", icon = "shield", variant = "outline", small = true, msg = "vpn-open", to = "statusbar" } },
			}
		elseif not connected then
			extra = ui.column { gap = "normal",
				ui.text { if data and data.engine.connected then "Reading the engine's settings…" else "Connect to an engine to change its settings.", tone = "muted" },
				ui.row { ui.button { "Connect to a server", small = true, variant = "outline", msg = { select = "server" } } },
			}
		elseif page.id == "changed" then
			subtitle = "Every setting that differs from its default. Reset puts the default back."
			local rows = changed(settings)
			if #rows > 0 then
				body = { { title = "Changed", rows = rows } }
			else
				extra = ui.text { "Everything is at its default.", tone = "muted" }
			end
		else
			body = sections(page, settings, nil)
			if page.id == "downloads" and #(settings.categories or {}) > 0 then
				table.insert(body, { title = "Category folders", description = "Empty: a folder named after the category in the default one.", rows = categories(settings) })
			end
		end

		local status, look = "Changes are saved as you make them.", "saved"
		local buttons = { { label = "Reload", msg = { settings = "read" }, variant = "ghost" } }
		if settings and settings.error then
			status, look = settings.error, "error"
		elseif settings and #(settings.saved or {}) > 0 then
			local names = {}
			for _, key in settings.saved do
				table.insert(names, title_of(key))
			end
			status = "Saved: " .. table.concat(names, ", ")
		end
		if settings and settings.undo then
			table.insert(buttons, { label = "Undo", msg = { settings = "undo" }, variant = "outline" })
		end
		return settings_page {
			nav = nav, title = title, subtitle = subtitle, sections = body,
			status = status, state = look, buttons = buttons, to = PROVIDER,
			extra,
		}
	end,
}
