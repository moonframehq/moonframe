local board = use "diagram-board"

return mod<<any>> {
	tab = { title = "Flowchart", icon = "workflow", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return board {
			id = "flow", pages = {
				{
					id = "proofs", title = "Demo · Review cycle",
					shapes = {
						{ id = "draft", kind = "box", x = 0, y = 0, w = 145, h = 60, label = "Draw cover", fill = "#dbeafe" },
						{ id = "approve", kind = "diamond", x = 220, y = -15, w = 160, h = 90, label = "Approved?", fill = "#ddd6fe" },
						{ id = "print", kind = "pill", x = 460, y = 0, w = 140, h = 60, label = "Print", fill = "#bbf7d0" },
						{ id = "edit", kind = "box", x = 220, y = 155, w = 160, h = 60, label = "Revise", fill = "#fed7aa" },
						{ id = "note", kind = "sticky", x = 460, y = 135, w = 150, h = 90, label = "Order 2 proofs first", fill = "#fef08a" },
					},
					links = {
						{ id = "submit", from = "draft", to = "approve" },
						{ id = "yes", from = "approve", to = "print", label = "Yes" },
						{ id = "no", from = "approve", to = "edit", label = "No" },
						{ id = "revise", from = "edit", to = "draft" },
					},
				},
			},
		}
	end,
}
