-- Quick Look modal overlay (⌘Y) for Cabinet: centered preview card with
-- prev/next stepping, metadata, Copy Path, and Open in default app.

local folder = use "cabinet-folder"
local file_icon = use "file-icon"
local icon_button = use "icon-button"

return component {
	title = "Cabinet Quick Look",
	category = "Overlay",
	icon = "eye",
	description = "Space-key Quick Look preview overlay with prev/next stepping and Open action.",
	when = "Quick Look modal over the Cabinet browser.",
	props = {
		preview = "active preview object from app.fs.preview",
		image = "cached preview image path",
		position = "string such as '5 of 12'",
		open = "optional boolean; false plays the close transition while preview is still given (default: open when preview is set)",
	},
	example = {},
	build = function(props: any)
		local preview = props.preview
		if not preview then
			return ui.column {}
		end

		local stage
		if preview.native then
			stage = ui.column { height = 380, surface = "muted" }
		elseif preview.preview_kind == "image" and props.image then
			stage = ui.column {
				height = 380,
				justify = "center",
				align = "center",
				surface = "muted",
				style = { radius = 8 },
				ui.image { src = props.image, fit = "contain", height = 368 },
			}
		elseif preview.preview_kind == "text" and preview.text then
			stage = ui.column {
				height = 380,
				scroll = "y",
				padding = "normal",
				surface = "muted",
				border = "all",
				style = { radius = 8 },
				ui.text { preview.text, size = "small", style = { font = "mono" } },
			}
		else
			stage = ui.column {
				height = 240,
				justify = "center",
				align = "center",
				surface = "muted",
				border = "all",
				gap = "small",
				style = { radius = 8 },
				if preview.dir then folder { width = 140 } else file_icon { name = preview.name or "", dir = false },
				ui.text { preview.kind or "Item", size = "small", tone = "muted" },
				preview.item_count ~= nil and ui.text { tostring(preview.item_count) .. " items", size = "small", tone = "muted" } or nil,
			}
		end

		local card = ui.column {
			width = 740,
			surface = "background",
			border = "all",
			gap = "none",
			style = {
				radius = 12,
				shadow = { color = "#000000/24", y = 14, blur = 32 },
			},
			ui.row {
				gap = "small",
				align = "center",
				padding = "normal",
				border = "bottom",
				ui.text { preview.name or "", weight = "semibold", truncate = true },
				ui.text {
					(preview.kind or "") .. " · " .. (preview.size_label or "—"),
					size = "small",
					tone = "muted",
				},
				ui.spacer(),
				ui.button {
					if preview.dir then "Open Folder" else "Open",
					icon = "external-link",
					small = true,
					variant = "primary",
					msg = if preview.dir then { go = preview.path } else { open = preview.path },
					to = if preview.dir then "browser" else "provider:fs",
				},
				icon_button { icon = "x", tooltip = "Close (Space / Esc)", size = "small", msg = "quicklook-close" },
			},
			ui.column {
				padding = "normal",
				gap = "small",
				stage,
				ui.row {
					gap = "normal",
					align = "center",
					ui.text { preview.path or "", size = "small", tone = "muted", truncate = true, style = { font = "mono" } },
					ui.spacer(),
					ui.text { "Space or Esc to close · ↑ ↓ to step", size = "small", tone = "muted" },
				},
			},
			ui.row {
				gap = "small",
				align = "center",
				padding = "small",
				border = "top",
				surface = "muted",
				style = { padding = { 8, 12 } },
				icon_button { icon = "chevron-left", tooltip = "Previous", size = "small", msg = "move-up" },
				ui.text { props.position or "", size = "small", tone = "muted" },
				icon_button { icon = "chevron-right", tooltip = "Next", size = "small", msg = "move-down" },
				ui.spacer(),
				ui.button { "Copy Path", icon = "copy", small = true, variant = "ghost", copy = preview.path },
			},
		}

		-- An overlay animates in and out through the `overlay` and
		-- `overlay-backdrop` rules (and holds still under reduce motion).
		-- Keys act while it is open: stepping with the arrows, closing.
		return ui.overlay {
			open = props.open ~= false,
			dismiss = "quicklook-close",
			place = "center",
			keys = {
				escape = "quicklook-close",
				space = "quicklook-close",
				["secondary-y"] = "quicklook-toggle",
				up = "move-up",
				left = "move-up",
				down = "move-down",
				right = "move-down",
			},
			content = card,
		}
	end,
}
