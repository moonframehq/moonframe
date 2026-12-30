local search = use "search-field"
local segmented = use "segmented"
local events = {
	{ "10:45", "Ben", "Orders", "Refunded order 103" },
	{ "10:29", "Lin", "Catalog", "Added linen tea towels" },
	{ "09:54", "Ari", "Orders", "Packed order 102" },
	{ "09:21", "Lin", "Catalog", "Changed mug price to $14" },
	{ "09:19", "Ben", "Orders", "Shipped order 101" },
}

return mod<<any>> {
	tab = { title = "Store activity", icon = "store", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { query = "", tab = "All", page = 1 } end,
	update = function(state, msg)
		if msg.select then state.tab, state.page = msg.select, 1
		elseif msg.msg == "query" then state.query, state.page = msg.value, 1
		elseif msg.page then state.page = msg.page end
	end,
	view = function(state)
		local rows: { any } = {}
		for _, event in events do
			if state.tab ~= "All" and event[3] ~= state.tab then continue end
			if not string.find(string.lower(table.concat(event, " ")), string.lower(state.query), 1, true) then continue end
			table.insert(rows, event)
		end
		local visible: { any } = {}
		for i = 3 * state.page - 2, math.min(#rows, 3 * state.page) do
			local item = rows[i]
			table.insert(visible, ui.row { padding = "normal", align = "center",
				ui.text { item[1], tone = "muted" }, ui.text { item[2], weight = "semibold", style = { width = 60 } },
				ui.text { item[4], wrap = true },
			})
		end
		return ui.column { padding = "large", scroll = true, grow = true, gap = "normal",
			ui.text { "Store log · Demo", size = "title", weight = "semibold" },
			segmented { selected = state.tab, options = { { label = "All" }, { label = "Catalog" }, { label = "Orders" } } },
			search { id = "filter", value = state.query, change = "query", placeholder = "Filter by person or action" },
			ui.column { table.unpack(visible) }, ui.divider(),
			ui.row { align = "center", ui.text { `{#rows} events`, tone = "muted" }, ui.spacer(),
				ui.button { "Previous", disabled = state.page == 1, msg = { page = state.page - 1 } },
				ui.button { "Next", disabled = state.page * 3 >= #rows, msg = { page = state.page + 1 } } },
		}
	end,
}
