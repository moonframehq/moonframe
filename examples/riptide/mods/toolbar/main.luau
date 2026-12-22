-- The toolbar: Add, the actions on the selected torrent (start, stop,
-- reannounce, recheck, remove), the search, and which qBittorrent this is.
-- It owns the Add dialog (magnet links, .torrent files picked or dropped on
-- the list, category, tags, options) and the question before removing,
-- which warns when a private torrent could count as a hit and run. A
-- .torrent added shows what it holds once "Look inside" is clicked, and
-- when the same files are already
-- seeded under another tracker it offers to cross-seed them: added where
-- they are, each .torrent at its own match's folder, checked first and
-- started only when every piece is there, so nothing downloads over them.
-- It also owns the Create dialog (riptide-create), and the queue's
-- (riptide-queue: queue moves, and the queue's and share limits).
--
-- What adds, removes, creates or reads files goes straight to the
-- provider from the button clicked, never from `update`: another mod could
-- send this one a message to make it. A dialog closes once the provider says it acted
-- (`acted`, on its topic).

local checkbox = use "checkbox"
local chips = use "chips"
local dialog = use "dialog"
local dropdown = use "dropdown"
local file_card = use "file-card"
local form_grid = use "form-grid"
local icon_button = use "icon-button"
local riptide_create = use "riptide-create"
local manage = use "riptide-manage"
local riptide_queue = use "riptide-queue"
local search = use "search-field"
local search_help = use "riptide-search-help"

type State = {
	query: string,
	-- Find (⌘F) asked the search field to take focus; it lets go once
	-- the field loses it, so the next Find asks again.
	finding: boolean,
	other_page: boolean?,
	server: string?,
	adding: boolean,
	links: string,
	files: { string },
	category: string,
	tags: { string },
	-- nil: the engine's "Add torrents stopped" decides.
	start: boolean?,
	add_stopped: boolean?,
	sequential: boolean,
	first_last: boolean,
	skip_check: boolean,
	category_open: boolean,
	panel: any,
	destination: string,
	retry: string?,
	delete_files: boolean,
	-- Cross-seeding: the seeded torrent (its hash) each picked .torrent's
	-- content is that of, by the .torrent's path. The provider finds the
	-- folder from that torrent itself.
	cross: { [string]: string },
	-- The provider's last `acted.seq` seen.
	acted: number?,
	-- What the picked .torrent files hold: the provider answers this mod
	-- alone (it publishes none of it).
	inspected: any,
	-- The Create dialog.
	creating: boolean,
	create: {
		source: string,
		trackers: string,
		private: boolean,
		tag: string,
		comment: string,
		seed: boolean,
		category: string,
		category_open: boolean,
	},
}

-- Whether the Add dialog starts what it adds: the user's choice, else the
-- engine's saved "Add torrents stopped".
local function starts(state: State): boolean
	if state.start == nil then
		return not state.add_stopped
	end
	return state.start
end

local function fresh_add(state: State)
	state.links = ""
	state.destination = ""
	state.retry = nil
	state.files = {}
	state.tags = {}
	state.start = nil
	state.sequential = false
	state.first_last = false
	state.skip_check = false
	state.category_open = false
	state.cross = {}
	state.inspected = nil
end

local function fresh_create(state: State)
	local keep = state.create
	state.create = {
		source = "",
		-- The trackers and tag are kept: one tends to create for the same one.
		trackers = keep and keep.trackers or "",
		private = true,
		tag = keep and keep.tag or "",
		comment = "",
		seed = true,
		category = keep and keep.category or "",
		category_open = false,
	}
end

local function base_name(path: string): string
	return string.match(path, "[^/\\]+$") or path
end

local function torrent(msg: any): any
	return { to = "provider:torrent", msg = msg }
end

-- What a picked .torrent holds, and the offer to cross-seed it.
local function preview(state: State, path: string, index: number, info: any)
	if not info or info.error then
		return file_card {
			name = base_name(path),
			detail = info and info.error or path,
			layout = "row",
			remove = { unpick = index },
		}
	end
	local words = { info.size }
	if info.private then
		table.insert(words, "private")
	end
	if #info.trackers > 0 then
		table.insert(words, info.trackers[1])
	end
	if info.source ~= "" then
		table.insert(words, `source {info.source}`)
	end
	local offers: { [any]: any } = { gap = "small" }
	table.insert(offers, file_card { name = info.name, detail = table.concat(words, " · "), layout = "row", remove = { unpick = index } })
	if info.already then
		table.insert(offers, ui.text { "Already in qBittorrent: adding it again does nothing.", tone = "warning", size = "small" })
	end
	for _, match in info.matches or {} do
		table.insert(offers, checkbox {
			label = `Cross-seed from {match.name}{match.tracker ~= "" and " on " .. match.tracker or ""}`,
			description = `Seed from {match.save_path}: its files are checked first, and nothing downloads`,
			checked = state.cross[path] == match.hash,
			msg = { cross = match.hash, path = path },
		})
	end
	return ui.column(offers)
end

-- The Add dialog's body.
local function add_body(state: State, filters: any, inspected: any)
	local categories = { { id = "", label = "None" } }
	for _, item in filters.categories or {} do
		if item.id ~= "" then
			table.insert(categories, { id = item.id, label = item.label })
		end
	end
	local tags = {}
	for _, item in filters.tags or {} do
		if item.id ~= "" then
			table.insert(tags, { id = item.id, label = item.label })
		end
	end
	local by_path = {}
	for _, info in inspected or {} do
		by_path[info.path] = info
	end
	local files: { [any]: any } = { gap = "normal" }
	for index, path in state.files do
		table.insert(files, preview(state, path, index, by_path[path]))
	end
	return ui.column {
		gap = "large",
		ui.input {
			id = "riptide-add-links",
			value = state.links,
			multiline = true,
			rows = 3,
			max_rows = 8,
			mono = true,
			focus = true,
			placeholder = "Magnet links or .torrent URLs, one a line",
			change = "links",
		},
		ui.row {
			gap = "small",
			align = "center",
			ui.button { "Choose .torrent files…", icon = "file", small = true, variant = "outline", msg = "pick" },
			ui.text { "or drop them on the list", tone = "muted", size = "small" },
		},
		state.retry and ui.text { state.retry, tone = "danger" } or nil,
		#files > 0 and ui.column(files) or nil,
		ui.row {
			ui.input { id = "riptide-destination", grow = true, value = state.destination, change = "destination", placeholder = "Destination on server (default or category folder)" },
			ui.button { "Browse…", small = true, variant = "outline", msg = "pick-destination" },
		},
		-- What the files hold and the cross-seeds they offer are read on a
		-- click, sent straight to the provider: never on what a message
		-- named alone.
		#state.files > 0 and inspected == nil and ui.button {
			"Look inside and find cross-seeds",
			icon = "search",
			small = true,
			variant = "outline",
			msg = { inspect = state.files },
			to = "provider:torrent",
		} or nil,
		form_grid {
			label_width = 100,
			rows = {
				{
					label = "Category",
					control = dropdown {
						icon = "folder",
						options = categories,
						selected = state.category,
						value = state.category == "" and "None" or state.category,
						open = state.category_open,
						toggle = "category-menu",
						dismiss = "category-close",
						event = "category",
						trigger_width = 220,
					},
					hint = "Explicit destinations override the category. Cross-seeds use the matched folder.",
				},
				#tags > 0 and {
					label = "Tags",
					control = chips { chips = tags, selected = state.tags, event = "tag" },
				} or nil,
				{
					label = "Options",
					control = ui.column {
						gap = "small",
						checkbox { label = "Start now", checked = starts(state), msg = "toggle-start" },
						checkbox { label = "Download in order (to play while it comes)", checked = state.sequential, msg = "toggle-sequential" },
						checkbox { label = "First and last pieces first", checked = state.first_last, msg = "toggle-first-last" },
						checkbox {
							label = "Skip hash check",
							description = "The files are already there, as when cross-seeding",
							checked = state.skip_check,
							msg = "toggle-skip",
						},
					},
				},
			},
		},
	}
