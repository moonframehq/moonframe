-- Search results: a virtual list of files and folders from the catalog, with
-- the selected row anchored by path so it survives re-ranked pages.

local file_icon = use "file-icon"

local ROW = 40

local function keyid(path: string): string
	return string.sub((string.gsub(path, "[^%w_%-]", "_")), -60)
end

return component {
	title = "Catalog Results",
	category = "Data",
	icon = "list",
	description = "Virtual list of recursive search results; Enter or click reveals the item in the browser.",
	when = "The catalog's Search view.",
	props = {
		results = "list of { path, name, parent, kind, size_label, mtime_label, dir }",
		selected = "path of the selected result",
		home = "optional home folder, shown as ~ in locations",
	},
	example = { results = { { path = "/a/b.pdf", name = "b.pdf", parent = "/a", kind = "file", size_label = "1.0 MB", mtime_label = "Today 10:00", dir = false } } },
	build = function(props: any)
		local results = props.results or {}
		local home = props.home
		return ui.list {
			id = "catalog-results",
			grow = true,
			count = #results,
			row_height = ROW,
			row = function(i: number)
				local r = results[i]
				local where = r.parent
				if home and home ~= "" and string.sub(where, 1, #home) == home then
					where = "~" .. string.sub(where, #home + 1)
				end
				return ui.row {
					key = keyid(r.path),
					gap = "normal",
					align = "center",
					selected = r.path == props.selected,
					msg = { catalog_pick = r.path },
					style = { padding = { 4, 12 }, radius = 6 },
					file_icon { name = r.name, dir = r.dir },
					ui.column {
						grow = true,
						gap = "none",
						ui.text { r.name, truncate = true, weight = "medium" },
						ui.text { where, size = "small", tone = "muted", truncate = true },
					},
					ui.column {
						hug = true,
						gap = "none",
						align = "end",
						ui.text { if r.dir then "Folder" else r.size_label, size = "small" },
						ui.text { r.mtime_label, size = "small", tone = "muted" },
					},
				}
			end,
		}
	end,
}
