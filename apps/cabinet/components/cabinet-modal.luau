-- Modal prompt card for Cabinet: Go to Folder (⌘⇧G), New Folder (⌘⇧N),
-- and Rename.

local icon_button = use "icon-button"

return component {
	title = "Cabinet Modal Prompt",
	category = "Overlay",
	icon = "folder-plus",
	description = "Centered prompt modal for Go to Folder, New Folder, and Rename.",
	when = "Interactive modal sheet inside Cabinet's browser.",
	props = {
		kind = "'goto' | 'mkdir' | 'rename'",
		value = "current input text",
		target_name = "optional original filename for rename",
		open = "optional boolean; false plays the close transition (default true)",
	},
	example = { kind = "goto", value = "~/Documents" },
	build = function(props: any)
		local kind = props.kind
		local title = if kind == "goto" then "Go to Folder"
			elseif kind == "rename" then "Rename Item"
			else "New Folder"
		local placeholder = if kind == "goto" then "~/Documents or /Applications"
			elseif kind == "rename" then "New name"
			else "Untitled Folder"
		local submit_label = if kind == "goto" then "Go"
			elseif kind == "rename" then "Rename"
			else "Create"

		local quick_jumps = kind == "goto" and ui.row {
			gap = "small",
			ui.button { "~", small = true, variant = "ghost", msg = { modal_quick = "~" } },
			ui.button { "~/Desktop", small = true, variant = "ghost", msg = { modal_quick = "~/Desktop" } },
			ui.button { "~/Documents", small = true, variant = "ghost", msg = { modal_quick = "~/Documents" } },
			ui.button { "~/Downloads", small = true, variant = "ghost", msg = { modal_quick = "~/Downloads" } },
			ui.button { "/Applications", small = true, variant = "ghost", msg = { modal_quick = "/Applications" } },
		} or nil

		local suggestions: { Child } = {}
		if kind == "goto" and props.suggestions and props.suggestions.text == props.value then
			for _, path in props.suggestions.items do
				table.insert(suggestions, ui.row {
					align = "center", class = "cab-nav", padding = "small", msg = { modal_quick = path },
					ui.icon { "folder", tone = "accent", size = "small" },
					ui.text { path, truncate = true, size = "small" },
				})
			end
		end
		local card = ui.column {
			width = 480,
			surface = "background",
			border = "all",
			gap = "none",
			style = {
				radius = 12,
				shadow = { color = "#000000/24", y = 12, blur = 28 },
			},
			ui.row {
				gap = "small",
				align = "center",
				padding = "normal",
				border = "bottom",
				ui.text { title, weight = "semibold" },
				ui.spacer(),
				icon_button { icon = "x", tooltip = "Cancel (Esc)", size = "small", msg = "modal-close" },
			},
			ui.column {
				padding = "normal",
				gap = "small",
				props.target_name and ui.text {
					"Current: " .. tostring(props.target_name),
					size = "small",
					tone = "muted",
				} or nil,
				ui.input {
					id = "cabinet-modal-input",
					value = props.value or "",
					placeholder = placeholder,
					focus = true,
					change = { modal_value = "" },
					submit = "modal-submit",
					keys = { escape = "modal-close" },
				},
				quick_jumps,
				table.unpack(suggestions),
			},
			ui.row {
				gap = "small",
				justify = "end",
				padding = "small",
				border = "top",
				surface = "muted",
				style = { padding = { 8, 12 } },
				ui.button { "Cancel", small = true, variant = "ghost", msg = "modal-close" },
				ui.button { submit_label, small = true, variant = "primary", msg = "modal-submit" },
			},
		}

		return ui.overlay {
			open = props.open ~= false,
			dismiss = "modal-close",
			place = "center",
			keys = { escape = "modal-close" },
			content = card,
		}
	end,
}
