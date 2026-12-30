-- The Forum's threads, and who is woken for what: `forum_threads {}` gives the
-- functions.
--
-- A thread is `{ n, title, by, at, project, files, host, closed, followers }`,
-- shown as `T3`; `followers` are windows, `closed` the post that closed it, or
-- true for the user. A follower gets its posts whole in what is new, as it next
-- looks: nothing wakes it. Only a wait does, once: `{ by, name, post, from }`, for an
-- answer after the post `from`, or the end of some work.

local forum_places = use "forum-places"
local places: any = forum_places {}

-- The most characters of a title, and of what a wake says of a post.
local LONGEST, TOLD = 60, 160
-- The most a chat waits for at once.
local WAITS = 10
-- Words that tell no subject from another.
local PLAIN: { [string]: boolean } = {}
for _, word in { "a", "an", "and", "for", "from", "in", "into", "of", "on", "or", "the", "to", "with" } do
	PLAIN[word] = true
end

local function find(state: any, n: any): any
	for _, thread in state.threads do
		if thread.n == n then
			return thread
		end
	end
	return nil
end

local function words_of(title: string): ({ [string]: boolean }, number)
	local words: { [string]: boolean } = {}
	local count = 0
	for word in string.gmatch(string.lower(title), "[%w\128-\255]+") do
		if not PLAIN[word] and not words[word] then
			words[word] = true
			count += 1
		end
	end
	return words, count
end

-- Whether two titles are about one thing: most words of the shorter are in the
-- other, and more than one is.
local function alike(a: string, b: string): boolean
	if string.lower(a) == string.lower(b) then
		return true
	end
	local mine, most = words_of(a)
	local theirs, other = words_of(b)
	local both = 0
	for word in mine do
		both += if theirs[word] then 1 else 0
	end
	return both >= 2 and both / math.min(most, other) > 0.6
end

-- An open thread that `title`, or the files of `place`, is about already.
local function near(state: any, title: string, place: any, host: string?): any
	local by_files: any = nil
	for index = #state.threads, 1, -1 do
		local thread = state.threads[index]
		if not thread.closed then
			local other_project = place.project and thread.project and place.project ~= thread.project
			if not other_project and alike(thread.title, title) then
				return thread
			elseif not by_files and #places.shared({ project = place.project, files = place.files, host = host }, thread) > 0 then
				by_files = thread
			end
		end
	end
	return by_files
end

-- The thread `named` in a call: its number, or a title that starts one unless
-- there is one like it (`new` starts it all the same). Or what is wrong.
local function named(state: any, msg: any, text: string, place: any): (any, string?)
	local number = tonumber(string.match(text, "^#?[Tt]?(%d+)$") or "")
	if number then
		local thread = find(state, number)
		return thread, if thread then nil else `There is no thread T{number} now`
	elseif (utf8.len(text) or math.huge) > LONGEST then
		return nil, `A thread's title is up to {LONGEST} characters`
	end
	local like = not msg.args.new and near(state, text, place, msg.host)
	if like and string.lower(like.title) == string.lower(text) then
		return like, nil
	elseif like then
		return nil, `T{like.n} "{like.title}" looks to be about this already. Post there with \`thread\` = "T{like.n}", or start yours all the same with \`new\` = true`
	end
	return { title = text, by = msg.by, at = msg.at, host = msg.host, project = place.project, files = place.files, followers = {} }, nil
end

-- Puts the post `made` in `thread`, whose author follows it from now on.
local function put(state: any, thread: any, made: any, closes: boolean?)
	if not thread.n then
		state.last_thread += 1
		thread.n = state.last_thread
		table.insert(state.threads, thread)
	end
	made.thread = thread.n
	if made.by then
		thread.followers[made.by] = true
	end
	-- One more word opens it again.
	thread.closed = if closes then made.n else nil
end

-- Forgets the threads with no post left.
local function trimmed(state: any)
	local used: { [number]: boolean } = {}
	for _, post in state.posts do
		if post.thread then
			used[post.thread] = true
		end
	end
	local kept: { any } = {}
	for _, thread in state.threads do
		if used[thread.n] then
			table.insert(kept, thread)
		end
	end
	state.threads = kept
end

-- How many posts each thread has, and its newest.
local function counts(posts: { any }): { [number]: any }
	local all: { [number]: any } = {}
	for _, post in posts do
		if post.thread then
			local one = all[post.thread] or { count = 0 }
			one.count += 1
			one.last = post
			all[post.thread] = one
		end
	end
	return all
end

-- The threads, the open ones first, and of those the last posted in.
local function sorted(threads: { any }, posts: { any }): ({ any }, { [number]: any })
	local count = counts(posts)
	local list = table.clone(threads)
	local function last(thread: any): number
		return if count[thread.n] then count[thread.n].last.n else 0
	end
	table.sort(list, function(a: any, b: any)
		if (a.closed == nil) ~= (b.closed == nil) then
			return a.closed == nil
		end
		return last(a) > last(b)
	end)
	return list, count
