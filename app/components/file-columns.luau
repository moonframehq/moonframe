-- Folders side by side, as in the Finder's column view: each column is what
-- is in the folder picked in the one before, and what follows the last is
-- the caller's (`after`), such as a `file-preview`.
--
-- It draws what it is given and keeps nothing. `entries` may be a provider's
-- virtual list: only the rows that show are read, so a folder of 100,000
-- files costs what a small one does.

local file_icon = use "file-icon"

type Column = {
	path: string,
	entries: any,
	child: string?,
	active: boolean?,
	selection: { [string]: any }?,
	loading: boolean?,
	error: string?,
}

type Props = {
	columns: { Column },
	id: string?,
	event: string?,
	to: string?,
	width: number?,
	reveal: any,
	range: any,
	icon: ((entry: any, lit: boolean) -> any)?,
	row: ((row: any, entry: any, index: number, column: Column) -> any)?,
	after: any,
	empty: string?,
	class: string?,
}

local ROW = 24
-- The least room `after` gets.
local AFTER = 280

-- On the accent colour an icon's own would not be seen: it takes the text's.
local function icon_of(props: Props, entry: any, lit: boolean): any
	if props.icon then
		return props.icon(entry, lit)
	elseif lit then
		return ui.icon { name = if entry.dir then "folder" else "file" }
	end
	return file_icon { name = entry.name, dir = entry.dir == true }
end

local function note(text: string): Element
	return ui.text { text, class = "file-columns-note", size = "small", tone = "muted", wrap = true }
end

local function pane(props: Props, column: Column, at: number): Element
	local entries = column.entries or {}
	local active = column.active == true
	local event = props.event or "pick"

	local function draw(index: number): any
		local entry = entries[index]
		local folder = entry.dir == true
		local picked = column.child == entry.path
			or (active and column.selection ~= nil and column.selection[entry.path] ~= nil)
		local row: { [any]: any } = {
			class = "file-columns-row",
			-- `picked` where the arrows are, `open` along the way there.
			state = if not picked then nil elseif active then "picked" else "open",
			height = ROW - 2,
			gap = "small",
			align = "center",
			held = true,
			msg = { [event] = entry.path, parent = column.path, index = index, dir = folder },
			to = props.to,
			icon_of(props, entry, picked and active),
			ui.text {
				entry.name,
				truncate = true,
				weight = if picked then "medium" else nil,
				tone = if entry.hidden and not (picked and active) then "muted" else nil,
			},
			ui.spacer(),
			folder and ui.icon { "chevron-right", class = "file-columns-chevron", size = "small" },
		}
		return if props.row then props.row(row, entry, index, column) else ui.row(row :: any)
	end

	-- Keyed by depth: with a `transition` on the class, a column grows in as
	-- a folder opens and shrinks away on the way back.
	return ui.column {
		key = `c{at}`,
		class = `file-columns-column {props.class or ""}`,
		width = props.width or 224,
		shrink = false,
		if column.error then note(column.error)
			elseif column.loading then note "Loading…"
			elseif #entries == 0 then note(props.empty or "Empty folder")
			else ui.list {
				id = `{props.id or "column"}-{at}`,
				grow = true,
				row_height = ROW,
				count = #entries,
				row = draw,
				range = if active then props.range else nil,
				scroll_to = if active then props.reveal else nil,
			},
	}
end

return component {
	title = "File Columns",
	category = "Data",
	icon = "columns-3",
	description = "Folders side by side, as in the Finder's column view: each column lists the folder picked in the one before.",
	when = "Walking a deep hierarchy of folders and files with every level in sight. For one tree that folds use `tree`; for a project's files beside an editor use `file-tree`.",
	props = {
		["columns"] = "the folders, outermost first: { path, entries = { { name, path, dir?, hidden? } }, child? (the path picked in it), active? (it has the selection), selection? ({ [path] = any }), loading?, error? }",
		["id"] = "names its lists; two in one mod need two",
		["event"] = "key of a row's msg, default \"pick\": { pick = path, parent, index, dir } and the keys held",
		["to"] = "the mod to send it to, if not the drawing one",
		["width"] = "each column's width (default 224)",
		["reveal"] = "row to scroll to in the active column",
		["range"] = "sent as the active column scrolls, as `ui.list`'s",
		["icon"] = "function(entry, lit) drawing a row's icon, `lit` on the accent colour; default `file-icon`",
		["row"] = "function(row, entry, index, column) that adds to a row's table (a drag, a menu) and returns its element",
		["after"] = "what stands after the last column, such as `file-preview`: scrolled to, so give it only while there is something to see",
		["empty"] = "text of an empty folder",
		["class"] = "a class more for each column, such as one with a transition",
	},
	styles = {
		[".file-columns-column"] = { border = "right", border_color = "border", padding = { 6, 6 } },
		[".file-columns-row"] = { margin = { 1, 2 }, padding = { 0, 8, 0, 10 }, radius = 6 },
		[".file-columns-row:hover"] = { background = "list-hover" },
		[".file-columns-row:open"] = { background = "secondary" },
		[".file-columns-row:picked"] = { background = "accent", color = "accent-foreground" },
		[".file-columns-chevron"] = { opacity = 0.6 },
		[".file-columns-note"] = { padding = { 6, 10 } },
	},
	usage = [[local file_columns = use "file-columns"
local file_preview = use "file-preview"

file_columns {
	columns = {
		{ path = "/trip", entries = trip, child = "/trip/photos" },
		{ path = "/trip/photos", entries = photos, child = "/trip/photos/beach.jpg", active = true },
	},
	after = file_preview { file = beach, image = "/cache/beach.png" },
}
-- update: msg.pick is the clicked path; msg.dir says whether to open it as
-- the next column. `child` and `active` say which rows are highlighted.]],
	example = {
		columns = {
			{
				path = "/trip",
				child = "/trip/photos",
				entries = {
					{ name = "bookings", path = "/trip/bookings", dir = true },
					{ name = "photos", path = "/trip/photos", dir = true },
					{ name = "budget.csv", path = "/trip/budget.csv" },
				},
			},
			{
				path = "/trip/photos",
				child = "/trip/photos/beach.jpg",
				active = true,
				entries = {
					{ name = "beach.jpg", path = "/trip/photos/beach.jpg" },
					{ name = "harbour.jpg", path = "/trip/photos/harbour.jpg" },
				},
			},
		},
	},

	build = function(props: Props)
		local children: { any } = {}
		local count = #props.columns
		for at, column in props.columns do
			table.insert(children, pane(props, column, at))
		end
		if props.after then
			table.insert(children, ui.column { key = "after", grow = true, shrink = false, width = AFTER, props.after })
		end
		return ui.row {
			class = "file-columns",
			grow = true,
			scroll = "x",
			gap = "none",
			-- What opened last comes into sight, past the edge.
			scroll_to = if props.after then "after" elseif count > 0 then `c{count}` else nil,
			table.unpack(children),
		}
	end,
}