end

-- Send one item per result, so retrying never resubmits a successful add.
local function adds(state: State, review: boolean?): { any }
	local list = {}
	local function entry(path: string?, link: string?)
		local from = path and state.cross[path]
		table.insert(list, {
			links = link, files = if path then { path } else nil,
			category = state.category, tags = state.tags, cross_from = from,
			stopped = review or not starts(state), skip_check = not review and state.skip_check, sequential = state.sequential, first_last = state.first_last,
			destination = state.destination,
		})
	end
	for line in string.gmatch(state.links, "[^\r\n]+") do
		if string.find(line, "%S") then
			entry(nil, line)
		end
	end
	for _, path in state.files do
		entry(path, nil)
	end
	return list
end

local function retry(state: State, indices: { number })
	local sent = adds(state)
	local links, files = {}, {}
	for _, index in indices do
		local item = sent[index]
		if item and item.links then
			table.insert(links, item.links)
		elseif item and item.files then
			table.insert(files, item.files[1])
		end
	end
	state.files = files
	state.links = table.concat(links, "\n")
	state.retry = `{#indices} of {#sent} failed. Only failed items remain.`
end

-- A batch stays in Rust. A single context-menu target is pinned by hash,
-- so sorting or filtering cannot redirect the action to another torrent.
-- Remove all in a filter waits for the provider to answer its ticket: the
-- selection is then the filter's, sent as a batch the provider refuses
-- once it changes.
local function targets(data: any, panel: any): any
	local ids = panel and panel.hashes
	local selection = data.selection
	if panel and panel.ticket then
		if selection and data.list and data.list.ticket == panel.ticket then
			return { hashes = selection.hashes, name = selection.name, risk = selection.risk, valid = true }
		end
		return { hashes = {}, name = "", risk = 0, valid = false }
	end
	if selection and (not ids or (ids.batch and ids.batch == selection.hashes.batch)
		or (ids[1] and #ids == 1 and ids[1] == selection.hashes[1])) then
		return { hashes = selection.hashes, name = selection.name, risk = selection.risk, valid = true }
	end
	if ids and #ids == 1 then
		local row = if panel.index then data.rows[panel.index] else data.selected
		if row and row.id == ids[1] then
			return { hashes = ids, name = row.name, risk = if row.hit_and_run then 1 else 0, valid = true }
		end
	end
	return { hashes = {}, name = "", risk = 0, valid = false }
end

local function remove_question(state: State, selected: any)
	local message = "Files stay on disk unless you choose to delete them."
	if selected.risk > 0 then
		message = `{selected.risk} torrent(s) still have seeding obligations. Review Trackers before removing them.`
	end
	return dialog {
		open = true, dismiss = "remove-cancel", title = `Remove {selected.name}?`,
		icon = "trash-2", tone = "danger", size = "medium", plain = true,
		actions = {
			ui.button { "Cancel", msg = "remove-cancel", variant = "ghost" },
			ui.button {
				state.delete_files and "Remove with files" or "Remove",
				msg = { remove = { hashes = selected.hashes, files = state.delete_files } },
				to = "provider:torrent", variant = "danger", disabled = not selected.valid,
			},
		},
		ui.text { message, tone = if selected.risk > 0 then "warning" else "muted" },
		checkbox { label = "Also delete files from disk", checked = state.delete_files, msg = "toggle-delete" },
	}
end

-- The Create dialog around riptide-create, its buttons following the job.
local function create_dialog(state: State, torrent_data: any)
	local creating = torrent_data.creating
	local running = creating ~= nil and not creating.finished
	local done = creating ~= nil and creating.finished
	local create = state.create
	local actions
	if running then
		actions = { ui.button { "Cancel", msg = { cancel_create = true }, to = "provider:torrent", variant = "ghost" } }
	elseif done then
		actions = { ui.button { "Done", msg = "close-create", variant = "primary" } }
	else
		local ready = create.source ~= ""
		actions = {
			ui.button { "Cancel", msg = "close-create", variant = "ghost" },
			ui.button {
				"Create",
				variant = "primary",
				disabled = not ready,
				msg = if ready
					then {
						create = {
							source = create.source,
							trackers = create.trackers,
							private = create.private,
							tag = create.tag,
							comment = create.comment,
							seed = create.seed,
							category = create.category,
						},
					}
					else nil,
				to = if ready then "provider:torrent" else nil,
			},
		}
	end
	return dialog {
		open = state.creating,
		dismiss = "close-create",
		title = "Create a torrent",
		icon = "square-pen",
		size = "large",
		actions = actions,
		riptide_create {
			source = create.source,
			trackers = create.trackers,
			private = create.private,
			tag = create.tag,
			comment = create.comment,
			seed = create.seed,
			category = create.category,
			category_open = create.category_open,
			categories = (torrent_data.filters and torrent_data.filters.categories) or {},
			creating = creating,
			to = "toolbar",
		},
	}
end

return mod<<State>> {
	region = "top",
	title = "Toolbar",
	subscribe = { "provider/torrent" },

	init = function(previous)
		local state = previous or {} :: any
		state.query = state.query or ""
		state.finding = false
		state.category = state.category or ""
		state.adding = false
		state.panel = nil
		state.delete_files = false
		state.creating = false
		fresh_add(state)
		fresh_create(state)
		return state
	end,

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "provider/torrent" then
			-- The provider acted on what a dialog sent: close that dialog.
			local url = msg.value and msg.value.engine and msg.value.engine.url
			if state.server and state.server ~= url then
				state.adding, state.creating, state.delete_files = false, false, false
				state.panel = nil
				state.query, state.category = "", ""
				fresh_add(state)
				fresh_create(state)
			end
			state.server = url
			state.add_stopped = msg.value and msg.value.add_stopped == true
			local acted = msg.value and msg.value.acted
			if msg.value and msg.value.choice and msg.value.choice.page == "torrents" and state.other_page then
				state.query = msg.value.choice.query
			end
			state.other_page = msg.value and msg.value.choice and msg.value.choice.page ~= "torrents"
			if acted and acted.seq ~= state.acted then
				if state.acted ~= nil then
					if acted.kind == "add" then
						state.adding = false
						fresh_add(state)
					elseif acted.kind == "remove" or acted.kind == "connection" or acted.kind == "preferences" or acted.kind == "manage" or acted.kind == "tags" or acted.kind == "set_category" then
						state.panel = nil
					end
				end
				state.acted = acted.seq
			end
			return state
		end
		if type(msg) == "table" and msg.inspected ~= nil then
			state.inspected = msg.inspected
			return state
		end
		if type(msg) == "table" then
			if msg.panel then
				state.panel = { kind = msg.panel, hashes = msg.hashes, index = msg.index, old = msg.old, ticket = msg.ticket, draft = {} }
				state.delete_files = false
				if msg.ticket then
					-- The provider clears the search to show the whole filter.
					state.query = ""
				end
				if msg.panel == "queueing" then
					return state, { torrent { queueing = "read" } }
				end
			elseif msg.retry_add then
				retry(state, msg.retry_add)
			elseif msg.edit and state.panel then
				state.panel.draft[msg.edit] = msg.value
			elseif msg.msg == "destination" then
				state.destination = msg.value or ""
			elseif msg.reply == "destination" and msg.paths and msg.paths[1] then
				state.destination = msg.paths[1]
			elseif msg.reply == "move" and state.panel and msg.paths and msg.paths[1] then
				state.panel.draft.value = msg.paths[1]
			elseif msg.msg == "search-blur" then
				state.finding = false
			elseif msg.msg == "query" then
				state.query = msg.value or ""
				return state, { torrent { query = state.query } }
			elseif msg.msg == "links" then
				state.links = msg.value or ""
			elseif type(msg.add_links) == "string" then
				state.links, state.adding = msg.add_links, true
			elseif msg.reply == "picked" or msg.files then
				-- Picked in the system's panel, or dropped on the list.
				for _, path in msg.paths or msg.files or {} do
					if string.lower(string.sub(path, -8)) == ".torrent" and not table.find(state.files, path) then
						table.insert(state.files, path)
					end
				end
				state.adding = state.adding or #state.files > 0
				-- Listed by name only: reading them waits for a click on
				-- "Look inside" (another mod could have sent this).
				state.inspected = nil
			elseif msg.unpick then
				local path = state.files[msg.unpick]
				if path then
					state.cross[path] = nil
				end
				table.remove(state.files, msg.unpick)
				state.inspected = nil
			elseif msg.cross and msg.path then
				state.cross[msg.path] = if state.cross[msg.path] == msg.cross then nil else msg.cross
			elseif msg.reply == "create-source" and msg.paths and msg.paths[1] then
				state.create.source = msg.paths[1]
			elseif msg.msg == "create-trackers" then
				state.create.trackers = msg.value or ""
			elseif msg.msg == "create-tag" then
				state.create.tag = msg.value or ""
			elseif msg.msg == "create-comment" then
				state.create.comment = msg.value or ""
			elseif msg.create_category ~= nil then
				state.create.category = msg.create_category
				state.create.category_open = false
			elseif msg.category ~= nil then
				state.category = msg.category
				state.category_open = false
			elseif msg.tag then
				local at = table.find(state.tags, msg.tag)
				if at then
					table.remove(state.tags, at)
				else
					table.insert(state.tags, msg.tag)
				end
			end
			return state
		end
		if msg == "clear" then
			state.query = ""
			return state, { torrent { query = "" } }
		elseif msg == "find" then
			state.finding = true
			if state.other_page then
				return state, { { to = "shell", msg = { activity = "torrents" } } }
			end
		elseif msg == "open-add" then
			fresh_add(state)
			state.adding = true
		elseif msg == "close-add" then
			state.adding = false
			fresh_add(state)
		elseif msg == "pick" then
			return state, { { to = "app:pick", msg = { kind = "open", types = { "torrent" }, multiple = true, reply = "picked" } } }
		elseif msg == "category-menu" then
			state.category_open = not state.category_open
		elseif msg == "category-close" then
			state.category_open = false
		elseif msg == "toggle-start" then
			state.start = not starts(state)
		elseif msg == "toggle-sequential" then
			state.sequential = not state.sequential
		elseif msg == "toggle-first-last" then
			state.first_last = not state.first_last
		elseif msg == "toggle-skip" then
			state.skip_check = not state.skip_check
		elseif msg == "open-create" then
			fresh_create(state)
			state.creating = true
			return state, { torrent { forget_created = true } }
		elseif msg == "close-create" then
			state.creating = false
			return state, { torrent { forget_created = true } }
		elseif msg == "create-pick-file" then
			return state, { { to = "app:pick", msg = { kind = "open", reply = "create-source" } } }
		elseif msg == "create-pick-folder" then
			return state, { { to = "app:pick", msg = { kind = "folder", reply = "create-source" } } }
		elseif msg == "create-private" then
			state.create.private = not state.create.private
		elseif msg == "create-seed" then
			state.create.seed = not state.create.seed
		elseif msg == "create-category-menu" then
			state.create.category_open = not state.create.category_open
		elseif msg == "create-category-close" then
			state.create.category_open = false
		elseif msg == "pick-move" or msg == "pick-destination" then
			return state, { { to = "app:pick", msg = { kind = "folder", reply = if msg == "pick-move" then "move" else "destination" } } }
		elseif msg == "settings" then
			return state, { { to = "settings", msg = "open" } }
		elseif msg == "remove" or msg == "import" then
			state.panel = { kind = msg, draft = {} }
			state.delete_files = false
		elseif msg == "remove-cancel" or msg == "close-panel" then
			state.panel = nil
		elseif msg == "toggle-delete" then
			state.delete_files = not state.delete_files
		end
		return state
	end,

	view = function(state, app)
		local torrent_data = app.torrent
		local engine = torrent_data and torrent_data.engine
		local selected = targets(torrent_data or { rows = {} }, nil)
		local panel = state.panel
		local subject = panel and torrent_data and targets(torrent_data, panel)
		local editor
		if panel and subject and (not (panel.hashes or panel.ticket) or subject.valid) then
			if panel.kind == "remove" then
				editor = remove_question(state, subject)
			elseif panel.kind == "queue" or panel.kind == "queueing" then
				editor = riptide_queue { panel = panel, data = torrent_data, subject = if panel.hashes then subject.name else nil }
			else
				editor = manage { panel = panel, data = torrent_data, subject = if panel.hashes then subject.name else nil }
			end
		end
		local label = engine and engine.name or "qBittorrent"
		if engine and engine.version ~= "" then
			label = `{engine.name} {engine.version}`
		end
		local connected = engine ~= nil and engine.connected
		local none = not connected or not selected.valid
		local review
		if state.adding and #state.files == 1 and not state.cross[state.files[1]] and not string.find(state.links, "%S") then
			local info = state.inspected and state.inspected[1]
			if info and info.path == state.files[1] and info.hash and not info.already then
				review = ui.button {
					"Add stopped and choose files", variant = "outline", to = "provider:torrent",
					msg = { add = adds(state, true), review_files = info.hash },
				}
			end
		end
		local can_add = string.find(state.links, "%S") ~= nil or #state.files > 0
		return ui.row {
			grow = true,
			gap = "small",
			align = "center",
			style = { padding = { 8, 12 } },
			ui.icon { "share", tone = "accent" },
			ui.text { "Riptide", weight = "semibold" },
			ui.text { "·", tone = "muted" },
			ui.text { if torrent_data and #torrent_data.checked > 0 then `{#torrent_data.checked} checked` else label, tone = "muted", size = "small" },
			ui.divider(),
			ui.button { "Add", icon = "plus", small = true, variant = "primary", msg = "open-add", disabled = not connected },
			icon_button { icon = "square-pen", tooltip = "Create a torrent", size = "small", msg = "open-create" },
			icon_button { icon = "play", tooltip = "Start", size = "small", disabled = none, msg = { start = selected.hashes }, to = "provider:torrent" },
			icon_button { icon = "pause", tooltip = "Stop", size = "small", disabled = none, msg = { stop = selected.hashes }, to = "provider:torrent" },
			icon_button { icon = "refresh-cw", tooltip = "Announce again to its trackers", size = "small", disabled = none, msg = { reannounce = selected.hashes }, to = "provider:torrent" },
			icon_button { icon = "list-checks", tooltip = "Check its files again", size = "small", disabled = none, msg = { recheck = selected.hashes }, to = "provider:torrent" },
			icon_button { icon = "trash-2", tooltip = "Remove", size = "small", tone = "danger", disabled = none, msg = { panel = "remove", hashes = selected.hashes } },
			icon_button { icon = "list-ordered", tooltip = "Move in the queue", size = "small", disabled = none, msg = { panel = "queue", hashes = selected.hashes } },
			icon_button { icon = "ellipsis", tooltip = "Manage selection", size = "small", disabled = none, msg = { panel = "manage", hashes = selected.hashes } },
			icon_button { icon = "settings", tooltip = "Settings", size = "small", msg = "settings" },
			ui.spacer(),
			search {
				id = "riptide-search",
				focus = state.finding,
				blur = "search-blur",
				value = state.query,
				placeholder = "Filter torrents…",
				icon = true,
				width = 280,
				change = "query",
				cancel = "clear",
			},
			search_help {},
			icon_button {
				icon = "rotate-ccw",
				tooltip = "Reconnect to qBittorrent",
				size = "small",
				msg = { reconnect = true },
				to = "provider:torrent",
			},
			torrent_data and dialog {
				open = state.adding,
				dismiss = "close-add",
				title = "Add torrents",
				height = 470,
				icon = "plus",
				size = "large",
				actions = {
					ui.button { "Cancel", msg = "close-add", variant = "ghost" },
					ui.button {
						"Add",
						variant = "primary",
						disabled = not can_add,
						msg = if can_add then { add = adds(state) } else nil,
						to = if can_add then "provider:torrent" else nil,
					},
					review,
				},
				add_body(state, torrent_data.filters or {}, state.inspected),
			} or nil,
			torrent_data and create_dialog(state, torrent_data) or nil,
			editor,
		}
	end,
}
