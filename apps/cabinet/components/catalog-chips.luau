-- Query chips: the typed predicates the provider recognised in the search
-- text, each removable; text it did not recognise stays plain text.

return component {
	title = "Catalog Query Chips",
	category = "Input",
	icon = "tags",
	description = "Removable, editable chips for the recognised parts of a catalog search.",
	when = "Under the catalog search field.",
	props = {
		chips = "list of { id, label, text } from app.catalog.search.chips",
		rest = "the unrecognised text, searched as part of the name",
	},
	example = { chips = { { id = "c0", label = "video", text = "kind:video" }, { id = "c1", label = "size > 1.0 GB", text = "size:>1gb" } } },
	build = function(props: any)
		local children: { any } = {}
		for _, chip in props.chips or {} do
			table.insert(children, ui.row {
				key = chip.id,
				hug = true,
				gap = "small",
				align = "center",
				surface = "secondary",
				style = { radius = 10, padding = { 2, 4, 2, 8 } },
				ui.text { chip.label, size = "small" },
				ui.button { icon = "x", small = true, variant = "ghost", msg = { catalog_drop = chip.id } },
			})
		end
		if #children == 0 then
			return ui.row {}
		end
		return ui.row { wrap = true, gap = "small", padding = "small", table.unpack(children) }
	end,
}
