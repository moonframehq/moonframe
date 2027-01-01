-- The Forum's posts as topics, and the lines the page draws of them:
-- `forum_topics {}` gives the functions.
--
-- A topic is a thread, or a post in none with what answers it. A line is
-- `{ day }`, or `{ key, topic }` with `post` and `branch` for a post of one that
-- is unfolded: keys are `t3` for a thread, `p12` for a post.

-- How deep replies are drawn; those further down stay at this.
local DEEPEST = 8

local function key_of(post: any): string
	return `p{post.n}`
end

-- Whether the user has not seen it: it came since the page was last left, and
-- was not gone to since.
local function fresh(post: any, state: any, old: number): boolean
	return post.n > old and not post.user and not (state.read and state.read[key_of(post)])
end

-- The topics of `posts`, the last posted in first. Of each only what is in
-- `found`, those a search left.
local function gather(posts: { any }, found: { any }, in_threads: { any }?): { any }
	local titles: { [number]: any } = {}
	for _, thread in in_threads or {} do
		titles[thread.n] = thread
	end
	local kept: { [number]: boolean } = {}
	for _, post in found do
		kept[post.n] = true
	end
	local of: { [number]: any } = {}
	local by_thread: { [number]: any } = {}
	local all: { any } = {}
	for _, post in posts do
		local thread = post.thread and titles[post.thread]
		local topic: any
		if thread then
			topic = by_thread[thread.n]
			if not topic then
				topic = { key = `t{thread.n}`, thread = thread, posts = {} }
				by_thread[thread.n] = topic
				table.insert(all, topic)
			end
		else
			-- One it answers comes before it.
			topic = post.answers and of[post.answers]
			if not topic or topic.thread then
				topic = { key = key_of(post), root = post, posts = {} }
				table.insert(all, topic)
			end
		end
		of[post.n] = topic
		-- Who began it, also when a search leaves that post out.
		topic.first = topic.first or post
		if kept[post.n] then
			table.insert(topic.posts, post)
		end
	end
	local list: { any } = {}
	for _, topic in all do
		topic.last = topic.posts[#topic.posts]
		if topic.last then
			table.insert(list, topic)
		end
	end
	table.sort(list, function(a: any, b: any) return a.last.n > b.last.n end)
	return list
end

-- Whether it has more than its own line says.
local function folds(topic: any): boolean
	return topic.thread ~= nil or #topic.posts > 1 or topic.posts[1] ~= topic.root
end

-- The posts of a topic as they answer each other, `{ post, branch }` each. The
-- one a topic is of is its own line.
local function tree(topic: any): { any }
	local here: { [number]: boolean } = {}
	for _, post in topic.posts do
		here[post.n] = post ~= topic.root
	end
	local below: { [number]: { any } } = { [0] = {} }
	for _, post in topic.posts do
		if post ~= topic.root then
			local under = if post.answers and here[post.answers] then post.answers else 0
			below[under] = below[under] or {}
			table.insert(below[under], post)
		end
	end
	local drawn: { any } = {}
	local function add(under: number, before: string, depth: number)
		local list = below[under] or {}
		for index, post in list do
			local last = index == #list
			table.insert(drawn, { post = post, branch = before .. (if last then "└─>" else "├─>") })
			add(post.n, if depth < DEEPEST then before .. (if last then "   " else "│  ") else before, depth + 1)
		end
	end
	add(0, "", 1)
	return drawn
end

-- A search has folds of its own: what it found shows, until folded in it.
local function unfolded(topic: any, state: any): boolean
	if not folds(topic) then
		return false
	elseif (state.text or "") ~= "" then
		return not (state.put_away and state.put_away[topic.key])
	end
	return state.unfolded ~= nil and state.unfolded[topic.key] == true
end

local function unfold(topic: any, state: any, to: boolean)
	if (state.text or "") ~= "" then
		state.put_away[topic.key] = if to then nil else true
	else
		state.unfolded[topic.key] = if to then true else nil
	end
end

local function rows(list: { any }, state: any): { any }
	local drawn: { any } = {}
	local day: string? = nil
	for _, topic in list do
		local of = ui.date(topic.last.at)
		if of ~= day then
			day = of
			table.insert(drawn, { day = of })
		end
		table.insert(drawn, { key = topic.key, topic = topic })
		if unfolded(topic, state) then
			for _, one in tree(topic) do
				table.insert(drawn, { key = key_of(one.post), topic = topic, post = one.post, branch = one.branch })
			end
		end
	end
	return drawn
end

-- The line `key` is on, and its place.
local function at(drawn: { any }, key: string?): (any, number?)
	for index, one in drawn do
		if key and one.key == key then
			return one, index
		end
	end
	return nil, nil
end

-- The post a line is about: of a thread's, the last one, which it shows.
local function about(row: any): any
	return row and (row.post or row.topic.root or row.topic.last)
end

-- The next post not seen after the line `key`, from the top again past the end,
-- with its topic.
local function next_fresh(list: { any }, state: any, old: number, key: string?): (any, any)
	local first: any, first_topic: any = nil, nil
	local past = false
	for _, topic in list do
		past = past or topic.key == key
		local posts: { any } = {}
		for _, one in tree(topic) do
			table.insert(posts, one.post)
		end
		if topic.root and topic.posts[1] == topic.root then
			table.insert(posts, 1, topic.root)
		end
		for _, post in posts do
			if fresh(post, state, old) then
				if past then
					return post, topic
				elseif not first then
					first, first_topic = post, topic
				end
			end
			past = past or key_of(post) == key
		end
	end
	return first, first_topic
end

local all = { about = about, at = at, folds = folds, fresh = fresh, gather = gather, key_of = key_of, next_fresh = next_fresh, rows = rows, unfold = unfold, unfolded = unfolded }

return component {
	title = "Forum Topics",
	category = "Forum",
	icon = "list-tree",
	description = "The functions that make topics, trees of replies and lines of the Forum's posts; it draws nothing.",
	when = "Inside the Forum plugin only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Gathers the topics", tone = "muted" } else all
	end,
}
