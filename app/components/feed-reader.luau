-- A whole RSS reader: the feeds followed, the entries of the one picked, and
-- the article, on the `feeds` provider. It keeps what is picked and typed;
-- the feeds, what is read and what is starred are the provider's, so two
-- readers show the same.

local confirm = use "confirm"
local empty_state = use "empty-state"
local error_state = use "error-state"
local feed_follow = use "feed-follow"
local icon_button = use "icon-button"
local loading = use "loading"
local notice = use "notice"

type Props = {
	id: string?,
	compact: boolean?,
	sidebar: boolean?,
	follow: { any }?,
	height: number?,
	feeds: any,
	to: string?,
}

type State = {
	-- "all", "unread", "starred" or a feed's id.
	view: string,
	-- The entry open, and its article once the provider answered.
	open: string?,
	article: any,
	-- What a compact reader shows: "feeds", "list" or "article".
	page: string,
	-- Read since the view was picked: they stay in "Unread" until it changes.
	kept: { [string]: boolean },
	adding: boolean,
	address: string,
	busy: boolean,
	error: string?,
	-- By address, of those in `follow`: being fetched, why one failed, its
	-- feed's id once followed, and those the user unfollowed since.
	coming: { [string]: boolean },
	failed: { [string]: string },
	followed: { [string]: string },
	dropped: { [string]: boolean },
	-- The addresses `follow` has had, so that one added since is told apart.
	listed: { [string]: boolean },
	-- The address whose feed opens once it is there: the first listed as the
	-- window is new, then one added to it. A pick of the user's own ends it.
	opens: string?,
	-- The feed the user is asked about before it goes.
	removing: string?,
	-- Reveals the row the arrow keys moved to.
	reveal: any,
}

-- An entry's row, and one with no words to show under its title.
-- Feeds of `follow` at most.
local MOST = 50
local ROW = 92
local SHORT = 56
-- A feed's row in the sidebar.
local FEED = 36
local VIEWS = {
	{ id = "all", title = "All articles", icon = "layers" },
	{ id = "unread", title = "Unread", icon = "circle-dot" },
	{ id = "starred", title = "Starred", icon = "star" },
}

local function tall(entry: any): number
	return if entry.excerpt == "" then SHORT else ROW
end

-- What an empty column says, in its middle.
local function centred(element: Element): Element
	return ui.column { grow = true, align = "center", justify = "center", element }
end

local function find(list: any, id: string?): any
	for _, item in list or {} do
		if item.id == id then
			return item
		end
	end
	return nil
end

-- What `follow` names, each `{ url, title, host }`.
local function named(follow: any): { any }
	local list = {}
	for _, one in follow or {} do
		local url = if type(one) == "table" then one.url else one
		if type(url) == "string" and #list < MOST then
			local host = url:match "^%a+://([^/]+)" or url:match "^[^/]+" or url
			table.insert(list, { url = url, host = host, title = (type(one) == "table" and one.title) or host })
		end
	end
	return list
end

