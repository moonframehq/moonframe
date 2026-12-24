local trip_map = use "trip-map"

return mod {
	tab = { title = "Big Sur", icon = "map", props = { chat = "right", width = 360 } },
	agents = true,
	view = function()
		return trip_map { id = "trip", title = "Big Sur weekend", travel = "car", stops = {
			{ name = "San Francisco", lat = 37.7749, lon = -122.4194, note = "Start, Saturday morning" },
			{ name = "Monterey", lat = 36.6002, lon = -121.8947, place = "Monterey, California", note = "Lunch by the harbor" },
			{ name = "Point Lobos", lat = 36.5216, lon = -121.9528, place = "Point Lobos State Natural Reserve", note = "Saturday afternoon: a walk on the cliffs" },
			{ name = "Bixby Bridge", lat = 36.3714, lon = -121.9019, place = "Bixby Creek Bridge", note = "Stop for the view" },
			{ name = "Big Sur", lat = 36.2704, lon = -121.8081, place = "Big Sur", note = "The night, then a slow Sunday" },
		} }
	end,
}
