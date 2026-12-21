-- Actions stay on the controls that authorize them. No mod can send an
-- update to the toolbar to make it change a server or touch a file.
local dialog = use "dialog"
local form_grid = use "form-grid"
local progress = use "progress"

local PROVIDER = "provider:torrent"
local TITLES = {
	settings = "Settings", import = "Import from qBittorrent", manage = "Manage torrents",
	export = "Export .torrent", category = "Change category", tags = "Edit tags", move = "Move storage", rename = "Rename file",
}

local function action(label: string, msg: any, disabled: boolean?)
	return ui.button { label, small = true, variant = "outline", msg = msg, to = PROVIDER, disabled = disabled }
end

local function field(draft: any, key: string, hint: string)
	return ui.input {
		id = "riptide-" .. key, grow = true, value = draft[key] or "", placeholder = hint,
		change = { edit = key },
	}
end

local function settings(draft: any, data: any)
	local current = data.preferences or {}
	local rows: { any } = {}
	if data.engine.kind == "qbittorrent" then
		table.insert(rows, { label = "Web UI", control = field(draft, "url", data.engine.url) })
		table.insert(rows, { label = "Username", control = field(draft, "username", "Blank for no authentication") })
		table.insert(rows, { label = "Password", control = ui.input {
			id = "server-secret", secret = true, grow = true, placeholder = "Session only",
			change = { password_for = draft.url or data.engine.url }, to = PROVIDER,
		} })
		table.insert(rows, { label = "Session", hint = "Use HTTPS outside localhost. Plain HTTP sends your password unencrypted.",
			control = action("Connect", { connection = { url = draft.url or data.engine.url, username = draft.username or "" } }) })
	end
	if data.engine.connected then
		table.insert(rows, { label = "Downloads", control = field(draft, "save_path", current.save_path or "Default download folder") })
		for _, entry in { { "dl_limit", "Download" }, { "up_limit", "Upload" }, { "alt_dl_limit", "Alt. down" }, { "alt_up_limit", "Alt. up" } } do
			local key = entry[1]
			table.insert(rows, { label = entry[2], control = field(draft, key, tostring(current[key] or "Unchanged") .. " KiB/s") })
		end
		table.insert(rows, { label = "KiB/s", hint = "0 means unlimited. Empty fields stay unchanged.",
			control = action("Save downloads and limits", { preferences = {
				save_path = draft.save_path, dl_limit = draft.dl_limit, up_limit = draft.up_limit,
				alt_dl_limit = draft.alt_dl_limit, alt_up_limit = draft.alt_up_limit,
			} }) })
		table.insert(rows, { label = "Queue", control = ui.button { "Queue and share limits…", small = true, variant = "outline", msg = { panel = "queueing" } } })
	end
	return form_grid { label_width = 112, rows = rows }
end

local function migration(data: any)
	if data.engine.kind ~= "native" then
		return ui.text { "Import is available in a torrent-native build running with RIPTIDE_ENGINE=native. The source must be a local qBittorrent." }
	end
	local plan = data.migration
	local function command(label: string, kind: string)
		return action(label, { import_qbittorrent = kind })
	end
	local items: { [any]: any } = { gap = "normal",
		ui.text { "Only completed torrents with matching local files can be imported. Existing copies and magnets waiting for metadata are skipped." },
		ui.text { "Copies stay stopped. Before starting them, confirm the original is stopped and the tracker allows Riptide.", tone = "warning" },
	}
	if plan then
		table.insert(items, ui.text { `{plan.source} · {plan.total} torrents`, weight = "semibold" })
		table.insert(items, progress { value = plan.done / math.max(1, plan.total), detail = `{plan.done} of {plan.total}` })
		table.insert(items, ui.text { `{plan.copied} copied · {plan.skipped} skipped · {plan.issues} issues` })
		for _, item in plan.sample do
			table.insert(items, ui.text { `{item.name} · {item.path}`, truncate = true, size = "small", tone = "muted" })
		end
		if plan.last then
			table.insert(items, ui.text { plan.last, tone = "danger" })
			table.insert(items, ui.button { "Copy issues (first 100)", small = true, copy = plan.report })
		end
		if plan.running then
			table.insert(items, ui.text { "Import pauses while the VPN guard holds transfers. Closing this dialog leaves the import running." })
			table.insert(items, command("Cancel remaining imports", "cancel"))
		elseif plan.done == 0 and plan.total > 0 then
			table.insert(items, ui.row {
				command("Copy only", "copy"),
				command("Copy and stop each original", "move"),
			})
		end
	end
	if not plan or not plan.running then
		table.insert(items, command(if plan then "Refresh preview" else "Preview import", "preview"))
	end
	return ui.column(items)
