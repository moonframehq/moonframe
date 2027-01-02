local feed_reader = use "feed-reader"

return mod {
	tab = { title = "NASA", icon = "newspaper", props = { chat = "right", width = 360 } },
	agents = true,
	view = function()
		return feed_reader { id = "nasa", sidebar = false, follow = {
			{ url = "https://www.nasa.gov/technology/feed/", title = "NASA" },
		} }
	end,
}
