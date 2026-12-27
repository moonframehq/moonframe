local diagram_board = use "diagram-board"

return mod {
	tab = { title = "Orders", icon = "workflow", props = { chat = "right", width = 360 } },
	agents = true,
	view = function()
		return diagram_board { id = "orders", pages = {
			{
				id = "order",
				title = "An order",
				shapes = {
					{ id = "order", kind = "pill", x = 0, y = 130, w = 140, h = 56, label = "Order online", fill = "#c7d2fe" },
					{ id = "bake", kind = "box", x = 210, y = 130, w = 140, h = 56, label = "Bake overnight", fill = "#fed7aa" },
					{ id = "pack", kind = "box", x = 420, y = 130, w = 140, h = 56, label = "Pack by 7 am", fill = "#fed7aa" },
					{ id = "pickup", kind = "pill", x = 420, y = 0, w = 140, h = 56, label = "Pick up", fill = "#bbf7d0" },
					{ id = "text", kind = "box", x = 210, y = 0, w = 140, h = 56, label = "Text the customer", fill = "#fbcfe8" },
					{ id = "deliver", kind = "pill", x = 420, y = 260, w = 140, h = 56, label = "Deliver", fill = "#bbf7d0" },
				},
				links = {
					{ id = "l1", from = "order", to = "bake" },
					{ id = "l2", from = "bake", to = "pack" },
					{ id = "l3", from = "pack", to = "text" },
					{ id = "l5", from = "text", to = "pickup" },
					{ id = "l4", from = "pack", to = "deliver" },
				},
			},
		} }
	end,
}
