-- A feed reader whose feeds this demo plays itself: following any address
-- adds a feed, except one with "missing" in it, and the one in `follow` comes by itself. In an app, leave out `feeds`
-- and `to`: the `feeds` provider does all this.
local feed_reader = use "feed-reader"
local segmented = use "segmented"

local DAY = 86400
local NOW = 1798099200

type State = { feeds: any, bodies: { [string]: string }, last: number, layout: string }

local function entry(id: string, feed: string, title: string, excerpt: string, days: number, read: boolean): any
	return { id = id, feed = feed, title = title, excerpt = excerpt, time = NOW - days * DAY, read = read, starred = false }
end

-- What the provider counts.
local function count(feeds: any)
	feeds.unread = 0
	for _, feed in feeds.feeds do
		feed.unread = 0
		for _, one in feeds.entries do
			if one.feed == feed.id and not one.read then
				feed.unread += 1
			end
		end
		feeds.unread += feed.unread
	end
end

return mod<<State>> {
	init = function(previous)
		if previous then
			return previous
		end
		local state: State = {
			layout = "columns",
			last = 10,
			bodies = {
				["1"] = "<p>A page that asks for nothing is rare. No banner, no pop-up, <b>no counter</b>: only the words, and room around them.</p><p>That is what a feed gives back. You choose who writes to you, and they arrive in order.</p><blockquote>Reading is a conversation at your own pace.</blockquote>",
				["2"] = "<p>Three walks from the station, each under an hour:</p><ol><li>Along the old canal</li><li>Up to the orchard</li><li>Round the harbour, at low tide</li></ol>",
				["3"] = "<p>Some programs written twenty years ago still open their files. What they share:</p><ul><li>a plain format</li><li>few dependencies</li><li>one person who cares</li></ul>",
			},
			feeds = {
				available = true,
				refreshing = false,
				unread = 0,
				feeds = {
					{ id = "a", title = "Field Notes", host = "example.com" },
					{ id = "b", title = "Slow Software", host = "example.org" },
					{ id = "c", title = "The Harbour Post", host = "example.net", error = "The server took too long" },
				},
				entries = {
					entry("1", "a", "A quiet page", "A page that asks for nothing is rare. No banner, no pop-up, no counter: only the words.", 0, false),
					entry("3", "b", "Tools that last", "Some programs written twenty years ago still open their files. What they share.", 1, false),
					entry("2", "a", "Three short walks", "Three walks from the station, each under an hour.", 3, true),
				},
			},
		}
		count(state.feeds)
		return state
	end,

	update = function(state: State, msg: any)
		if msg.layout then
			state.layout = msg.layout
			return state
		end
		local feeds = state.feeds
		local answer: any = { reply = msg.id, ok = true }
		local named
		for _, one in feeds.entries do
			if one.id == (msg.open or msg.star or msg.unread) then
				named = one
			end
		end
		if msg.open and named then
			named.read = true
			local article = table.clone(named)
			article.html = state.bodies[named.id]
			article.text = named.excerpt
			article.link = "https://example.com"
			answer.article = article
		elseif msg.star and named then
			named.starred = msg.on
		elseif msg.unread and named then
			named.read = false
		elseif msg.read_all then
			for _, one in feeds.entries do
				one.read = one.read or msg.read_all == true or one.feed == msg.read_all
			end
		elseif msg.remove then
			for i = #feeds.entries, 1, -1 do
				if feeds.entries[i].feed == msg.remove then
					table.remove(feeds.entries, i)
				end
			end
			for i = #feeds.feeds, 1, -1 do
				if feeds.feeds[i].id == msg.remove then
					table.remove(feeds.feeds, i)
				end
			end
		elseif msg.followed then
			answer.address = msg.followed
		elseif msg.add then
			if string.find(msg.add, "missing", 1, true) then
				answer = { reply = msg.id, ok = false, error = "There is no feed at this address" }
			else
				state.last += 1
				local id = tostring(state.last)
				local host = string.gsub(string.gsub(msg.add, "^%a+://", ""), "/.*$", "")
				table.insert(feeds.feeds, { id = id, title = host, host = host })
				table.insert(feeds.entries, 1, entry(id, id, `Hello from {host}`, "The first article of a new feed.", 0, false))
				state.bodies[id] = "<p>The first article of a new feed.</p>"
				answer.feed = id
			end
		end
		count(feeds)
		return state, { { to = `feed-reader#{state.layout}`, msg = answer } }
	end,

	view = function(state: State)
		local compact = state.layout == "compact"
		return ui.column {
			gap = "normal",
			segmented {
				options = { { id = "columns", label = "Columns" }, { id = "compact", label = "Side panel" } },
				selected = state.layout,
				event = "layout",
			},
			ui.column {
				width = if compact then 340 else 900,
				style = { border = "all", radius = 10, clip = true },
				feed_reader { id = state.layout, compact = compact, height = 460, feeds = state.feeds, to = "parent", follow = { { url = "https://tide.example/feed.xml", title = "Morning Tide" } } },
			},
		}
	end,
}
