local dashboard = use "data-dashboard"

return mod<<any>> {
	tab = { title = "Acquisition", icon = "chart-column", props = { chat = "right", width = 340 } },
	agents = true,
	view = function()
		return dashboard {
			id = "acquisition", title = "Lead sources", source = "Demo campaign results", updated = "End of June",
			fields = { "month", "channel", "leads", "revenue" },
			group_by = "month", split_by = "channel", measure = "revenue", aggregate = "sum",
			rows = {
				{ month = "Apr", channel = "Search", leads = 16, revenue = 3200 },
				{ month = "Apr", channel = "Events", leads = 12, revenue = 1500 },
				{ month = "Apr", channel = "Referral", leads = 7, revenue = 2100 },
				{ month = "May", channel = "Search", leads = 22, revenue = 4400 },
				{ month = "May", channel = "Events", leads = 9, revenue = 900 },
				{ month = "May", channel = "Referral", leads = 12, revenue = 3600 },
				{ month = "Jun", channel = "Search", leads = 26, revenue = 5200 },
				{ month = "Jun", channel = "Events", leads = 18, revenue = 2600 },
				{ month = "Jun", channel = "Referral", leads = 11, revenue = 3300 },
			},
		}
	end,
}
