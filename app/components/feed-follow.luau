-- Tells what draws it that a feed is wanted, once for each time it appears:
-- a view can't send, so `feed-reader` draws one for each feed its window
-- lists, and one added to the list later speaks up by itself.

type Props = { id: string, url: string }

return component {
	title = "Feed Follow",
	category = "Content",
	icon = "rss",
	description = "Asks for a feed as it is first drawn, for the `feed-reader` around it; draws nothing.",
	when = "`feed-reader` draws one for each feed in its `follow`; use that.",
	props = {
		["id"] = "names the feed: another address, another id",
		["url"] = "the feed's address, sent to what draws it as `{ wanted = url }`",
	},
	example = { id = "example", url = "https://example.com/feed.xml" },
	init = function(_: any, props: Props)
		return {}, { { to = "parent", msg = { wanted = props.url } } }
	end,
	update = function(state: any)
		return state
	end,
	build = function()
		return ui.row { height = 0, shrink = false }
	end,
}
