-- Right-hand Preview & Inspector pane for the selected file or folder.

local folder = use "cabinet-folder"
local file_icon = use "file-icon"
local key_values = use "key-values"

local function loose(list: { any }): { any }
	return list
end

return mod {
	init = function()
		return { expected = "" }
	end,
	update = function(state: { expected: string }, msg: any)
		if type(msg) == "table" and msg.expected ~= nil then
			state.expected = msg.expected or ""
			return state
		end
	end,
	view = function(state: { expected: string }, app)
		local fs = app.fs
		local preview = fs and fs.preview

		if not preview or preview.path ~= state.expected then
			return ui.column {
				grow = true,
				justify = "center",
				align = "center",
				padding = "large",
				gap = "small",
				ui.icon { "file-search", size = "large", tone = "muted" },
				ui.text { "No selection", weight = "semibold", tone = "muted" },
				ui.text { "Select an item to preview it.", size = "small", tone = "muted" },
			}
		end

		local stage
		local image = fs and fs.thumbnails and fs.thumbnails[preview.path]
		if preview.preview_kind == "image" and image then
			stage = ui.column {
				height = 180,
				justify = "center",
				align = "center",
				surface = "muted",
				border = "all",
				style = { radius = 8 },
				ui.image { src = tostring(image), fit = "contain", height = 172 },
			}
		elseif preview.preview_kind == "text" and preview.text then
			local snippet = string.sub(preview.text, 1, 800)
			stage = ui.column {
				height = 180,
				padding = "small",
				surface = "muted",
				border = "all",
				style = { radius = 8 },
				ui.text { snippet, size = "small", style = { font = "mono" } },
			}
		else
			stage = ui.column {
				height = 140,
				justify = "center",
				align = "center",
				surface = "muted",
				border = "all",
				style = { radius = 8 },
				if preview.dir then folder { width = 96 } else file_icon { name = preview.name or "", dir = false },
			}
		end

		local rows = loose {
			{ "Kind", preview.kind or "—" },
			{ "Size", preview.size_label or "—" },
			{ "Created", preview.created_label or "—" },
			{ "Modified", preview.modified_label or "—" },
			{ "Where", preview.parent or "—" },
		}
		if preview.item_count ~= nil then
			table.insert(rows, 2, { "Contains", tostring(preview.item_count) .. " items" })
		end

		return ui.column {
			grow = true,
			padding = "normal",
			gap = "normal",
			stage,
			ui.column {
				gap = "none",
				style = { gap = 2 },
				ui.text { preview.name or "", weight = "semibold", truncate = true },
				ui.text {
					(preview.kind or "Item") .. " — " .. (preview.size_label or "—"),
					size = "small",
					tone = "muted",
				},
			},
			ui.divider(),
			ui.text { "Information", size = "small", weight = "semibold", tone = "muted" },
			key_values { width = 76, rows = rows },
			ui.spacer(),
			ui.divider(),
			ui.row {
				gap = "small",
				ui.button {
					"Quick Look",
					icon = "eye",
					small = true,
					variant = "outline",
					msg = "quicklook-toggle",
					to = "browser",
				},
				ui.button {
					if preview.dir then "Open Folder" else "Open",
					icon = "external-link",
					small = true,
					variant = "primary",
					msg = if preview.dir then { go = preview.path } else { open = preview.path },
					to = if preview.dir then "browser" else "provider:fs",
				},
			},
			ui.row {
				gap = "small",
				ui.button {
					"Rename",
					icon = "pencil",
					small = true,
					variant = "ghost",
					msg = "rename-open",
					to = "browser",
				},
				ui.button {
					"Copy Path",
					icon = "copy",
					small = true,
					variant = "ghost",
					copy = preview.path,
				},
				ui.button {
					"Trash",
					icon = "trash-2",
					small = true,
					variant = "ghost",
					msg = "trash-selected",
					to = "browser",
				},
			},
		}
	end,
}
