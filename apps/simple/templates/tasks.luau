local records = use "record-views"

return mod<<any>> {
	tab = { title = "Launch board", icon = "square-kanban", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return records {
			id = "tasks", title = "Launch week · Demo", view = "board", group_by = "phase",
			fields = {
				{ key = "name", label = "Task" },
				{ key = "phase", label = "Status", options = { "Next", "In progress", "Done" } },
				{ key = "owner", label = "Owner" },
				{ key = "due", label = "Due" },
				{ key = "detail", label = "Acceptance criteria", kind = "notes" },
			},
			rows = {
				{ id = "announce", name = "Write launch post", phase = "Next", owner = "Cam", due = "Friday", detail = "Include a link to the new guide." },
				{ id = "mobile", name = "Test mobile checkout", phase = "In progress", owner = "May", due = "Thursday", detail = "Try both pickup and delivery." },
				{ id = "guide", name = "Publish size guide", phase = "Done", owner = "Jo", due = "Tuesday" },
			},
		}
	end,
}
