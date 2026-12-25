-- Dense Cabinet List view: title-case sortable header, 24px rounded-pill
-- zebra rows, filled macOS blue folder icons with disclosure chevrons, and
-- crisp 13px typography.

local folder = use "cabinet-folder"
local file_icon = use "file-icon"
local ctx_menu = use "cabinet-context-menu"

-- Only seal the row's own element, style and action tables. The listing
-- and the selection belong to the caller and never enter this tree.
local function freeze_row(row: any)
	if table.isfrozen(row) then return end
	table.freeze(row)
	for _, child in row do
		if type(child) == "table" then freeze_row(child) end
	end
end

local function sort_header(label: string, col: string, active_sort: string, desc: boolean, width: number?, align: string?, sep: boolean?, pad_left: number?)
	local is_active = active_sort == col
	local icon = is_active and ui.icon {
		if desc then "chevron-down" else "chevron-up",
		size = "small",
		tone = "muted",
	} or nil

	return ui.row {
		width = width,
		grow = width == nil,
		gap = "small",
		align = "center",
		justify = if align == "right" then "end" else "start",
		border = if sep then "right" else nil,
		msg = { sort = col },
		style = { padding = { 4, 10, 4, pad_left or 10 } },
		ui.text {
			label,
			size = "small",
			weight = "medium",
			tone = "muted",
		},
		if align ~= "right" then ui.spacer() else nil,
		icon,
	}
end

return component {
	title = "Cabinet List View",
	category = "Data",
	icon = "list",
	description = "Dense macOS Finder-style file list with rounded zebra rows, blue folders, and sortable columns.",
	when = "Cabinet's List view.",
	props = {
		entries = "list of directory entries",
		selected = "selected entry path",
		selection = "optional map of selected paths to directory flags (multi-select)",
		sort = "active sort column",
		descending = "boolean sort direction",
		empty = "empty-folder message",
	},
	example = { entries = {}, sort = "name", descending = false },
	build = function(props: any)
		local entries = props.entries or {}
		local selected = props.selected
		local selection = props.selection
		local sort = props.sort or "name"
		local desc = props.descending == true

		local header = ui.row {
			gap = "none",
			align = "center",
			border = "bottom",
			style = { padding = { 2, 12 } },
			sort_header("Name", "name", sort, desc, nil, "left", true, 35),
			sort_header("Date Modified", "modified", sort, desc, 176, "left", true, nil),
			sort_header("Size", "size", sort, desc, 84, "right", true, nil),
			sort_header("Kind", "kind", sort, desc, 144, "left", false, nil),
		}

		if #entries == 0 then
			return ui.column {
				grow = true,
				gap = "none",
				header,
				ui.column {
					grow = true,
					justify = "center",
					align = "center",
					padding = "large",
					gap = "small",
					ui.icon { "folder-open", size = "large", tone = "muted" },
					ui.text { props.empty or "Empty folder", tone = "muted" },
				},
			}
		end

		-- Fixed-width containers keep the metadata aligned with the sort header.
		local function cell(text: string, width: number, right: boolean, active: boolean)
			local tone: Tone? = if active then nil else "muted"
			return ui.row {
				width = width,
				align = "center",
				justify = if right then "end" else "start",
				style = { padding = { 0, 8 } },
				ui.text {
					text, size = "normal", tone = tone, truncate = true,
					style = if active then { color = "#ffffffcc" } else nil,
				},
			}
		end

		local function build_row(i: number, entry: any, active: boolean)
			local tone: Tone? = if active then nil else "muted"
			local accept: Data = if entry.dir then { drop_into = entry.path } else nil
			return ui.row {
				height = 22,
				gap = "none",
				align = "center",
				held = true,
				msg = { pick = entry.path, index = i },
				context = { ctx_open = entry.path, index = i },
				carry = { move_path = entry.path, file_drag = true, directory = entry.dir == true or entry.package == true },
				carry_end = { drag_end = true },
				carry_label = entry.name,
				accept = accept,
				drop = accept,
				style = {
					margin = { 1, 10 },
					padding = { 0, 8, 0, (if entry.dir then 2 else 19) + (entry.depth or 0) * 16 },
					radius = 6,
					background = if active then "accent" elseif i % 2 == 0 then "muted/70" else nil,
				},
				ui.row {
					grow = true,
					gap = "small",
					align = "center",
					if entry.dir then ui.row {
						width = 13, height = 21, align = "center",
						msg = if entry.dir and not entry.symlink then { outline = entry.path, index = i } else nil,
						if entry.dir and not entry.symlink then ui.icon {
							if entry.expanded then "chevron-down" else "chevron-right", size = 12, tone = "muted",
						} else nil,
					} else nil,
					if entry.dir then folder { width = 17 } else file_icon { name = entry.name, dir = false },
					ui.text {
						entry.name,
						size = "normal",
						truncate = true,
						tone = if entry.hidden then tone else nil,
						style = if active then { color = "#ffffff" } else nil,
					},
				},
				cell(entry.modified_label or "--", 176, false, active),
				cell(entry.size_label or "--", 84, true, active),
				cell(entry.kind or "Document", 144, false, active),
			}
		end

		local list = ui.list {
			grow = true,
			id = "cabinet-list",
			count = #entries,
			scroll_to = props.reveal,
			range = { viewport = "rows" },
			row_height = 24,
			row = function(i: number)
				local entry = entries[i]
				local path = entry.path
				local active = selected == path or (selection ~= nil and selection[path] ~= nil)
				local row = ui.memo(`cabinet-row-{i % 128}`, { props.listing or entries, i, active }, function()
					local built = build_row(i, entry, active)
					freeze_row(built)
					return built
				end)
				if props.context_path ~= path then return row end
				return ctx_menu {
					open = true,
					entry = entry,
					count = props.selection_count or 1,
					row,
				}
			end,
		}

		return ui.column {
			grow = true,
			gap = "none",
			header,
			list,
		}
	end,
}
