local sheet = use "spreadsheet"

return mod<<any>> {
	tab = { title = "Vendor research", icon = "table", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		return previous or { selected = { row = 1, key = "price" }, rows = {
			{ name = "Mica", price = "120", days = "5", source = "April quote" },
			{ name = "Atlas", price = "95", days = "9", source = "May catalog" },
			{ name = "Indigo", price = "165", days = "3", source = "Call notes" },
		} }
	end,
	update = function(state, msg)
		if msg.cell then state.selected = msg.cell
		elseif msg.edit then state.rows[msg.edit.row][msg.edit.key] = msg.value
		elseif msg.add then
			table.insert(state.rows, { name = "", price = "", days = "", source = "" })
			state.selected = { row = #state.rows, key = "name" }
		end
	end,
	view = function(state)
		local cell = state.selected
		return ui.column { grow = true, padding = "large", gap = "normal",
			ui.row { align = "center", ui.text { "Print quotes · Demo", size = "title", weight = "semibold" },
				ui.spacer(), ui.button { "Add vendor", msg = { add = true } } },
			ui.row { align = "center", ui.text { `Row {cell.row} · {cell.key}`, tone = "muted" },
				ui.input { id = `{cell.row}-{cell.key}`, grow = true, value = state.rows[cell.row][cell.key], change = { edit = cell } } },
			sheet { grow = true, rows = state.rows, selected = cell, columns = {
				{ key = "name", title = "Vendor", width = 120 }, { key = "price", title = "Cost ($)", width = 90 },
				{ key = "days", title = "Days", width = 75 }, { key = "source", title = "Source" },
			} },
		}
	end,
}
