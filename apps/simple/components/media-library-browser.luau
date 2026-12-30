local icon_button = use "icon-button"
local search_field = use "search-field"
local catalogue: any = use "media-library-catalogue" {}

local tabs = { "All", "Albums", "Artists", "Films", "Seasons", "Favorites", "Resume" }
local PAGE: number = catalogue.pageSize
local colors = {
	{ "#194550", "#498d82" }, { "#582c46", "#b87765" }, { "#34325e", "#7777ab" },
	{ "#6d381e", "#bd9049" }, { "#193853", "#598dbc" },
}

local function artwork(item: any, size: number): Element
	local h = if item.kind == "film" then math.floor(size * 1.38) else size
	local name = item.album or item.show or item.title
	local palette = colors[1 + (#name + (string.byte(name) or 0)) % #colors]
	return ui.column {
		width = size, height = h, shrink = false, align = "center", justify = "center",
		style = { radius = if size > 50 then 9 else 5, clip = true, color = "#ffffff",
			gradient = { from = palette[1], to = palette[2], angle = 135 } },
		if item.artwork then ui.image { item.artwork, width = size, height = h, fit = "cover" }
		else ui.icon { name = if item.kind == "track" then "disc-3" elseif item.kind == "episode" then "tv" else "film",
			size = if size > 50 then "display" else "normal" },
	}
end

local function favorite(state: any, item: any): Element
	local on = state.favorites[item.id] == true
	return icon_button {
		icon = "heart", size = "small", active = on, msg = { favorite = item.id },
		tooltip = if on then `Unfavorite {item.title}` else `Favorite {item.title}`,
	}
end

local function detail(state: any, item: any): Element
	local at = state.positions[item.id]
	local facts: { string } = {}
	if item.kind ~= "film" and item.year then
		table.insert(facts, tostring(item.year))
	end
	if item.kind ~= "film" and item.genre then
		table.insert(facts, item.genre)
	end
	if item.duration then
		table.insert(facts, (catalogue.clock(item.duration)))
	end
	if item.source then
		table.insert(facts, item.source)
	end
	if not item.path then
		table.insert(facts, "Metadata only")
	end
	return ui.row {
		shrink = false, align = "start", style = { padding = 12, background = "muted", radius = 12, gap = 14 },
		not state.narrow and artwork(item, 104),
		ui.column {
			grow = true, gap = "small",
			ui.row {
				align = "center", gap = "small",
				ui.column { grow = true, gap = "none",
					ui.text { item.title, size = "title", weight = "semibold", truncate = true },
					ui.text { item.byline, tone = "muted", truncate = true },
				},
				favorite(state, item),
				icon_button { icon = "x", size = "small", tooltip = "Close details", msg = "deselect" },
			},
			#facts > 0 and ui.text { table.concat(facts, "  ·  "), size = "small", tone = "muted", truncate = true },
			item.description and ui.text { item.description, wrap = true, lines = 4 },
			ui.row {
				align = "center", wrap = true, gap = "small",
				item.path and ui.button { if at then `Resume {catalogue.clock(at)}` else "Play", variant = "primary",
					small = true, icon = "play", msg = { play = item.id } },
				item.path and at and ui.button { "Restart", small = true, variant = "ghost", msg = { restart = item.id } },
				item.path and ui.button { "Play next", small = true, variant = "outline", msg = { first = item.id } },
				item.path and ui.button { "Add to queue", small = true, variant = "outline", msg = { enqueue = item.id } },
				not item.path and ui.button { "Choose local file…", small = true, icon = "folder-open", msg = { link = item.id } },
				string.sub(item.id, 1, 1) == "+" and item.id ~= state.current and ui.button {
					"Remove from library", small = true, variant = "ghost", msg = { forget = item.id },
				},
			},
		},
	}
end

local function row(state: any, item: any, index: number): Element
	local queued = state.tab == "Queue"
	local at = state.positions[item.id]
	local function tool(icon: string, tooltip: string, msg: any, disabled: boolean?): Element
		return icon_button { icon = icon, size = "small", tooltip = `{tooltip} {item.title}`, msg = msg, disabled = disabled }
	end
	return ui.row {
		class = "library-line", shrink = false, align = "center", gap = "small",
		selected = item.id == state.selected,
		queued and ui.text { tostring(index), size = "small", tone = "muted" },
		ui.row {
			grow = true, align = "center", gap = "small", cursor = "pointer",
			msg = item.kind and { select = item.id } or nil, tooltip = `Details for {item.title}`,
			artwork(item, 34),
			ui.column {
				grow = true, gap = "none",
				ui.text { item.title, weight = "medium", truncate = true, tone = if item.id == state.current then "accent" else nil },
				ui.text { item.byline, tone = "muted", size = "small", truncate = true },
			},
		},
		not state.narrow and (at or item.duration) and ui.text {
			if at then `Resume {catalogue.clock(at)}` else catalogue.clock(item.duration), size = "small", tone = "muted",
		},
		not queued and favorite(state, item),
		queued and tool("chevron-up", "Move up", { up = item.id }, index == 1),
		queued and tool("chevron-down", "Move down", { down = item.id }, index == #state.queue),
		if queued then tool("x", "Remove", { remove = item.id })
		elseif item.path then tool("list-plus", "Queue", { enqueue = item.id }) else nil,
		if item.path then tool("play", "Play", { play = item.id })
		elseif item.kind then tool("folder-open", "Choose file for", { link = item.id }) else nil,
	}
end

local function cover(item: any): Element
	local label = if item.kind == "episode" then "episode" else "track"
	local amount = `{item.count} {label}` .. (if item.count == 1 then "" else "s")
	return ui.column {
		class = "library-cover", width = 142, shrink = false, gap = "small", cursor = "pointer",
		msg = { group = item.id }, tooltip = `Open {item.title}`,
		artwork(item, 126),
		ui.text { item.title, weight = "semibold", truncate = true },
		item.byline and ui.text { item.byline, tone = "muted", truncate = true, size = "small" },
		ui.text { amount, tone = "muted", size = "small" },
	}
end

local function browser(props: any): Element
	local state, model, result = props.state, props.model, props.result
	local queued = state.tab == "Queue"
	local rows = result.rows
	local pages = math.max(1, math.ceil(#rows / PAGE))
	local page = math.min(state.page, pages)
	local cells: { Element } = {}
	local nav: { Element } = {}
	for index = (page - 1) * PAGE + 1, math.min(page * PAGE, #rows) do
		local item = rows[index]
		table.insert(cells, if result.covers then cover(item) else row(state, item, index))
	end
	for _, tab in tabs do
		table.insert(nav, ui.row {
			class = "library-tab", selected = state.tab == tab, cursor = "pointer", shrink = false,
			msg = { tab = tab }, ui.text { tab, weight = "medium", size = "small" },
		})
	end
	local picked = model.byId[state.selected]
	local empty = if #model.list == 0 then "Add music or videos from this device."
		elseif queued then "Queue a title with the + button."
		elseif state.query ~= "" then "No matching titles"
		elseif state.tab == "Favorites" then "Choose a heart to save a favorite."
		elseif state.tab == "Resume" then "Partly played titles will appear here."
		else "No titles in this section"
	return ui.column {
		grow = true, style = { padding = { 12, 14 }, gap = 10 },
		ui.row {
			shrink = false, align = "center", gap = "small", wrap = true,
			ui.text { props.title or "Library", size = "title", weight = "semibold", truncate = true },
			ui.spacer(),
			ui.button { "Add files", small = true, variant = "outline", icon = "plus", msg = "import" },
			ui.button { `Queue ({#state.queue})`, small = true, icon = "list-music",
				variant = if queued then "primary" else "outline", msg = { tab = "Queue" } },
		},
		ui.row { shrink = false, wrap = true, gap = "small", table.unpack(nav) },
		if queued then ui.row {
			shrink = false, align = "center", ui.text { "Up next", weight = "semibold" }, ui.spacer(),
			#rows > 0 and ui.button { "Play queue", small = true, variant = "primary", icon = "play", msg = "next" },
			#rows > 0 and ui.button { "Clear queue", small = true, variant = "ghost", msg = "clear" },
		} else ui.row {
			shrink = false, align = "center",
			search_field { id = "find", value = state.query, grow = true, icon = true,
				placeholder = "Search library", change = { search = true }, cancel = "reset" },
			ui.text { tostring(#rows), tone = "muted", size = "small" },
		},
		result.name and ui.row {
			shrink = false, align = "center", gap = "small",
			icon_button { icon = "arrow-left", tooltip = `Back to {state.tab}`, msg = "back" },
			ui.column {
				grow = true, gap = "none", ui.text { result.name, weight = "semibold", truncate = true },
				result.sub and ui.text { result.sub, size = "small", tone = "muted", truncate = true },
			},
			ui.button { "Queue all", small = true, variant = "outline", msg = "queue_group" },
		},
		ui.column {
			grow = true, scroll = "y", gap = "small", scroll_to = { y = 0, seq = state.scroll },
			picked and detail(state, picked),
			if #cells == 0 then ui.column {
				align = "center", style = { padding = 24 }, ui.icon { name = "library", size = "title", tone = "muted" },
				ui.text { empty, tone = "muted", wrap = true },
			} elseif result.covers then ui.row { wrap = true, gap = "small", shrink = false, table.unpack(cells) }
			else ui.column { gap = "none", shrink = false, table.unpack(cells) },
		},
		pages > 1 and ui.row {
			shrink = false, align = "center", justify = "center",
			icon_button { icon = "chevron-left", tooltip = "Previous page", disabled = page == 1, msg = { page = page - 1 } },
			ui.text { `{page} / {pages}`, size = "small", tone = "muted" },
			icon_button { icon = "chevron-right", tooltip = "Next page", disabled = page == pages, msg = { page = page + 1 } },
		},
	}
end

return component {
	title = "Media Library Browser", category = "Simple", icon = "library",
	description = "Artwork, details, search results and up next.",
	when = "Internal to media-library.", props = {}, example = { preview = true },
	styles = {
		[".library-line"] = { radius = 8, padding = { 5, 7 } },
		[".library-line:hover"] = { background = "list-hover" },
		[".library-line:selected"] = { background = "accent/10" },
		[".library-cover"] = { radius = 12, padding = 8 },
		[".library-cover:hover"] = { background = "list-hover" },
		[".library-tab"] = { radius = 7, padding = { 5, 9 }, color = "muted-foreground" },
		[".library-tab:hover"] = { background = "list-hover" },
		[".library-tab:selected"] = { background = "accent/14", color = "accent" },
	},
	build = function(props: any)
		return if props.preview then ui.text "Up next" else browser(props)
	end,
}
