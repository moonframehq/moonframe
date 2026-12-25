-- One file, as the Finder shows it after the last column: its picture or the
-- start of its text, its name, kind and dates, and what can be done with it.

local file_icon = use "file-icon"
local key_values = use "key-values"

type File = {
	name: string,
	path: string?,
	parent: string?,
	kind: string?,
	size_label: string?,
	created_label: string?,
	modified_label: string?,
	preview_kind: string?,
	text: string?,
	error: string?,
}

type Props = { file: File?, image: string?, actions: { any }?, height: number? }

-- Of a text file, as much as the box shows after a little scrolling.
local SHOWN = 1400

-- The first `SHOWN` bytes, less a letter cut in half at the end.
local function start_of(text: string): string
	if #text <= SHOWN then
		return text
	end
	local cut = SHOWN
	while cut > SHOWN - 4 and bit32.band(string.byte(text, cut + 1), 0xC0) == 0x80 do
		cut -= 1
	end
	return string.sub(text, 1, cut)
end

return component {
	title = "File Preview",
	category = "Data",
	icon = "file-text",
	description = "A file's picture or the start of its text, with its name, kind, size, dates and folder.",
	when = "Beside a list of files, for the one selected: after `file-columns`, or as an inspector. For reading a whole file use `code-view` or `document`; for a picture alone `image-viewer`.",
	props = {
		["file"] = "{ name, path?, parent?, kind?, size_label?, created_label?, modified_label?, preview_kind? = \"image\" | \"text\", text?, error? }, as the `fs` provider's `preview`; nil leaves the space empty",
		["image"] = "the picture's path, when `preview_kind` is \"image\"",
		["actions"] = "buttons under it",
		["height"] = "the picture's or text's height (default 210)",
	},
	styles = {
		[".file-preview-text"] = { background = "muted", border = "all", border_color = "border", radius = 8, padding = 12 },
		[".file-preview-blank"] = { background = "muted", border = "all", border_color = "border", radius = 8 },
	},
	example = {
		file = {
			name = "packing.md",
			kind = "Markdown Document",
			size_label = "1.2 KB",
			modified_label = "Yesterday at 18:04",
			parent = "/trip",
			preview_kind = "text",
			text = "# Packing\n\n- Tent\n- Two lamps\n- The good knife",
		},
	},

	build = function(props: Props)
		local file = props.file
		if not file then
			return ui.column { grow = true }
		end
		local height = props.height or 210
		local stage
		if file.preview_kind == "image" and props.image then
			-- With something over it, even nothing to see, a picture takes the
			-- whole width and fits in it; else its height alone decides, and
			-- a wide one runs past the edges.
			stage = ui.image { src = props.image, fit = "contain", height = height, overlay = { ui.spacer() } }
		elseif file.preview_kind == "text" and file.text then
			stage = ui.column {
				class = "file-preview-text",
				height = height,
				shrink = false,
				scroll = "y",
				ui.text { start_of(file.text), size = "small", style = { font = "mono" } },
			}
		else
			stage = ui.column {
				height = 140,
				shrink = false,
				justify = "center",
				align = "center",
				ui.column {
					class = "file-preview-blank",
					width = 84,
					height = 104,
					justify = "center",
					align = "center",
					file_icon { name = file.name, dir = false },
				},
			}
		end

		local rows: { any } = {}
		for _, row in { { "Created", file.created_label }, { "Modified", file.modified_label }, { "Where", file.parent } } do
			if row[2] then
				table.insert(rows, row)
			end
		end
		return ui.column {
			grow = true,
			scroll = "y",
			padding = "large",
			gap = "normal",
			stage,
			ui.column {
				gap = "none",
				shrink = false,
				style = { gap = 2 },
				ui.text { file.name, weight = "semibold", size = "large", truncate = true },
				ui.text { file.error or `{file.kind or "Item"} — {file.size_label or "--"}`, size = "small", tone = "muted" },
			},
			#rows > 0 and ui.divider(),
			#rows > 0 and key_values { width = 80, rows = rows },
			props.actions and ui.row { gap = "small", shrink = false, table.unpack(props.actions) },
		}
	end,
}
