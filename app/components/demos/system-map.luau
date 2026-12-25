-- Where a small service runs. Click a card to see what it touches, or
-- follow a loop. Drag or scroll to move, pinch to zoom.
local chips = use "chips"
local system_map = use "system-map"

local LOOPS = {
	{ id = "live", label = "Going live", items = { "agent", "code", "tests", "site" } },
	{ id = "trouble", label = "Errors", items = { "site", "errors", "agent" } },
}

local PLACES: { any } = {
	{
		id = "laptop",
		title = "Laptop",
		note = "23 GB free",
		sections = {
			{
				items = {
					{ id = "agent", title = "Agent", detail = "1 thread working", tone = "success", points = { 2, 3, 2, 5, 4, 6, 3, 4 } },
					{ id = "files", title = "Working files", detail = "Saved just now", store = true },
					{ id = "checks", title = "Regular checks", detail = "Every hour" },
				},
			},
		},
	},
	{
		id = "github",
		title = "GitHub",
		sections = {
			{
				title = "The service",
				items = {
					{ id = "code", title = "Code", icon = "git-branch", detail = "Changed 8 min ago", store = true },
					{ id = "tests", title = "Full tests", detail = "Last run passed", tone = "success" },
				},
			},
			{ title = "What went wrong", items = { { id = "errors", title = "Errors", detail = "2 this week", store = true } } },
		},
	},
	{
		id = "cloud",
		title = "Cloud",
		sections = {
			{
				items = {
					{ id = "site", title = "Website", detail = "Answers in 80 ms", tone = "success", wide = true, points = { 5, 6, 5, 7, 6, 5, 8, 6, 5 } },
					{ id = "data", title = "Database", detail = "91% full", tone = "warning", store = true },
				},
			},
		},
	},
}

return mod {
	init = function(previous: any): any
		return previous or { selected = "agent" }
	end,

	update = function(state: any, msg: any)
		if type(msg) == "table" and msg.select then
			state.selected = if state.selected == msg.select then nil else msg.select
		end
	end,

	view = function(state: any)
		return ui.column {
			width = 760,
			height = 460,
			gap = "normal",
			chips { chips = LOOPS :: any, selected = { state.selected }, event = "select" },
			system_map {
				id = "service",
				selected = state.selected,
				places = PLACES,
				loops = LOOPS,
				legend = { main = "Code", line = "Data", dashed = "Signals" },
				links = {
					{ from = "agent", to = "code", kind = "main", note = "Gets code from the agent" },
					{ from = "agent", to = "files", note = "Written by the agent" },
					{ from = "checks", to = "agent", kind = "dashed", note = "Wakes the agent" },
					{ from = "code", to = "tests", kind = "main", note = "Tries each change" },
					{ from = "tests", to = "site", kind = "main", note = "Put live once they pass" },
					{ from = "site", to = "data", note = "Read by the website" },
					{ from = "site", to = "errors", kind = "dashed", note = "Hears what fails" },
					{ from = "errors", to = "agent", kind = "dashed", note = "Sent to the agent" },
				},
			},
		}
	end,
}