end

local function editor(panel: any, data: any)
	local kind, draft, hashes = panel.kind, panel.draft, panel.hashes
	local value = draft.value or ""
	local function switch(label: string, next_panel: string)
		return ui.button { label, small = true, variant = "outline", msg = { panel = next_panel, hashes = hashes, index = panel.index } }
	end
	if kind == "settings" then
		return settings(draft, data)
	elseif kind == "import" then
		return migration(data)
	elseif kind == "manage" then
		return ui.column {
			gap = "normal",
			ui.row {
				action("Start", { start = hashes }), action("Stop", { stop = hashes }),
				action("Announce", { reannounce = hashes }), action("Recheck", { recheck = hashes }),
			},
			ui.row { switch("Category…", "category"), switch("Tags…", "tags"), switch("Move storage…", "move"), switch("Remove…", "remove") },
			#hashes == 1 and ui.row {
				action("Open local folder", { manage = { kind = "reveal", hashes = hashes } }),
				switch("Export .torrent…", "export"),
				ui.button { "Copy info hash", small = true, variant = "ghost", copy = hashes[1] },
			} or nil,
		}
	elseif kind == "category" then
		local options: { [any]: any } = { gap = "small", height = 240, scroll = true }
		table.insert(options, action("Clear category", { set_category = { hashes = hashes, category = "" } }))
		for _, item in data.filters.categories do
			if item.id ~= "" then
				table.insert(options, action(item.label, { set_category = { hashes = hashes, category = item.id } }))
			end
		end
		return ui.column(options)
	elseif kind == "tags" then
		return ui.column {
			field(draft, "value", "Comma-separated tags"),
			ui.row {
				action("Add tags", { tags = { hashes = hashes, add = value } }, value == ""),
				action("Remove tags", { tags = { hashes = hashes, remove = value } }, value == ""),
			},
		}
	end
	local rename = kind == "rename"
	local export = kind == "export"
	return ui.column {
		export and ui.text { "Choose a local folder. The file is named by its info hash and may contain a private tracker passkey.", tone = "warning" } or nil,
		rename and ui.text { panel.old, truncate = true, tone = "muted" } or nil,
		ui.row {
			field(draft, "value", if rename then "New file name" elseif export then "Local export folder" else "Absolute folder on the download server"),
			not rename and ui.button { "Browse…", msg = "pick-move", variant = "outline" } or nil,
		},
		action(if rename then "Rename" elseif export then "Export" else "Move files", { manage = { kind = kind, hashes = hashes, value = value, old = panel.old } }, value == ""),
	}
end

return component {
	title = "Riptide settings and torrent actions",
	category = "Data",
	icon = "settings",
	description = "Connection, downloads, bandwidth, import and file management for Riptide.",
	props = { panel = "Open editor and its draft", data = "Torrent provider", subject = "Selection summary" },
	example = {
		panel = { kind = "settings", draft = {} },
		data = { engine = { kind = "qbittorrent", connected = true, url = "http://localhost:8080" } },
	},
	build = function(props: any)
		local panel = props.panel
		if not panel or not TITLES[panel.kind] then
			return ui.column {}
		end
		return dialog {
			open = true, dismiss = "close-panel", title = TITLES[panel.kind],
			subtitle = props.subject, size = "large",
			editor(panel, props.data),
			props.data.action_error and ui.text { props.data.action_error, tone = "danger", size = "small" } or nil,
		}
	end,
}
