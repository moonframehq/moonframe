local records = use "record-views"

return mod<<any>> {
	tab = { title = "Contract review", icon = "clipboard-list", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return records {
			id = "contracts", title = "Demo notices · Local decisions only", group_by = "status",
			fields = {
				{ key = "name", label = "Contract" },
				{ key = "due", label = "Due" },
				{ key = "status", label = "Review", options = { "Pending", "Exception", "Checked" } },
				{ key = "owner", label = "Reviewer" },
				{ key = "notes", label = "Evidence", kind = "notes" },
			},
			rows = {
				{ id = "nc", name = "North · renewal", due = "May 12", status = "Pending", owner = "Sam" },
				{ id = "tide", name = "Tide · payment", due = "May 14", status = "Exception", owner = "Jana", notes = "Amount differs from the signed quote." },
				{ id = "pine", name = "Pine · delivery", due = "May 19", status = "Checked", owner = "Sam", notes = "Receipt on file." },
			},
		}
	end,
}
