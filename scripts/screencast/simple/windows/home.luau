-- The home asked for in the film: a baker's morning. The figures are examples.
local task_check = use "task-check"

local ORDERS = {
	{ id = "ines", name = "Ines", what = "2 sourdough, 6 croissants", at = "8:30" },
	{ id = "cafe", name = "Café Lumen", what = "40 croissants, 12 baguettes", at = "9:00" },
	{ id = "omar", name = "Omar", what = "Birthday cake, almond", at = "11:15" },
	{ id = "school", name = "Hill School", what = "60 bread rolls", at = "12:00" },
}
local STOCK = {
	{ name = "Butter", left = 0.12, note = "3 kg" },
	{ name = "Rye flour", left = 0.24, note = "9 kg" },
	{ name = "Almonds", left = 0.55, note = "4 kg" },
	{ name = "Bread flour", left = 0.82, note = "85 kg" },
}

return mod {
	tab = { title = "Crumb today", icon = "croissant", props = { chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".home-card"] = { padding = 20, gap = 14, radius = 14, border = "all" },
		[".home-bar"] = { background = "muted-foreground/15", radius = 4 },
	},
	init = function(previous)
		return previous or { done = { ines = true } }
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.toggle then
			state.done[msg.toggle] = not state.done[msg.toggle]
		end
	end,
	view = function(state)
		local orders: { any }, open = { class = "home-card", ui.text { "Orders", size = "large", weight = "semibold" } }, 0
		for _, order in ORDERS do
			local done = state.done[order.id] == true
			open += if done then 0 else 1
			table.insert(orders, ui.row { align = "center", gap = "normal",
				task_check { state = if done then "done" else "open", msg = { toggle = order.id } },
				ui.column { gap = "none", grow = true, ui.text { order.name, weight = "medium" },
					ui.text { order.what, tone = "muted", size = "small" } },
				ui.text { order.at, weight = "medium" } })
		end
		local stock: { any } = { class = "home-card", ui.text { "Running low", size = "large", weight = "semibold" } }
		for _, item in STOCK do
			local color = if item.left < 0.2 then "danger" elseif item.left < 0.3 then "warning" else "accent"
			table.insert(stock, ui.column { gap = "small",
				ui.row { ui.text { item.name }, ui.spacer(), ui.text { item.note, tone = "muted" } },
				ui.row { class = "home-bar", width = 236, height = 8,
					ui.row { width = math.floor(236 * item.left), height = 8, style = { background = color, radius = 4 } } } })
		end
		return ui.column { grow = true, scroll = true, align = "center", justify = "center", padding = "large",
			ui.column { width = 700, style = { gap = 24 },
				ui.column { gap = "small", ui.text { "Good morning", size = "headline", weight = "semibold" },
					ui.text { `{open} orders to go, and butter for one more day.`, tone = "muted", size = "large" } },
				ui.row { style = { gap = 20 }, align = "start",
					ui.column { width = 404, ui.column(orders) }, ui.column { width = 276, ui.column(stock) } } },
		}
	end,
}
