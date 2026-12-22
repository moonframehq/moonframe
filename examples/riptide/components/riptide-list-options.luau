-- How the torrent list is laid out: what its rows are grouped by, and which
-- columns show in what order. Every control sends straight to the torrent
-- provider, which keeps the layout per server.

local checkbox = use "checkbox"
local dialog = use "dialog"
local icon_button = use "icon-button"
local segmented = use "segmented"

local PROVIDER = "provider:torrent"

-- `shown` with `key` moved by `step` places, or added or taken out.
local function moved(shown: { string }, key: string, step: number): { string }
	local out = table.clone(shown)
	local at = table.find(out, key)
	if not at then
		table.insert(out, key)
		return out
	end
	if step == 0 then
		table.remove(out, at)
		return out
	end
	local to = at + step
	-- The name stays first.
	if to < 2 or to > #out then
		return out
	end
	out[at], out[to] = out[to], out[at]
	return out
end

local function column_row(list: any, titles: { [string]: string }, key: string)
	local shown = list.columns
	local at = table.find(shown, key)
	return ui.row {
		align = "center",
		gap = "small",
		ui.row {
			grow = true,
			checkbox {
				checked = at ~= nil,
				label = titles[key] or key,
				msg = { columns = moved(shown, key, 0) },
				to = PROVIDER,
			},
		},
		icon_button {
			icon = "chevron-up", tooltip = "Move left", size = "small",
			disabled = not at or at <= 2,
			msg = { columns = moved(shown, key, -1) }, to = PROVIDER,
		},
		icon_button {
			icon = "chevron-down", tooltip = "Move right", size = "small",
			disabled = not at or at >= #shown,
			msg = { columns = moved(shown, key, 1) }, to = PROVIDER,
		},
	}
end

return component {
	title = "Riptide list options",
	category = "Riptide",
	icon = "columns-3",
	description = "Group the torrent list and choose its columns and their order.",
	props = {
		list = "`app.torrent.list`: group, groups, columns, all_columns",
		titles = "each column key's title",
		open = "show it",
		dismiss = "msg sent to close it",
	},
	example = {
		open = true,
		dismiss = "close",
		titles = { name = "Name", size = "Size", ratio = "Ratio", added = "Added" },
		list = {
			group = "status",
			groups = { { id = "status", label = "Status" }, { id = "category", label = "Category" } },
			columns = { "name", "size", "ratio" },
			all_columns = { "name", "size", "ratio", "added" },
		},
	},
	build = function(props: any)
		local list = props.list
		local options = { { id = "", label = "None" } }
		for _, kind in list.groups do
			table.insert(options, { id = kind.id, label = kind.label, msg = { group = kind.id } })
		end
		options[1].msg = { group = "" }
		-- The shown columns first, in their order, then the others.
		local order: { string } = {}
		for index, key in list.columns do
			if index > 1 then
				table.insert(order, key)
			end
		end
		for _, key in list.all_columns do
			if key ~= "name" and not table.find(list.columns, key) then
				table.insert(order, key)
			end
		end
		local rows: { [any]: any } = { gap = "none", scroll = true, height = 320 }
		for _, key in order do
			table.insert(rows, column_row(list, props.titles, key))
		end
		return dialog {
			open = props.open,
			dismiss = props.dismiss,
			title = "Columns and grouping",
			icon = "columns-3",
			actions = {
				ui.button { "Default columns", variant = "ghost", msg = { columns = { "name" } }, to = PROVIDER },
				ui.button { "Done", variant = "primary", msg = props.dismiss },
			},
			ui.column {
				gap = "normal",
				ui.text { "Group rows by", weight = "medium", size = "small" },
				segmented { options = options, selected = list.group, small = true, to = PROVIDER },
				ui.text { "Columns", weight = "medium", size = "small" },
				ui.column(rows),
			},
		}
	end,
}
