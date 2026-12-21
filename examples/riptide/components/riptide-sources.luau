-- The HTTP sources tab: a torrent's web seeds, to add, edit and remove.
-- Add, Save and Remove go straight to the torrent provider from the click;
-- the drawing mod (`to`) keeps only what is being typed and which seed is
-- being edited. Private torrents take none: their tab is not shown.

local table_view = use "table"

type Props = {
	sources: { any },
	hash: string,
	-- The addresses being typed into Add, and the seed being edited with
	-- its new address.
	adding: string?,
	editing: { from: string, text: string }?,
	to: string?,
}

local PROVIDER = "provider:torrent"

local function web(text: string?): boolean
	return text ~= nil and (string.find(text, "^https?://") ~= nil)
end

return component {
	title = "Riptide HTTP Sources",
	category = "Riptide",
	icon = "globe",
	description = "A torrent's web seeds: list, add, edit and remove.",
	example = {
		hash = "aa",
		sources = {
			{ id = "https://mirror.example/files/", url = "https://mirror.example/files/" },
		},
	},

	build = function(props: Props)
		local adding = props.adding or ""
		local editing = props.editing
		local rows: { any } = {}
		for _, source in props.sources do
			local edited = editing ~= nil and editing.from == source.url
			local new = if editing then editing.text else ""
			table.insert(rows, {
				id = source.id,
				url = if edited then ui.input {
					id = "riptide-edit-source",
					value = new,
					mono = true,
					grow = true,
					change = "source-edit-typed",
					to = props.to,
				} else source.url,
				actions = ui.row {
					gap = "small",
					justify = "end",
					if edited then ui.button {
						"Save", small = true, variant = "outline",
						disabled = not web(new),
						msg = if web(new) then { web_seed = { hash = props.hash, edit = { from = source.url, to = new } } } else nil,
						to = if web(new) then PROVIDER else nil,
					} else ui.button {
						"Edit", small = true, variant = "ghost",
						msg = { source_edit = source.url }, to = props.to,
					},
					if edited then ui.button { "Cancel", small = true, variant = "ghost", msg = "source-edit-cancel", to = props.to }
					else ui.button {
						"Remove", small = true, variant = "ghost",
						msg = { web_seed = { hash = props.hash, remove = source.url } }, to = PROVIDER,
					},
				},
			})
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				align = "center",
				gap = "small",
				style = { padding = { 6, 12 } },
				ui.input {
					id = "riptide-add-source",
					value = adding,
					placeholder = "https://mirror.example/path/",
					mono = true,
					grow = true,
					change = "source-typed",
					to = props.to,
				},
				ui.button {
					"Add",
					icon = "plus",
					small = true,
					variant = "outline",
					disabled = not web(adding),
					msg = if web(adding) then { web_seed = { hash = props.hash, add = adding } } else nil,
					to = if web(adding) then PROVIDER else nil,
				},
			},
			table_view {
				id = "riptide-sources",
				grow = true,
				sortable = false,
				columns = {
					{ key = "url", title = "Web seed", mono = true },
					{ key = "actions", title = "", width = 150, align = "right" },
				},
				rows = rows,
				empty = "No web seeds",
			},
		}
	end,
}
