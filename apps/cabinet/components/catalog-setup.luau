-- Opt-in card: the catalog reads nothing until the user indexes a folder.

return component {
	title = "Catalog Setup",
	category = "Overlay",
	icon = "database",
	description = "Explains and confirms indexing one folder; also shows scan progress and cancel.",
	when = "The current folder is not covered by an indexed root.",
	props = {
		path = "absolute folder to index",
		limit = "max entries per scan",
		error = "optional error text from the provider",
	},
	example = { path = "/Users/me/Documents", limit = 500000 },
	build = function(props: any)
		local name = string.match(props.path or "", "([^/]+)$") or props.path or ""
		return ui.column {
			padding = "large",
			gap = "normal",
			justify = "center",
			grow = true,
			ui.icon { "database", size = "large", tone = "muted" },
			ui.text { "Index “" .. name .. "”?", weight = "semibold", size = "large" },
			ui.text {
				"Search Folder and Recent Changes use a private index of file names, sizes and dates on this Mac. "
					.. "Cabinet scans up to " .. tostring(props.limit or 500000) .. " items in this folder and its subfolders, "
					.. "skipping linked folders and other disks. You can remove the index at any time. "
					.. "Browsing and Storage Map work without it.",
				size = "small",
				tone = "muted",
				wrap = true,
			},
			props.error and ui.text { tostring(props.error), size = "small", tone = "danger", wrap = true } or nil,
			ui.row {
				gap = "small",
				ui.button { "Index this folder", variant = "primary", msg = { catalog_add = props.path } },
			},
		}
	end,
}