-- What an answer to "<kind> <what>" is about; nil for any other message.
local function answers(msg: any, kind: string): string?
	local reply = msg.reply
	if type(reply) == "string" and string.sub(reply, 1, #kind + 1) == `{kind} ` then
		return string.sub(reply, #kind + 2)
	end
	return nil
end

local function first(props: Props): string?
	local list = named(props.follow)
	return list[1] and list[1].url
end

-- Has each feed of `follow` asked for as it comes to be listed.
local function wanted(follow: any): { any }
	local list: { any } = {}
	for _, one in named(follow) do
		-- An id takes no address: its length and a sum over it do.
		local sum = 5381
		for i = 1, #one.url do
			sum = (sum * 33 + string.byte(one.url, i)) % 4294967296
		end
		table.insert(list, feed_follow { id = `f{#one.url}-{string.format("%x", sum)}`, url = one.url })
	end
	return list
end

-- What is on its way, or could not be had, over the articles.
local function news(props: Props, state: State): { any }
	local list: { any } = {}
	for _, one in named(props.follow) do
		local problem = state.failed[one.url]
		if state.coming[one.url] then
			table.insert(list, ui.row { class = "feed-reader-coming", shrink = false, loading { text = `Getting {one.title}…` } })
		elseif problem then
			table.insert(
				list,
				ui.column {
					class = "feed-reader-error",
					shrink = false,
					notice {
						tone = "danger",
						title = `{one.title} can't be shown`,
						text = `{problem} ({one.host})`,
						action = { label = "Try again", msg = { retry = one.url } },
						dismiss = { forget = one.url },
					},
				}
			)
		end
	end
	return list
end

local function entries(feeds: any, state: State): { any }
	local shown = {}
	for _, entry in (feeds and feeds.entries) or {} do
		local view = state.view
		if
			view == "all"
			or entry.feed == view
			or (view == "starred" and entry.starred)
			or (view == "unread" and (not entry.read or state.kept[entry.id] or entry.id == state.open))
		then
			table.insert(shown, entry)
		end
	end
	return shown
end

-- 99+ past that.
local function many(count: number): string
	return if count > 99 then "99+" else tostring(count)
end

local function sidebar(feeds: any, state: State): Element
	-- Plain data: of a hundred feeds only the rows that show are drawn.
	local rows: { any } = {}
	for _, view in VIEWS do
		table.insert(rows, { id = view.id, title = view.title, icon = view.icon, unread = if view.id == "unread" then feeds.unread else 0 })
	end
	if #feeds.feeds > 0 then
		table.insert(rows, { heading = "Feeds" })
	end
	for _, feed in feeds.feeds do
		table.insert(rows, { id = feed.id, title = feed.title, icon = if feed.error then "triangle-alert" else "rss", unread = feed.unread, problem = feed.error })
	end
	local function row(i: number): Element
		local one = rows[i]
		if one.heading then
			return ui.text { one.heading, class = "feed-reader-heading" }
		end
		return ui.row {
			key = one.id,
			class = "feed-reader-feed",
			align = "center",
			height = FEED - 2,
			selected = state.view == one.id,
			msg = { view = one.id },
			tooltip = one.problem,
			ui.icon { name = one.icon :: any, class = if one.problem then "feed-reader-problem" else "feed-reader-quiet" },
			ui.text { one.title, truncate = true },
			ui.spacer(),
			one.unread > 0 and ui.text { many(one.unread), class = "feed-reader-count" },
		}
	end
	return ui.column {
		class = "feed-reader-side",
		grow = true,
		gap = "none",
		ui.row {
			class = "feed-reader-bar",
			align = "center",
			shrink = false,
			ui.text { "Feeds", weight = "semibold" },
			ui.spacer(),
			icon_button {
				icon = if feeds.refreshing then "loader-circle" else "refresh-cw",
				tooltip = if feeds.refreshing then "Checking for new articles…" else "Check for new articles",
				msg = "refresh",
				size = "small",
				disabled = feeds.refreshing or #feeds.feeds == 0,
			},
			icon_button { icon = "plus", tooltip = "Follow a feed", msg = "adding", size = "small", active = state.adding },
		},
		state.adding and ui.column {
			class = "feed-reader-add",
			shrink = false,
			ui.input {
				id = "address",
				value = state.address,
				placeholder = "Website or feed address",
				change = "address",
				submit = "add",
				keys = { escape = "adding" },
				focus = true,
				disabled = state.busy,
			},
			ui.button {
				if state.busy then "Looking for its feed…" else "Follow",
				small = true,
				variant = "primary",
				msg = "add",
				disabled = state.busy or state.address:match "%S" == nil,
			},
		},
		ui.column { class = "feed-reader-feeds", grow = true, gap = "none", ui.list { id = "feeds", count = #rows, row_height = FEED, row = row } },
	}
end

-- `back` leads to the feeds, where they are not beside it.
local function list(feeds: any, state: State, back: boolean, coming: { any }): Element
	local feed = find(feeds.feeds, state.view)
	local view = find(VIEWS, state.view)
	local shown = entries(feeds, state)
	local names: { [string]: string } = {}
	for _, one in feeds.feeds do
		names[one.id] = one.title
	end
	local unread, short = false, false
	local at
	for i, entry in shown do
		unread = unread or not entry.read
		short = short or entry.excerpt == ""
		if entry.id == state.open then
			at = i
		end
	end
	-- What an arrow key opens: the entry beside the open one.
	local function beside(row: number): any
		local entry = shown[row]
		return if entry then { open = entry.id, row = row } else nil
	end

	-- Asked for each row, so only when some are shorter.
	local height: any = ROW
	if short then
		height = function(i: number): number
			return tall(shown[i])
		end
	end

	local body
	if #feeds.feeds == 0 then
		body = centred(empty_state {
			icon = "rss",
			title = "No feeds yet",
			message = "Follow a website to read its articles here.",
			action = "Follow a feed",
			msg = "adding",
		})
	elseif #shown == 0 then
		body = centred(empty_state {
			icon = if state.view == "starred" then "star" else "check-check",
			title = if state.view == "starred" then "Nothing starred" elseif state.view == "unread" then "All read" else "No articles",
			message = if state.view == "starred" then "Star an article to keep it here." else nil,
		})
	else
		body = ui.list {
			id = "entries",
			count = #shown,
			row_height = height,
			scroll_to = state.reveal,
			row = function(i)
				local entry = shown[i]
				return ui.row {
					key = entry.id,
					class = "feed-reader-entry",
					height = tall(entry) - 4,
					align = "start",
					selected = entry.id == state.open,
					msg = { open = entry.id },
					ui.row { class = if entry.read then "feed-reader-read" else "feed-reader-unread", width = 7, height = 7, shrink = false },
					ui.column {
						grow = true,
						gap = "none",
						ui.row {
							align = "center",
							ui.text { names[entry.feed] or "", class = "feed-reader-meta", truncate = true },
							ui.spacer(),
							entry.starred and ui.icon { name = "star", class = "feed-reader-star" },
							ui.text { ui.date(entry.time, { style = "short" }), class = "feed-reader-meta", wrap = false },
						},
						ui.text {
							entry.title,
							class = if entry.read then "feed-reader-title" else "feed-reader-title feed-reader-new",
							truncate = true,
						},
						entry.excerpt ~= "" and ui.text { entry.excerpt, class = "feed-reader-excerpt", lines = 2 },
					},
				}
			end,
		}
	end

	local parts: { any } = table.clone(coming)
	table.insert(parts, ui.column { grow = true, gap = "none", body })

	return ui.column {
		class = "feed-reader-list",
		grow = true,
		gap = "none",
		keys = { down = beside(if at then at + 1 else 1), up = at and beside(at - 1) or nil },
		ui.row {
			class = "feed-reader-bar",
			align = "center",
			shrink = false,
			back and icon_button { icon = "chevron-left", tooltip = "Feeds", msg = { page = "feeds" }, size = "small" },
			ui.text { if feed then feed.title elseif view then view.title else "Articles", weight = "semibold", truncate = true },
			ui.spacer(),
			icon_button {
				icon = "check-check",
				tooltip = "Mark all as read",
				msg = "read-all",
				size = "small",
				disabled = not unread or state.view == "starred",
			},
			feed and icon_button { icon = "trash-2", tooltip = "Unfollow", msg = { remove = feed.id }, size = "small", tone = "danger" },
		},
		feed and feed.error and ui.text { `Not updated: {feed.error}`, class = "feed-reader-trouble" },
		table.unpack(parts),
	}
end

-- The article as a page: its margins are its own, so its scrollbar stays at
-- the pane's edge, and code wraps rather than being cut. What the article
-- styles itself comes after, and wins.
local function page(html: string, compact: boolean): string
	local margin = if compact then "4px 20px 24px" else "8px 40px 40px"
	return `<style>body \{ margin: {margin}; line-height: 1.5; } pre \{ white-space: pre-wrap; }</style>{html}`
end

-- The article for a build without `ui.html`: its words, a line each.
local function words(text: string, compact: boolean): Element
	local parts: { Element } = {}
	for line in text:gmatch "[^\n]+" do
		local rest = line
		-- A text holds 16 KiB: a longer paragraph goes on in the next.
		while rest ~= "" do
			local cut = utf8.offset(rest, 4000)
			table.insert(parts, ui.text(if cut then rest:sub(1, cut - 1) else rest))
			rest = if cut then rest:sub(cut) else ""
		end
	end
	-- Past what a view holds, the lines share texts rather than go.
	if #parts > 400 then
		parts = {}
		local rest = text
		while rest ~= "" do
			local cut = utf8.offset(rest, 4000)
			table.insert(parts, ui.text(if cut then rest:sub(1, cut - 1) else rest))
			rest = if cut then rest:sub(cut) else ""
		end
	end
	return ui.column { class = if compact then "feed-reader-words feed-reader-words-narrow" else "feed-reader-words", grow = true, scroll = true, table.unpack(parts) }
end

-- `paper` is the colour `ui.html` paints its page, for the pane around it.
local function reading(feeds: any, state: State, compact: boolean, html: boolean, paper: string?): Element
	local entry = find(feeds.entries, state.open)
	local article = state.article
	local function bar(...: any): Element
		return ui.row {
			class = "feed-reader-bar",
			align = "center",
			shrink = false,
			compact and icon_button { icon = "chevron-left", tooltip = "Articles", msg = { page = "list" }, size = "small" },
			ui.spacer(),
			...,
		}
	end
	if state.open == nil then
		return ui.column {
			class = "feed-reader-article",
			grow = true,
			gap = "none",
			bar(),
			#feeds.feeds > 0 and centred(empty_state { icon = "newspaper", title = "Pick an article to read" }),
		}
	elseif article == nil then
		return ui.column { class = "feed-reader-article", grow = true, gap = "none", bar(), loading { block = true } }
	end
	local feed = find(feeds.feeds, article.feed)
	local from = { ui.date(article.time, { style = "long" }) }
	if article.author then
		table.insert(from, 1, article.author)
	end
	if feed then
		table.insert(from, 1, feed.title)
	end
	return ui.column {
		class = "feed-reader-article",
		style = if paper then { background = paper } else nil,
		grow = true,
		gap = "none",
		bar(
			entry and icon_button {
				icon = "star",
				tooltip = if entry.starred then "Remove the star" else "Star",
				msg = { star = not entry.starred },
				size = "small",
				active = entry.starred,
			},
			entry and icon_button { icon = "mail-open", tooltip = "Mark as unread", msg = "unread", size = "small" },
			article.link and icon_button { icon = "external-link", tooltip = "Open in the browser", msg = "browser", size = "small" }
		),
		ui.column {
			class = if compact then "feed-reader-head feed-reader-head-narrow" else "feed-reader-head",
			shrink = false,
			ui.text { article.title, size = "title", weight = "bold", lines = 3 },
			ui.text { table.concat(from, " · "), class = "feed-reader-meta", truncate = true },
		},
		if article.html:match "%S" == nil
			then centred(empty_state { icon = "newspaper", title = "This article has only a title", message = "Open it in the browser to read it." })
			elseif html
			-- Its id is the article's, so the next one starts at its top.
			then ui.column { class = "feed-reader-page", grow = true, gap = "none", ui.html { id = `article-{article.id}`, html = page(article.html, compact), size = 15 } }
			else words(article.text, compact),
	}
end

return component {
	title = "Feed Reader",
	category = "Content",
	icon = "rss",
	description = "A whole RSS, Atom and JSON feed reader: follow a website by its address, feeds with unread counts, their articles, and the one being read, with stars, mark all as read and open in the browser.",
	when = "Let the user follow blogs and news in a pane, a tab or an app of its own. The mod that draws it must be in providers/feeds's `writers`, and the build needs the `feeds` feature (on in the starter app). For a reader of your own design read `app.feeds` and message `provider:feeds`; for one web page use `browser`; for messages use `mail-row`.",
	props = {
		["id"] = "the instance's id, which keeps what is picked; one per reader in a mod (default \"feed-reader\")",
		["compact"] = "one column, for a side panel: the feeds, the articles or the article, with a way back",
		["sidebar"] = "false leaves out the feeds' own column, for a window under about 1,000 pixels: they open in place of the articles",
		["follow"] = "feeds the window is about, a list of { url, title? } or addresses: each is followed as the reader shows, and the first opens; one the user unfollows here stays so",
		["height"] = "fixed height in pixels; leave unset to fill the parent",
		["feeds"] = "stands in for `app.feeds`, for a preview or a demo",
		["to"] = "where its requests go (default \"provider:feeds\"; \"parent\" sends them to the mod, as a demo does)",
	},
	styles = {
		[".feed-reader-side"] = { background = "sidebar" },
		[".feed-reader-list"] = { background = "background" },
		[".feed-reader-article"] = { background = "background" },
		[".feed-reader-bar"] = { height = 44, padding = { 0, 12 }, gap = 6, border = "bottom", border_color = "border" },
		[".feed-reader-add"] = { padding = { 10, 12 }, gap = 8, border = "bottom", border_color = "border" },
		[".feed-reader-feeds"] = { padding = { 8, 0, 0, 0 } },
		[".feed-reader-coming"] = { padding = { 12, 18 } },
		[".feed-reader-heading"] = { padding = { 8, 18, 0, 18 }, size = "small", weight = "medium", color = "muted-foreground" },
		[".feed-reader-feed"] = { margin = { 0, 8 }, padding = { 0, 10 }, radius = 8, gap = 8 },
		[".feed-reader-feed:hover"] = { background = "list-hover" },
		[".feed-reader-feed:selected"] = { background = "list-active" },
		[".feed-reader-quiet"] = { color = "muted-foreground" },
		[".feed-reader-problem"] = { color = "warning" },
		[".feed-reader-count"] = { size = "small", color = "muted-foreground" },
		[".feed-reader-trouble"] = { padding = { 8, 14 }, size = "small", color = "warning" },
		[".feed-reader-entry"] = { margin = { 0, 8 }, padding = { 8, 10 }, radius = 8, gap = 8 },
		[".feed-reader-entry:hover"] = { background = "list-hover" },
		[".feed-reader-entry:selected"] = { background = "list-active" },
		[".feed-reader-unread"] = { background = "accent", radius = 999, margin = { top = 6 } },
		[".feed-reader-read"] = { margin = { top = 6 } },
		[".feed-reader-meta"] = { size = "small", color = "muted-foreground" },
		[".feed-reader-star"] = { size = "small", color = "warning" },
		[".feed-reader-title"] = { weight = "medium", color = "muted-foreground" },
		[".feed-reader-new"] = { weight = "semibold", color = "foreground" },
		[".feed-reader-excerpt"] = { size = "small", color = "muted-foreground" },
		[".feed-reader-head"] = { padding = { 32, 40, 16, 40 }, gap = 8 },
		[".feed-reader-head-narrow"] = { padding = { 18, 20, 10, 20 } },
		-- Clear of the divider, which the page would paint over.
		[".feed-reader-page"] = { padding = { left = 1 } },
		[".feed-reader-words"] = { padding = { 8, 40, 32, 40 }, gap = 10 },
		[".feed-reader-words-narrow"] = { padding = { 4, 20, 20, 20 } },
		[".feed-reader-error"] = { padding = 10 },
	},
	example = {
		id = "example",
		height = 380,
		to = "parent",
		feeds = {
			available = true,
			refreshing = false,
			unread = 1,
			feeds = {
				{ id = "1", title = "Field Notes", host = "example.com", unread = 1 },
				{ id = "2", title = "Slow Software", host = "example.org", unread = 0 },
			},
			entries = {
				{ id = "7", feed = "1", title = "A quiet page", excerpt = "Reading without the noise, one article at a time.", time = 1798099200, read = false, starred = false },
				{ id = "6", feed = "2", title = "Tools that last", excerpt = "What a program written twenty years ago still teaches.", time = 1797926400, read = true, starred = true },
			},
		},
	},
	usage = [[
local feed_reader = use "feed-reader"

-- In a pane that fills its space. It follows, reads and stars by itself; list
-- the mod in providers/feeds's `writers`:
feed_reader { id = "news" }

-- For a site the user asked for: it follows the feed and opens on it.
feed_reader { id = "nyt", sidebar = false, follow = {
	{ url = "https://rss.nytimes.com/services/xml/rss/nyt/HomePage.xml", title = "NYT Top Stories" },
} }

-- In a narrow side panel, one column at a time:
feed_reader { id = "news", compact = true }
]],
	-- The provider lets it follow feeds as its mod: no other mod may drive it.
	guarded = true,

	init = function(previous: State?, props: Props)
		local kept: any = if type(previous) == "table" then previous else {}
		local state: State = {
			view = kept.view or "all",
			open = kept.open,
			article = kept.article,
			page = kept.page or "list",
			kept = {},
			adding = false,
			address = "",
			busy = false,
			coming = {},
			failed = {},
			followed = {},
			dropped = kept.dropped or {},
			listed = kept.listed or {},
		}
		local to = props.to or "provider:feeds"
		local sends: { any } = {}
		-- Its answer went to the reader before this one.
		if state.open and state.article == nil then
			table.insert(sends, { to = to, msg = { open = state.open, id = `open {state.open}` } })
		end
		return state, sends
	end,

	update = function(state: State, msg: any, props: Props)
		local to = props.to or "provider:feeds"
		local function ask(what: any)
			return state, { { to = to, msg = what } }
		end
		local function open(id: string)
			state.open = id
			state.article = nil
			state.page = "article"
			-- A feed on its way must not take the user out of it.
			state.opens = nil
			state.kept[id] = true
			state.error = nil
			return ask { open = id, id = `open {id}` }
		end

		if msg == "adding" then
			state.adding = not state.adding
			state.page = if state.adding then "feeds" else state.page
			state.address = ""
			state.error = nil
		elseif msg == "add" then
			if not state.busy and state.address:match "%S" then
				state.busy = true
				state.error = nil
				return ask { add = state.address, id = "add" }
			end
		elseif msg == "refresh" then
			return ask { refresh = true }
		elseif msg == "read-all" then
			return ask { read_all = if state.view == "all" or state.view == "unread" then true else state.view }
		elseif msg == "unread" then
			return ask { unread = state.open }
		elseif msg == "browser" then
			if state.article and state.article.link then
				return state, { { to = "app:open", msg = state.article.link } }
			end
		elseif msg == "forget-error" then
			state.error = nil
		elseif msg == "keep" then
			state.removing = nil
		elseif msg == "unfollow" then
			local feed = state.removing
			state.removing = nil
			state.view = "all"
			state.page = "feeds"
			-- `follow` does not bring it back.
			for url, id in state.followed do
				if id == feed then
					state.dropped[url] = true
				end
			end
			if state.article and state.article.feed == feed then
				state.open = nil
				state.article = nil
			end
			return ask { remove = feed }
		elseif type(msg) ~= "table" then
			return nil
		elseif answers(msg, "open") then
			-- One to an entry left since is dropped, a refusal too.
			if answers(msg, "open") ~= state.open then
				return nil
			elseif msg.ok and msg.article then
				state.article = msg.article
			else
				state.open = nil
				state.page = "list"
				state.error = msg.error
			end
		elseif msg.wanted then
			local url: string = msg.wanted
			if next(state.listed) == nil then
				state.opens = first(props)
			elseif not state.listed[url] and state.opens == nil then
				state.opens = url
			end
			state.listed[url] = true
			-- One the user unfollowed here stays so.
			if not state.dropped[url] then
				state.coming[url] = true
				state.failed[url] = nil
				return ask { followed = url, id = `followed {url}` }
			end
		elseif answers(msg, "followed") or answers(msg, "follow") then
			local looked = answers(msg, "followed")
			local url = looked or answers(msg, "follow") or ""
			if looked and msg.ok and msg.feed == nil then
				return ask { add = url, id = `follow {url}` }
			end
			state.coming[url] = nil
			if not msg.ok then
				state.failed[url] = msg.error or "It could not be read"
			else
				state.followed[url] = msg.feed
			end
			if state.opens == url then
				state.opens = nil
				if msg.ok then
					state.view = msg.feed
					state.page = "list"
					state.kept = {}
				end
			end
		elseif msg.reply == "add" then
			state.busy = false
			state.error = msg.error
			if msg.ok then
				state.adding = false
				state.address = ""
				state.view = msg.feed
				state.page = "list"
				state.kept = {}
			end
		elseif msg.reply ~= nil or msg.ok == false then
			state.error = msg.error
		elseif msg.msg == "address" then
			state.address = msg.value
			state.adding, state.page = true, "feeds"
		elseif msg.msg == "add" then
			-- Enter in the field.
			if not state.busy and msg.value:match "%S" then
				state.address = msg.value
				state.busy = true
				state.error = nil
				return ask { add = msg.value, id = "add" }
			end
		elseif msg.msg == "adding" then
			state.adding = false
		elseif msg.retry then
			state.failed[msg.retry] = nil
			state.coming[msg.retry] = true
			return ask { add = msg.retry, id = `follow {msg.retry}` }
		elseif msg.forget then
			state.failed[msg.forget] = nil
		elseif msg.view then
			state.view = msg.view
			state.opens = nil
			state.page = "list"
			state.kept = {}
		elseif msg.page then
			state.page = msg.page
		elseif msg.remove then
			state.removing = msg.remove
		elseif msg.star ~= nil then
			return ask { star = state.open, on = msg.star }
		elseif msg.open then
			if msg.row then
				state.reveal = { row = msg.row, seq = ((state.reveal and state.reveal.seq) or 0) + 1 }
			end
			return open(msg.open)
		end
		return state, {}
	end,

	build = function(props: Props, kept: any, app: any)
		local state: State = kept
		-- A still preview has no `app`.
		local built = (app and app.capabilities) or {}
		local feeds = props.feeds or (app and app.feeds)
		local body
		if props.feeds == nil and built.feeds == false then
			body = empty_state { icon = "rss", title = "No feeds in this app", message = "It was built without the `feeds` feature." }
		elseif feeds == nil then
			-- Keep a draft while the first snapshot is in flight. Subscribing
			-- still takes an explicit Follow after the service is ready.
			body = ui.column {
				grow = true, align = "center", justify = "center", padding = "large",
				ui.column { max_width = 420,
					ui.text { "Feed reader", size = "title", weight = "semibold" },
					ui.text { "Enter a blog address while waiting for feeds to connect.", tone = "muted", wrap = true },
					ui.input { id = "address", value = state.address, placeholder = "Website or feed address", change = "address" },
				},
			}
		elseif not feeds.available then
			body = error_state { block = true, title = "Your feeds can't be opened", message = feeds.error }
		else
			local html = built.html == true
			local paper = if not html then nil elseif app.dark then "#202020" else "#ffffff"
			local gone = find(feeds.feeds, state.removing)
			local compact = props.compact == true
			-- A feed unfollowed in another window leaves this one on all.
			if not find(VIEWS, state.view) and not find(feeds.feeds, state.view) then
				state = table.clone(state)
				state.view = "all"
			end
			local coming = news(props, state)
			local panes
			if #coming > 0 and #feeds.feeds == 0 and state.page ~= "feeds" then
				-- Nothing to read yet but what is on its way.
				panes = centred(ui.column { max_width = 420, gap = "none", table.unpack(coming) })
			elseif compact then
				panes = if state.page == "feeds"
					then sidebar(feeds, state)
					elseif state.page == "article" then reading(feeds, state, true, html, paper)
					else list(feeds, state, true, coming)
			elseif props.sidebar == false then
				panes = ui.hsplit {
					id = "feed-reader-two",
					ui.pane {
						size = 320,
						min = 240,
						max = 520,
						fixed = true,
						gap = "none",
						padding = "none",
						if state.page == "feeds" then sidebar(feeds, state) else list(feeds, state, true, coming),
					},
					ui.pane { gap = "none", padding = "none", reading(feeds, state, false, html, paper) },
				}
			else
				panes = ui.hsplit {
					id = "feed-reader",
					ui.pane { size = 220, min = 160, max = 360, fixed = true, gap = "none", padding = "none", sidebar(feeds, state) },
					ui.pane { size = 320, min = 240, max = 520, fixed = true, gap = "none", padding = "none", list(feeds, state, false, coming) },
					ui.pane { gap = "none", padding = "none", reading(feeds, state, false, html, paper) },
				}
			end
			body = ui.column {
				grow = true,
				gap = "none",
				state.error and ui.column {
					class = "feed-reader-error",
					shrink = false,
					notice { tone = "danger", text = state.error, dismiss = "forget-error" },
				},
				panes,
				confirm {
					open = gone ~= nil,
					title = `Unfollow {if gone then gone.title else "this feed"}?`,
					message = "Its articles go too, the starred ones included.",
					confirm = "unfollow",
					confirm_label = "Unfollow",
					cancel = "keep",
					danger = true,
				},
			}
		end
		return ui.column { class = "feed-reader", grow = props.height == nil, height = props.height, gap = "none", body, table.unpack(wanted(props.follow)) }
	end,
}
