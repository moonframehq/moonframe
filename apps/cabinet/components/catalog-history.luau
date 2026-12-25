-- Recent changes, grouped by day then kind: added, modified, moved, removed.
-- Rows are history, not live files: removed and moved-from paths are labelled
-- and never offer a live action. Not a backup; nothing can be restored here.

local KIND: { [string]: { string } } = {
	added = { "Added", "plus", "success" },
	modified = { "Modified", "pencil", "normal" },
	moved = { "Moved", "arrow-right", "accent" },
	removed = { "Removed", "trash-2", "danger" },
}

local function keyid(path: string): string
	return string.sub((string.gsub(path, "[^%w_%-]", "_")), -60)
end

local function base(path: string): string
	return string.match(path, "([^/]+)$") or path
end

return component {
	title = "Catalog History",
	category = "Data",
	icon = "history",
	description = "Changes between scans of an indexed folder, grouped by day, with honest gaps.",
	when = "The catalog's Recent Changes view.",
	props = {
		items = "list of { kind, path, from, size_label, dir, at_label, day }",
		scans = "recent scans { at_label, complete, gap, reason }",
		selected = "selected path",
	},
	example = { items = { { kind = "added", path = "/a/new.txt", size_label = "5 B", dir = false, at_label = "Today 10:00", day = "Today" } } },
	build = function(props: any)
		local items = props.items or {}
		local rows: { any } = {}
		local lastday = ""
		for i, c in items do
			if c.day ~= lastday then
				lastday = c.day
				table.insert(rows, { header = c.day })
			end
			table.insert(rows, { change = c, index = i })
		end
		return ui.list {
			id = "catalog-history",
			grow = true,
			count = #rows,
			row_height = 44,
			row = function(i: number)
				local r = rows[i]
				if r.header then
					return ui.row {
						key = keyid("day-" .. r.header),
						align = "end",
						style = { padding = { 4, 12 } },
						ui.text { r.header, size = "small", weight = "semibold", tone = "muted" },
					}
				end
				local c = r.change
				local meta = KIND[c.kind] or KIND.modified
				local tone = meta[3] :: Tone
				local live = c.kind ~= "removed"
				local detail = if c.kind == "moved" and c.from then "from " .. c.from
					elseif c.kind == "removed" then "no longer there; not confirmed as moved to Trash"
					else c.at_label
				return ui.row {
					key = keyid(c.kind .. c.path),
					gap = "normal",
					align = "center",
					selected = c.path == props.selected,
					msg = if live then { catalog_pick = c.path } else nil,
					style = { padding = { 4, 12 }, radius = 6 },
					ui.icon { meta[2], tone = tone },
					ui.column {
						grow = true,
						gap = "none",
						ui.text { base(c.path), truncate = true, weight = "medium", strike = not live },
						ui.text { detail, size = "small", tone = "muted", truncate = true },
					},
					ui.badge { text = meta[1], tone = tone },
				}
			end,
		}
	end,
}
