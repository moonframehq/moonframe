-- The Search page: Torznab indexers (Prowlarr, Jackett) on the left with
-- the recent searches, and on the right one tab a search, its results in
-- one table, filtered by name, seeds and size. Add fetches the result and
-- opens the toolbar's Add dialog with it, so cross-seed matching and the
-- VPN guard apply as to any other add.
--
-- The provider keeps the indexers' API keys and the results' links: the
-- key field sends each edit to it alone (a secret input), and the page
-- only ever shows names, counts and masked addresses. What asks an
-- indexer or adds goes straight to the provider from the control clicked,
-- never from `update` (another mod could make it send).

local empty_state = use "empty-state"
local form_grid = use "form-grid"
local icon_button = use "icon-button"
local loading = use "loading"
local section = use "section"
local switch = use "switch"
local table_view = use "table"
local tabs = use "tabs"

type State = {
	name: string,
	url: string,
	-- Bumped to clear the indexer form once the provider added one.
	generation: number,
	acted: number?,
}

local PROVIDER = "provider:torrent"

local COLUMNS = {
	{ key = "name", title = "Name" },
	{ key = "category", title = "Category", width = 84, muted = true },
	{ key = "source", title = "Indexer", width = 130, muted = true },
	{ key = "size", title = "Size", width = 84, align = "right", mono = true },
	{ key = "seeds", title = "Seeds", width = 64, align = "right", mono = true },
	{ key = "peers", title = "Peers", width = 64, align = "right", mono = true },
	{ key = "date", title = "Added", width = 84, align = "right", muted = true },
	{ key = "add", title = "", width = 64, sortable = false },
}

local function view(change: any)
	return { { to = PROVIDER, msg = { search_view = change } } }
end

local function indexers_column(state: State, page: any)
	local list: { [any]: any } = { gap = "none" }
	for _, indexer in page.indexers do
		table.insert(list, ui.row {
			gap = "small",
			align = "center",
			style = { padding = { 4, 0 } },
			switch { small = true, on = indexer.enabled, msg = { search_toggle_indexer = indexer.id }, to = PROVIDER },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { indexer.name, weight = "medium", truncate = true },
				ui.text { indexer.url, size = "small", tone = "muted", truncate = true, tooltip = indexer.url },
			},
			icon_button { icon = "trash-2", tooltip = "Remove the indexer", size = "small", tone = "danger", msg = { search_remove_indexer = indexer.id }, to = PROVIDER },
		})
	end
	local can_add = state.url ~= ""
	local history: { [any]: any } = { gap = "none" }
	for _, query in page.history do
		table.insert(history, ui.item { query, msg = { search = query }, to = PROVIDER })
	end
	return ui.column {
		width = 300,
		gap = "normal",
		scroll = true,
		style = { padding = 12 },
		section {
			title = "Indexers",
			ui.column {
				gap = "small",
				#list > 0 and ui.column(list) or ui.text { "None yet. Add Prowlarr's or Jackett's Torznab address.", tone = "muted", size = "small", wrap = true },
				form_grid {
					label_width = 64,
					rows = {
						{ label = "Name", control = ui.input { id = `indexer-name-{state.generation}`, change = "name", placeholder = "Prowlarr", grow = true } },
						{ label = "Address", control = ui.input { id = `indexer-url-{state.generation}`, change = "url", placeholder = "http://localhost:9696/1/api", mono = true, grow = true } },
						{ label = "API key", control = ui.input { id = `indexer-key-{state.generation}`, secret = true, change = { indexer_key = true }, to = PROVIDER, grow = true } },
					},
				},
				ui.button {
					"Add indexer",
					icon = "plus",
					small = true,
					variant = "outline",
					disabled = not can_add,
					msg = if can_add then { search_indexer = { name = state.name, url = state.url } } else nil,
					to = if can_add then PROVIDER else nil,
				},
				ui.text { "Indexers away from this computer and its network are asked only through the VPN while the guard is on.", tone = "muted", size = "small", wrap = true },
			},
		},
		#history > 0 and section {
			title = "Recent searches",
			ui.column {
				gap = "small",
				ui.column(history),
				ui.button { "Clear", small = true, variant = "ghost", msg = { search_clear_history = true }, to = PROVIDER },
			},
		} or nil,
	}
end

local function filters(open: any)
	local function number(value: number): string
		return if value > 0 then tostring(value) else ""
	end
	return ui.row {
		gap = "small",
		align = "center",
		ui.input { id = `search-name-{open.id}`, value = open.name, change = "filter-name", placeholder = "Filter by name", grow = true },
		ui.text { "Seeds ≥", size = "small", tone = "muted" },
		ui.input { id = `search-seeds-{open.id}`, value = number(open.min_seeds), change = "filter-seeds", width = 56, mono = true },
		ui.text { "Size GB", size = "small", tone = "muted" },
		ui.input { id = `search-min-{open.id}`, value = number(open.min_size), change = "filter-min", placeholder = "min", width = 56, mono = true },
		ui.text { "–", tone = "muted" },
		ui.input { id = `search-max-{open.id}`, value = number(open.max_size), change = "filter-max", placeholder = "max", width = 56, mono = true },
	}
