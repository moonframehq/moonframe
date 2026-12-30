local database = use "record-database"

return mod<<any>> {
	tab = { title = "Client projects", icon = "database", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return database {
			id = "studio", title = "Client projects · Demo", start = "projects",
			tables = {
				{
					key = "clients", label = "Clients",
					fields = { { key = "name", label = "Client" }, { key = "contact", label = "Contact" } },
					rows = {
						{ id = "north", name = "North Studio", contact = "Robin" },
						{ id = "sun", name = "Sun Press", contact = "Mar" },
					},
				},
				{
					key = "projects", label = "Projects",
					fields = {
						{ key = "name", label = "Project" },
						{ key = "client", label = "Client", ref = "clients", required = true },
						{ key = "budget", label = "Budget ($)", kind = "number" },
						{ key = "delivered", label = "Delivered", kind = "check" },
					},
					rows = {
						{ id = "portfolio", name = "Portfolio", client = "north", budget = 2400 },
						{ id = "catalog", name = "Autumn catalog", client = "sun", budget = 6800 },
						{ id = "book", name = "Lookbook", client = "north", budget = 3200, delivered = true },
					},
				},
			},
		}
	end,
}
