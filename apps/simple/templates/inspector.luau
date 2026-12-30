local inspector = use "ui-inspector"

return mod<<any>> {
	tab = { title = "UI inspector", icon = "scan-eye", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		if previous and previous.seats then return previous end
		return { note = "", kit = false, seats = 0 }
	end,
	update = function(state, msg)
		if type(msg) ~= "table" or msg.inspector ~= "workshop" then return end
		if msg.action == "note" and type(msg.value) == "string" then
			state.note = msg.value
		elseif msg.action == "kit" then
			state.kit = msg.value == true
		elseif msg.action == "reserve" then
			state.seats += 1
		end
	end,
	view = function(state)
		return inspector {
			id = "workshop", title = "Workshop · Demo", selected = "venue", width = 280,
			events = true, values = { note = state.note, kit = state.kit },
			root = { id = "card", name = "Workshop", kind = "stack", padding = 16, gap = 16, children = {
				{ id = "header", name = "Event", kind = "stack", padding = 12, gap = 4, fill = "tint", children = {
					{ id = "series", name = "Series", kind = "text", label = "FIELD NOTES   /   04", tone = "accent", weight = "bold", size = "small" },
					{ id = "title", name = "Title", kind = "text", label = "Night photography", weight = "bold", size = "title" },
					{ id = "date", name = "Date", kind = "text", label = "Friday · 7–9 pm", tone = "muted" },
					{ id = "venue", name = "Venue", kind = "text", label = "Pier 12 · North entrance", minimum = 320 },
				} },
				{ id = "options", name = "Preferences", kind = "stack", gap = 12, children = {
					{ id = "note", name = "Note", kind = "input", label = "Note for the instructor" },
					{ id = "kit", name = "Equipment", kind = "toggle", label = "Include a tripod" },
				} },
				{ id = "booking", name = "Booking", kind = "stack", flow = "row", gap = 12, children = {
					{ id = "reserve", name = "Reserve", kind = "button", label = "Add seat" },
					{ id = "count", name = "Seats", kind = "text", label = `{state.seats} reserved`, tone = "muted" },
				} },
			} },
		}
	end,
}