end

local function status(open: any)
	local parts: { [any]: any } = { gap = "small", align = "center" }
	if #open.waiting > 0 then
		table.insert(parts, loading { text = `Asking {table.concat(open.waiting, ", ")}…` })
	end
	table.insert(parts, ui.text { `{open.shown} of {open.found} results`, size = "small", tone = "muted" })
	for _, problem in open.errors do
		table.insert(parts, ui.text { problem, size = "small", tone = "danger", truncate = true, tooltip = problem })
	end
	return ui.row(parts)
end

local function results(page: any, fetching: boolean)
	local open = page.open
	if not open then
		return ui.column {
			grow = true,
			empty_state {
				icon = "search",
				title = "Search the indexers",
				message = if #page.indexers > 0 then "Each search opens a tab of its own." else "Add an indexer on the left first.",
			},
		}
	end
	local strip = {}
	for _, tab in page.tabs do
		table.insert(strip, {
			id = tostring(tab.id),
			label = tab.query,
			badge = tab.count,
			status = if tab.busy then "working" else nil,
		})
	end
	local rows = page.rows
	return ui.column {
		grow = true,
		gap = "small",
		tabs { tabs = strip, selected = tostring(open.id), variant = "underline" },
		filters(open),
		status(open),
		table_view {
			grow = true,
			zebra = true,
			columns = COLUMNS,
			count = #rows,
			event = "row",
			row = function(index: number)
				local row = rows[index]
				return {
					id = row.id,
					name = ui.row {
						gap = "small",
						align = "center",
						ui.icon { if row.magnet then "magnet" else "file", tone = "muted" },
						ui.text { row.name, truncate = true, tooltip = row.name },
					},
					category = row.category,
					source = row.source,
					size = row.size,
					seeds = row.seeds,
					peers = row.peers,
					date = row.date,
					add = ui.button {
						"Add",
						small = true,
						variant = "ghost",
						disabled = fetching,
						msg = { search_add = row.id },
						to = PROVIDER,
					},
				}
			end,
			scroll_to = { row = 1, seq = { open.id, open.name, open.sort, open.descending } },
			sort = open.sort,
			descending = open.descending,
			empty = if open.found > 0 then "No result passes these filters" elseif #open.waiting > 0 then "Waiting for the indexers…" else "Nothing found",
		},
	}
end

return mod<<State>> {
	region = "search",
	subscribe = { "provider/torrent" },
	title = "Search",

	init = function()
		return { name = "", url = "", generation = 0 }
	end,

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "provider/torrent" then
			local acted = msg.value and msg.value.acted
			if acted and acted.seq ~= state.acted then
				if state.acted ~= nil and acted.kind == "search_indexer" then
					state.name, state.url = "", ""
					state.generation += 1
				end
				state.acted = acted.seq
			end
			return state
		end
		if type(msg) == "table" then
			if msg.search_ready then
				-- Fetched by the provider for this mod: open the Add dialog.
				local ready = msg.search_ready
				if ready.files then
					return state, { { to = "toolbar", msg = { files = ready.files } } }
				elseif ready.links then
					return state, { { to = "toolbar", msg = { add_links = ready.links } } }
				end
			elseif msg.msg == "name" then
				state.name = msg.value or ""
			elseif msg.msg == "url" then
				state.url = msg.value or ""
			elseif msg.msg == "filter-name" then
				return state, view { name = msg.value or "" }
			elseif msg.msg == "filter-seeds" then
				return state, view { min_seeds = msg.value or "" }
			elseif msg.msg == "filter-min" then
				return state, view { min_size = msg.value or "" }
			elseif msg.msg == "filter-max" then
				return state, view { max_size = msg.value or "" }
			elseif msg.sort then
				return state, view { sort = msg.sort }
			elseif msg.select then
				return state, view { tab = tonumber(msg.select) }
			elseif msg.close then
				return state, view { close = tonumber(msg.close) }
			end
		end
		return state
	end,

	view = function(state, app)
		local torrent = app.torrent
		local page = torrent and torrent.search
		if not page then
			return loading { block = true, text = "Reading the indexers…" }
		end
		return ui.row {
			grow = true,
			gap = "none",
			indexers_column(state, page),
			ui.divider(),
			ui.column {
				grow = true,
				gap = "small",
				style = { padding = 12 },
				ui.row {
					gap = "small",
					ui.input {
						id = "search-query",
						placeholder = "Search the indexers",
						change = { search_text = true },
						submit = { search = true },
						to = PROVIDER,
						grow = true,
					},
					ui.button { "Search", icon = "search", variant = "primary", small = true, msg = { search = true }, to = PROVIDER },
				},
				results(page, page.fetching),
			},
		}
	end,
}
