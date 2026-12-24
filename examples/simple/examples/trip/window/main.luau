local trip_map = use "trip-map"

-- The places are real. What a card says of the hours is a guess, and says so.
return mod {
	tab = { title = "Map", icon = "map", props = { chat = "right", width = 360 } },
	agents = true,
	view = function(state, app)
		return trip_map {
			id = "trip",
			title = "A weekend in Big Sur",
			stops = {
				{ name = "San Francisco", lat = 37.7749, lon = -122.4194, note = "Saturday morning" },
				{
					name = "Bixby Creek Bridge",
					lat = 36.3715,
					lon = -121.9018,
					note = "First stop",
					about = "The arch over the canyon in all the photos.",
					warning = "Highway 1 closes along here after slides. Check it before you leave.",
					facts = { { label = "When", value = "Saturday, about 1 pm (a guess)" }, { label = "Parking", value = "Small pull-outs, often full" } },
				},
				{
					name = "Pfeiffer Big Sur",
					lat = 36.2509,
					lon = -121.7865,
					note = "1 night",
					about = "Redwoods along the river, with a campground and a lodge in the park.",
					facts = { { label = "When", value = "Saturday evening (a guess)" }, { label = "Booked", value = "Nothing yet" } },
				},
				{
					name = "McWay Falls",
					lat = 36.1578,
					lon = -121.6722,
					note = "Sunday, then home",
					about = "A waterfall onto a beach. You see it from a short path above: the beach itself is closed.",
					facts = { { label = "When", value = "Sunday morning (a guess)" } },
				},
			},
		}
	end,
}
