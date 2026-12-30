local search = use "search-field"

local function choice(label: string, icon: any, msg: any, badge: string?, selected: boolean?): Element
	return ui.row {
		class = "knowledge-choice", align = "center", shrink = false, msg = msg, selected = selected,
		accessibility_label = label, tooltip = label,
		ui.icon { name = icon, size = "small" },
		ui.row { grow = true, width = 0, ui.text { label, truncate = true } },
		badge and ui.text { badge, size = "small", tone = "muted" },
	}
end

local function heading(label: string): Element
	return ui.text { label, size = "small", tone = "muted", weight = "semibold", style = { padding = { 8, 6, 2, 6 } } }
end

local function vaults(p: any): Element
	local rows: { Element } = {}
	for i, vault in p.state.vaults do
		table.insert(rows, choice(vault.name, "notebook", { vault = i }, tostring(#vault.notes), i == p.state.active))
	end
	return ui.column {
		scroll = "y", grow = true, padding = "small", gap = "small",
		heading("Vaults"), ui.column { gap = "none", table.unpack(rows) },
		ui.button { "New vault", icon = "plus", variant = "outline", msg = "new-vault", small = true },
	}
end

local builtins = {
	{ "Starred", "star", "is:starred" },
	{ "Journal", "calendar-days", "is:journal" },
	{ "Open tasks", "square-check", "is:open" },
	{ "Missing links", "unlink", "is:missing" },
	{ "Unlinked notes", "circle-dashed", "is:unlinked" },
}

local function views(p: any): Element
	local rows = { choice("All notes", "files", { filter = "" }, nil, p.query == "") }
	for _, item in builtins do
		table.insert(rows, choice(item[1], item[2], { filter = item[3] }, nil, p.query == item[3]))
	end
	if #p.vault.views > 0 then
		table.insert(rows, heading("Saved views"))
		for at, text in p.vault.views do
			table.insert(rows, ui.row {
				align = "center", gap = "small",
				ui.column { grow = true, width = 0, choice(text, "bookmark", { filter = text }, nil, p.query == text) },
				ui.button { icon = "x", tooltip = "Remove saved view", variant = "ghost", small = true, msg = { forget = at } },
			})
		end
	end
	table.insert(rows, heading("Tags"))
	local tags = p.index.tags
	return ui.list {
		id = "knowledge-views", grow = true, count = #rows + math.max(#tags, 1), row_height = 34,
		row = function(i: number)
			if rows[i] then return rows[i] end
			if #tags == 0 then return heading("Type #tags in a note.") end
			local tag = tags[i - #rows]
			return choice(tag, "tag", { filter = tag }, tostring(p.index.counts[tag]), p.query == tag)
		end,
	}
end

-- A frozen row can be reused by the host. Bound the cache to one window
-- of titles and excerpts, independent of the size of the vault.
local function freeze(row: any): any
	if table.isfrozen(row) then return row end
	table.freeze(row)
	for _, value in row do
		if type(value) == "table" then freeze(value) end
	end
	return row
end

local function results(p: any): Element
	local count = #p.rows
	if count == 0 then
		return ui.column {
			grow = true, padding = "large", align = "center", justify = "center",
			ui.text { if p.query == "" then "No notes yet" else "No matches", tone = "muted" },
			p.query ~= "" and ui.button { "All notes", small = true, variant = "outline", msg = { filter = "" } },
		}
	end
	return ui.list {
		id = "knowledge-notes", grow = true, count = count, row_height = 58,
		scroll_to = { row = 1, seq = p.listSeq },
		row = function(i: number)
			local note = p.rows[i]
			local meta = p.index.meta[note.id]
			local incoming = p.index.incoming[note.id]
			local selected = p.vault.selected == note.id
			local deps = { note.id, note.title, meta.excerpt, note.starred or false, note.day or false, selected, if incoming then #incoming else 0 }
			return ui.memo(`knowledge-row-{i % 64}`, deps, function()
				return freeze(ui.column {
					class = "knowledge-result", selected = selected,
					msg = { open = note.id }, accessibility_label = note.title, tooltip = note.title,
					ui.row {
						gap = "small", align = "center",
						note.starred and ui.icon { name = "star", size = "small", style = { color = "warning" } },
						note.day and ui.icon { name = "calendar-days", size = "small" },
						ui.row { width = 0, grow = true, ui.text { note.title, weight = "medium", truncate = true } },
						incoming and ui.text { `↙ {#incoming}`, size = "small", tone = "muted" },
					},
					ui.text { if meta.excerpt ~= "" then meta.excerpt else "Empty note", tone = "muted", size = "small", truncate = true },
				})
			end)
		end,
	}
end

local function build(p: any): Element
	if p.preview then return ui.text "Notes and saved views" end
	local state, vault = p.state, p.vault
	local browsing = state.menu == "vaults"
	local saved = table.find(vault.views, p.query)
	return ui.column {
		grow = state.narrow == true, width = if state.narrow then nil else 264, shrink = false, gap = "none",
		style = { background = "card", border = "right", border_color = "border" },
		ui.column {
			shrink = false, style = { padding = 12, gap = 10, border = "bottom", border_color = "border" },
			ui.row {
				align = "center", gap = "small",
				ui.row {
					class = "knowledge-choice", grow = true, width = 0, align = "center", msg = { menu = "vaults" },
					accessibility_label = "Switch vault", tooltip = "Switch vault", selected = browsing,
					ui.icon { name = "library", size = 16 },
					ui.row { grow = true, width = 0, ui.text { vault.name, weight = "semibold", truncate = true } },
					ui.icon { name = "chevrons-up-down", size = "small" },
				},
				ui.button { icon = "square-pen", tooltip = "New note", small = true, variant = "primary", msg = "new" },
				state.narrow and ui.button { icon = "x", tooltip = "Return to page", small = true, variant = "ghost", msg = "resume" },
			},
			ui.row {
				align = "center", gap = "small",
				ui.button { "Briefing", icon = "sun", small = true, variant = "ghost", msg = "brief" },
				ui.button { "Today", icon = "calendar-days", small = true, variant = "ghost", msg = "today", disabled = not p.today,
					tooltip = p.today or "Waiting for the local date" },
			},
			search {
				id = `search-{state.active}`, value = p.query, icon = true, placeholder = "Search notes or #tags",
				change = { search = true }, cancel = { filter = "" },
			},
			ui.row {
				align = "center", gap = "small",
				ui.button { if state.menu then "Notes" else "Views", icon = if state.menu then "arrow-left" else "list-filter",
					small = true, variant = "ghost", msg = { menu = state.menu or "views" } },
				ui.text { `{#p.rows} of {#vault.notes}`, size = "small", tone = "muted" }, ui.spacer(),
				p.query ~= "" and not saved and ui.button { icon = "bookmark-plus", small = true, variant = "ghost", tooltip = "Save view", msg = "save-view" },
				p.query ~= "" and ui.button { icon = "x", small = true, variant = "ghost", tooltip = "Clear search", msg = { filter = "" } },
			},
		},
		if browsing then vaults(p) elseif state.menu == "views" then views(p) else results(p),
	}
end

return component {
	title = "Knowledge Library", category = "Simple", icon = "book-open",
	description = "Vault chooser, saved searches and windowed note lists.",
	when = "Internal to knowledge-base.",
	props = {}, example = { preview = true },
	styles = {
		[".knowledge-choice"] = { gap = 7, padding = { 6, 8 }, radius = 7 },
		[".knowledge-choice:hover"] = { background = "list-hover" },
		[".knowledge-choice:selected"] = { color = "accent", background = "accent/10" },
		[".knowledge-result"] = { gap = 4, padding = { 8, 14 }, border = "left", border_color = "card" },
		[".knowledge-result:hover"] = { background = "list-hover" },
		[".knowledge-result:selected"] = { background = "accent/10", border_color = "accent" },
	},
	build = function(props: any) return build(props) end,
}
