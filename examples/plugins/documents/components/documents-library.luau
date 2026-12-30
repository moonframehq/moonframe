-- Keep the sidebar independent of typing. Only the visible rows need views.
local document_row = use "document-row"
local icon_button = use "icon-button"
local search_field = use "search-field"
local segmented = use "segmented"

local function filter(documents: { any }, section: string, query: string)
	local counts = { all = 0, favorites = 0, trash = 0 }
	local matches = {}
	local needle = string.lower(query)
	for _, doc in documents do
		if doc.trashed then
			counts.trash += 1
		else
			counts.all += 1
			if doc.favorite then
				counts.favorites += 1
			end
		end
		if (section == "trash") ~= doc.trashed or (section == "favorites" and not doc.favorite) then
			continue
		end
		if needle ~= "" and not string.find(string.lower(`{doc.title} {doc.excerpt}`), needle, 1, true) then
			continue
		end
		table.insert(matches, doc)
	end
	return { counts = counts, rows = matches }
end

-- The list reader can reuse a checked row only when its entire tree is
-- immutable, including the click message. No library tables enter this tree.
local function freeze(tree: unknown)
	if type(tree) ~= "table" then
		return
	end
	for _, child in tree do
		freeze(child)
	end
	table.freeze(tree)
end

local function row(doc: any, current: any)
	local selected = current ~= nil and current.id == doc.id and current.trashed == doc.trashed
	local deps = { doc.title, doc.excerpt, doc.modified, doc.words, doc.favorite, doc.trashed, selected }
	return ui.memo(`documents-row-{doc.id}`, deps, function()
		local view = document_row {
			title = doc.title, excerpt = doc.excerpt, date = doc.modified, words = doc.words,
			favorite = doc.favorite, selected = selected,
			msg = { open = doc.id, trashed = doc.trashed },
		}
		freeze(view)
		return view
	end)
end

return component {
	title = "Documents Library",
	category = "Documents",
	icon = "files",
	description = "Searchable document list with favorites and trash.",
	props = { library = "private library snapshot", section = "all, favorites or trash", query = "search text" },
	example = { library = { documents = {} }, section = "all", query = "" },

	styles = {
		[".docs-sidebar"] = { background = "sidebar", padding = { 0, 10, 12, 10 }, gap = 10 },
		[".docs-heading"] = { height = 44, padding = { 0, 2, 0, 6 } },
		[".docs-path"] = { padding = { 0, 6 }, size = "small", color = "muted-foreground" },
	},

	build = function(props: any)
		local library, section, query = props.library, props.section, props.query
		local current = library.current
		local found = ui.memo("documents-filter", { library.documents, section, query }, function()
			return filter(library.documents, section, query)
		end)
		local counts, rows = found.counts, found.rows
		local empty = if query ~= "" then "No matches"
			elseif section == "trash" then "Trash is empty"
			elseif section == "favorites" then "No favorites yet"
			else "No documents yet"
		return ui.column {
			class = "docs-sidebar",
			grow = true,
			ui.row {
				class = "docs-heading",
				align = "center",
				shrink = false,
				ui.text { "Documents", weight = "semibold" },
				ui.spacer(),
				icon_button { icon = "square-pen", tooltip = "New document", msg = "new" },
			},
			ui.row {
				shrink = false,
				search_field { id = "documents-search", grow = true, value = query, placeholder = "Search documents", icon = true, change = "query", cancel = "clear" },
			},
			ui.row {
				shrink = false,
				segmented {
					small = true, grow = true, selected = section, event = "section",
					options = {
						{ id = "all", label = "All", count = counts.all },
						{ id = "favorites", label = "Favorites", count = counts.favorites },
						{ id = "trash", label = "Trash", count = counts.trash },
					} :: { any },
				},
			},
			if #rows == 0
				then ui.column { grow = true, align = "center", justify = "center", ui.text { empty, tone = "muted" } }
				else ui.list {
					id = `documents-{section}`,
					count = #rows,
					row_height = 108,
					grow = true,
					row = function(i)
						return row(rows[i], current)
					end,
				},
			(library.hidden or 0) > 0 and ui.text { `{library.hidden} older documents hidden`, class = "docs-path" },
			library.folder and ui.text { library.folder, truncate = true, tooltip = library.folder, class = "docs-path" },
		}
	end,
}
