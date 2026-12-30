-- Folio's editor. The field, its undo history and every save are keyed by
-- the provider's opening token, even after reopening the same file.
local empty_state = use "empty-state"
local icon_button = use "icon-button"
local markdown = use "markdown"
local prose_editor = use "prose-editor"
local writing_stats = use "writing-stats"

local FIELD_KEYS = {
	["secondary-d"] = "cycle-dim",
	["secondary-t"] = "typewriter",
	["secondary-r"] = "preview",
	["secondary-shift-f"] = "font",
	["escape"] = "dim-off",
}

local function toolbar(state: any, doc: any)
	local editing = doc and not doc.trashed and not doc.too_large
	return ui.row {
		class = "docs-toolbar", align = "center", shrink = false,
		icon_button { icon = "panel-left", tooltip = "Toggle library", msg = "sidebar" },
		ui.spacer(),
		doc and not doc.trashed and icon_button {
			icon = if state.favorite then "star-fill" else "star",
			tooltip = if state.favorite then "Remove from Favorites" else "Add to Favorites",
			active = state.favorite, msg = { favorite = doc.id },
		},
		doc and not doc.trashed and icon_button { icon = "trash-2", tooltip = "Move to Trash", msg = { trash = doc.id } },
		editing and icon_button { icon = "scan", tooltip = "Focus mode", msg = "cycle-dim", active = state.dim ~= nil },
		editing and icon_button { icon = "keyboard", tooltip = "Typewriter mode", msg = "typewriter", active = state.typewriter },
		editing and icon_button { icon = "case-sensitive", tooltip = "Switch font", msg = "font", active = not state.mono },
		editing and icon_button {
			icon = if state.preview then "pencil" else "eye", tooltip = if state.preview then "Write" else "Preview",
			msg = "preview", active = state.preview,
		},
		doc and doc.trashed and ui.button { "Restore", variant = "outline", small = true, msg = { restore = doc.id } },
		doc and doc.trashed and icon_button { icon = "trash-2", tooltip = "Delete forever", tone = "danger", msg = "confirm" },
	}
end

local function body(state: any, doc: any)
	if not doc then
		return ui.column {
			grow = true, justify = "center",
			empty_state { icon = "square-pen", title = "Start writing", action = "New document", msg = "new" },
		}
	end
	if doc.too_large then
		return ui.column {
			grow = true, justify = "center",
			empty_state {
				icon = "file-text", title = "Too large to edit here",
				message = "Open the file in another editor or split it into smaller documents.",
			},
		}
	end
	if state.preview or doc.trashed then
		return ui.column {
			class = "docs-preview", grow = true, scroll = true,
			ui.row { justify = "center", shrink = false, markdown { text = doc.text, max_width = 680 } },
		}
	end
	return prose_editor {
		id = `doc-{doc.opened}`, value = doc.text, change = { typed = doc.id, opened = doc.opened },
		keys = FIELD_KEYS, dim = state.dim, typewriter = state.typewriter, mono = state.mono, focus = true,
	}
end

local function footer(state: any, doc: any): Element?
	if not doc then
		return nil
	end
	local modes = {}
	if doc.trashed then
		table.insert(modes, "In Trash")
	elseif state.preview then
		table.insert(modes, "Preview")
	else
		if state.dim then
			table.insert(modes, if state.dim == "sentence" then "Sentence focus" else "Paragraph focus")
		end
		if state.typewriter then
			table.insert(modes, "Typewriter")
		end
	end
	return ui.row {
		class = "docs-footer", align = "center", shrink = false,
		ui.text { `{doc.id}.md`, truncate = true, size = "small", tone = "muted" },
		ui.spacer(),
		ui.text { table.concat(modes, " · "), size = "small", tone = "accent" },
		doc.text and writing_stats { text = doc.text, show = state.show, msg = { show = true } },
	}
end

return component {
	title = "Documents Page",
	category = "Documents",
	icon = "file-text",
	description = "Markdown page, writing controls and document actions.",
	props = { state = "Documents editor state", doc = "open document" },
	example = { state = {} },
	styles = {
		[".docs-toolbar"] = { height = 44, padding = { 0, 12 }, gap = 4 },
		[".docs-footer"] = { height = 40, padding = { 0, 14 }, gap = 8 },
		[".docs-preview"] = { padding = { 16, 20, 32, 20 } },
	},
	build = function(props: any)
		local state = props.state
		local doc = props.doc
		return ui.column {
			grow = true, gap = "none",
			toolbar(state, doc),
			state.confirm and doc and doc.trashed and ui.row {
				padding = "normal", align = "center", shrink = false,
				ui.text { `Permanently delete {doc.id}.md?`, truncate = true },
				ui.spacer(),
				ui.button { "Cancel", variant = "ghost", small = true, msg = "cancel" },
				ui.button { "Delete", variant = "danger", small = true, msg = { purge = doc.id } },
			},
			body(state, doc),
			footer(state, doc),
		}
	end,
}