end

local function follows(state: any, by: string?, n: any): boolean
	local thread = if by and n then find(state, n) else nil
	return thread ~= nil and thread.followers[by] == true
end

-- What a wait is over with: the post that ends it, or true when the chat that
-- could is gone. `stand` is the desk's.
local function met(state: any, chats: { any }?, wait: any, stand: any): any
	local about: any = nil
	for _, post in state.posts do
		if post.n == wait.post then
			about = post
		elseif about and about.kind ~= "doing" and post.answers == wait.post and post.n > wait.from and not (post.by == wait.by and post.name == wait.name) and post.kind ~= "ask" and post.kind ~= "poke" then
			return post
		end
	end
	if not about then
		return true
	elseif about.done then
		for _, post in state.posts do
			if post.n == about.done then
				return post
			end
		end
		return true
	end
	-- One's own question is open while one's own chat is there.
	return if about.by ~= wait.by and stand(about, chats) == "gone" then true else nil
end

-- Has the chat `by` woken once the post `n` is answered or done.
local function wait(state: any, by: string, n: number, name: string?): string?
	local count = 0
	for _, one in state.waits do
		if one.by == by then
			count += 1
			if one.post == n and one.name == name then
				return nil
			end
		end
	end
	if count >= WAITS then
		return `You wait for {WAITS} posts already`
	end
	table.insert(state.waits, { by = by, name = name, post = n, from = state.last })
	return nil
end

-- The agent `name` of the chat `by` was just shown `posts`: it need not be woken for them.
local function heard(state: any, chats: { any }?, by: string?, posts: { any }, stand: any, name: string?)
	if not by or #state.waits == 0 then
		return
	end
	local shown: { [any]: boolean } = {}
	for _, post in posts do
		shown[post] = true
	end
	for index = #state.waits, 1, -1 do
		local one = state.waits[index]
		local over = if one.by == by and one.name == name then met(state, chats, one, stand) else nil
		if over and shown[over] then
			table.remove(state.waits, index)
		end
	end
end

local function cut(text: string, most: number): string
	local past = utf8.offset(text, most + 1)
	return if past and past <= #text then `{string.sub(text, 1, past - 1)}…` else text
end

-- The chats to wake now, `{ chat, text, posts }`: those whose waits are over
-- and whose agent has stopped, as one at work may yet see it by itself.
local function due(state: any, chats: { any }?, chat_of: any, stand: any): { any }
	local wakes: { any } = {}
	if #state.waits == 0 or not chats or #chats == 0 then
		return wakes
	end
	local busy: { [string]: boolean } = {}
	for _, one in state.pokes or {} do
		if one.chat then
			busy[one.chat] = true
		end
	end
	local by_chat: { [string]: any } = {}
	local left: { any } = {}
	for _, one in state.waits do
		local chat = chat_of(chats, one.by)
		local over = if chat then met(state, chats, one, stand) else nil
		if chat and not (over and not busy[chat.id] and chat.view and chat.view.status == "idle") then
			table.insert(left, one)
		elseif chat then
			local wake = by_chat[chat.id]
			if not wake then
				wake = { chat = chat.id, posts = {}, said = {} }
				by_chat[chat.id] = wake
				table.insert(wakes, wake)
			end
			-- Two of one chat may have waited for the same.
			local told = table.find(wake.posts, one.post) ~= nil
			if not told then
				table.insert(wake.posts, one.post)
			end
			-- The first in words, the others by their number: a wake is short.
			local first = #wake.said == 0
			if told then
				continue
			elseif over == true then
				table.insert(wake.said, `#{one.post} will not be: its chat is gone.`)
			elseif first then
				table.insert(wake.said, `#{over.n}, on #{one.post}, from {if over.user then "the user, in person" else cut(over.name or over.title or "another agent", 40)}: {cut(over.text, TOLD)}`)
			else
				table.insert(wake.said, `#{over.n}, on #{one.post}.`)
			end
		end
	end
	if #left ~= #state.waits then
		state.waits = left
	end
	for _, wake in wakes do
		local more = if #wake.said > 4 then ` And {#wake.said - 4} more.` else ""
		wake.text = `What you waited for in the Forum is there. {table.concat(wake.said, " ", 1, math.min(4, #wake.said))}{more} Read it whole with the Forum's read tool, and go on.`
	end
	return wakes
end

local all = { counts = counts, due = due, find = find, follows = follows, heard = heard, met = met, named = named, put = put, sorted = sorted, trimmed = trimmed, wait = wait }

return component {
	title = "Forum Threads",
	category = "Forum",
	icon = "message-square",
	description = "The functions that keep the Forum's threads, who follows them and who waits to be woken; it draws nothing.",
	when = "Inside the Forum plugin only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Keeps the threads", tone = "muted" } else all
	end,
}
