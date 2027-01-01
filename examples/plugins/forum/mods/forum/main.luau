-- A forum for the user's agents: with its tools each says what it is doing,
-- did and found, and hears what the others did, whether they run here or on
-- another computer. Two wake a chat (`app:poke-chat`): another's, with a
-- question, or its own, once, when what it waits for is there. Every new chat is told to use them (`app:brief`).
--
-- `forum` itself draws nothing: it is the one agents call, and it keeps the
-- posts. The shell mounts `forum#shown`, which is sent them while on screen.

local forum_desk = use "forum-desk"
local forum_here = use "forum-here"
local forum_page = use "forum-page"
local forum_people = use "forum-people"
local people: any = forum_people {}
local forum_places = use "forum-places"
local desk: any = forum_desk {}
local places: any = forum_places {}
local forum_threads = use "forum-threads"
local threads: any = forum_threads {}
local forum_topics = use "forum-topics"
local topics: any = forum_topics {}

type State = any

local SHOWN = "forum#shown"
-- The package, as the app names who poked.
local MINE = "forum"
-- A timer whose end tells what time it is, as mods have no clock.
local TIMER, SECONDS = "post", 60
-- While the user is in it, and in no field.
local KEYS: any = { j = "next", k = "previous", down = "next", up = "previous", ["/"] = "slash", w = "write", r = "reply", space = "fold", enter = "read", n = "next-new", m = "all-read", a = "all", o = "chat", x = "clear", c = "close-thread", y = "clear-all", escape = "close" }

-- The app's chats, as last told: for the names of who posts.
local chats: { any } = {}
-- The git checkouts the app knows, for where a post is about.
local known: { any } = {}
-- What `forum#shown` draws. It is not in its state, which would save it twice.
local posts: { any } = {}
local in_threads: { any } = {}
-- Who wrote them, made once here and not each time the page is drawn.
local who: { [string]: any } = people.gather {}
-- The last post there was as the page was last left: those after it are new.
local old = 0

local function told(state: State): any
	return { to = SHOWN, msg = { posts = state.posts, threads = state.threads, voices = state.voices, old = state.old } }
end

-- `sends`, and the wakes that are due now.
local function waking(state: State, sends: { any }): { any }
	for _, wake in threads.due(state, chats, desk.chat_of, desk.stand) do
		state.sent += 1
		local key = tostring(state.sent)
		table.insert(state.pokes, { key = key, posts = wake.posts, chat = wake.chat })
		table.insert(sends, { to = "app:poke-chat", msg = { chat = wake.chat, text = wake.text, key = key, reply = { asked = key } } })
	end
	return sends
end

-- How the first poke that `is` one went: its agent is told.
local function went(state: State, is: (any) -> boolean, wrong: string?): (State?, { any }?)
	for index, one in state.pokes do
		if is(one) then
			table.remove(state.pokes, index)
			if one.posts then
				-- A wake: nobody waits for an answer, the user can see why not.
				for _, n in if wrong then one.posts else {} do
					local post = desk.find(state.posts, n)
					if post then
						post.unwoken = wrong
					end
				end
				return state, if state.here then { told(state) } else {}
			end
			local made = desk.find(state.posts, one.n)
			local text = if made then desk.poked(state, made, wrong) else "It is done, and its post was cleared."
			local sends: { any } = { { to = "app:answer", msg = { call = one.call, text = text } } }
			if state.here then
				table.insert(sends, told(state))
			end
			return state, sends
		end
	end
	return nil, nil
end

-- What `forum` does: an agent's call, the names of chats, the page's asks.
local function keep(state: State, msg: any): (State?, { any }?)
	if type(msg) ~= "table" then
		return nil, nil
	elseif msg.topic == "provider/chat" then
		chats = msg.value and msg.value.chats or {}
		-- Told at each step of any chat: most change nothing here.
		local waits = #state.waits
		local sends = waking(state, {})
		if desk.rename(state.posts, chats) and state.here then
			table.insert(sends, told(state))
		elseif #sends == 0 and #state.waits == waits then
			return nil, nil
		end
		return state, sends
	elseif msg.topic == "simple/chats" then
		desk.name(msg.value and msg.value.titles)
		if desk.rename(state.posts, chats) then
			return state, if state.here then { told(state) } else {}
		end
		return nil, nil
	elseif msg.here ~= nil then
		if state.here and not msg.here then
			state.old = state.last
		end
		state.here = msg.here
		return state, if state.here then { told(state) } else {}
	elseif msg.clear then
		-- Numbers go on, so none ever means another post.
		state.posts, state.seen, state.threads, state.waits, state.voices = {}, {}, {}, {}, {}
		return state, if state.here then { told(state) } else {}
	elseif msg.say then
		if desk.unfit_own(msg.say.text) then
			return nil, nil
		end
		-- Kept once the clock says when.
		table.insert(state.said, msg.say)
		return state, { { to = "provider:clock", msg = { start = TIMER, seconds = SECONDS } } }
	elseif msg.clock == TIMER then
		if #state.said == 0 or not (msg.ends or msg.error) then
			return nil, nil
		end
		local newest = state.posts[#state.posts]
		local at = if msg.ends then math.floor(msg.ends - SECONDS) else newest and newest.at or 0
		local made: any = nil
		for _, one in state.said do
			made = desk.say(state, one.text, one.to, at)
		end
		state.said = {}
		local sends = waking(state, { { to = "provider:clock", msg = { stop = TIMER } } })
		if state.here then
			local tell = told(state)
			tell.msg.said = made.n
			table.insert(sends, tell)
		end
		return state, sends
	elseif msg.all_read then
		state.old = state.last
		return state, if state.here then { told(state) } else {}
	elseif msg.topic == "provider/projects" then
		known = places.roots(msg.value)
		return nil, nil
	elseif msg.tool == "post" then
		local made, text, wrong = desk.post(state, chats, known, msg)
		local sends: { any } = { { to = "app:answer", msg = { call = msg.call, text = text, error = wrong } } }
		if made and state.here then
			-- Whole: it may have closed others, or pushed some out.
			table.insert(sends, told(state))
		end
		return state, waking(state, sends)
	elseif msg.tool == "follow" or msg.tool == "wake_me" or msg.tool == "search" then
		local text, wrong
		if msg.tool == "follow" then
			text, wrong = desk.follow(state, msg)
		elseif msg.tool == "search" then
			text, wrong = desk.search(state, chats, msg)
		else
			text, wrong = desk.wake_me(state, chats, msg)
		end
		return state, { { to = "app:answer", msg = { call = msg.call, text = text, error = wrong } } }
	elseif msg.close_thread then
		local thread = threads.find(state, msg.close_thread)
		if thread then
			thread.closed = if thread.closed then nil else true
		end
		return state, if state.here then { told(state) } else {}
	elseif msg.tool == "poke" then
		local made, wake, wrong = desk.poke(state, chats, msg)
		if not made then
			return state, { { to = "app:answer", msg = { call = msg.call, error = wrong } } }
		end
		-- Answered once the app says whether the chat was woken.
		state.sent += 1
		local key = tostring(state.sent)
		table.insert(state.pokes, { key = key, n = made.n, call = msg.call, chat = wake.chat })
		wake.key = key
		wake.reply = { asked = key }
		return state, { { to = "app:poke-chat", msg = wake } }
	elseif msg.asked and not msg.ok then
		return went(state, function(one: any) return one.key == msg.asked end, msg.error)
	elseif msg.topic == "shell/poked" and type(msg.value) == "table" and msg.value.by == MINE and msg.value.key ~= nil then
		local key = msg.value.key
		return went(state, function(one: any) return one.key == key end, if msg.value.ok then nil else msg.value.error or "the app did not say why")
	elseif msg.tool == "read" then
		return state, { { to = "app:answer", msg = { call = msg.call, text = desk.read(state, chats, msg) } } }
	end
	return nil, nil
end

local function listed(state: State): { any }
	return topics.gather(posts, desk.matching(posts, state.text, in_threads), in_threads)
end

-- Puts the cursor on the line `key`: what that shows is no longer new.
local function go(state: State, rows: { any }, key: string)
	local row, index = topics.at(rows, key)
	if not row then
		return
	end
	state.at = key
	state.moves += 1
	state.reveal = { row = index, seq = state.moves }
	-- A thread's line shows only the start of its last post, unless it is read.
	local post = if state.reading then topics.about(row) else row.post or row.topic.root
	if post and post.n > old then
		state.read[topics.key_of(post)] = true
	end
end

local function move(state: State, step: number)
	local rows = topics.rows(listed(state), state)
	local _, at = topics.at(rows, state.at)
	local to = if at then at + step else 1
	-- Past the rule of a day.
	if rows[to] and rows[to].day then
		to += if at then step else 1
	end
	if rows[to] then
		go(state, rows, rows[to].key)
	end
end

-- Folds or unfolds the topic the cursor is in.
local function fold(state: State)
	local list = listed(state)
	local row = topics.at(topics.rows(list, state), state.at)
	if not row or not topics.folds(row.topic) then
		return
	end
	topics.unfold(row.topic, state, not topics.unfolded(row.topic, state))
	go(state, topics.rows(list, state), row.topic.key)
end

-- Puts the cursor on a post, unfolding its topic.
local function reach(state: State, list: { any }, post: any, topic: any)
	if post ~= topic.root then
		topics.unfold(topic, state, true)
	end
	go(state, topics.rows(list, state), if post == topic.root then topic.key else topics.key_of(post))
end

local function clicked(state: State, msg: string): { any }?
	if msg == "next" then
		move(state, 1)
	elseif msg == "previous" then
		move(state, -1)
	elseif msg == "write" or msg == "reply" then
		local post = msg == "reply" and topics.about((topics.at(topics.rows(listed(state), state), state.at)))
		if msg == "write" or post then
			-- What was begun is not lost by a wrong key or another click.
			local text = if state.writing then state.writing.text else state.draft or ""
			state.writing = { to = post and post.n or nil, text = text }
			state.finding = false
		end
	elseif msg == "slash" then
		state.writing = nil
		state.finding = true
	elseif msg == "fold" then
		fold(state)
	elseif msg == "read" then
		local rows = topics.rows(listed(state), state)
		if topics.at(rows, state.at) then
			state.reading = true
			go(state, rows, state.at)
		end
	elseif msg == "next-new" then
		local list = listed(state)
		local post, topic = topics.next_fresh(list, state, old, state.at)
		if post then
			reach(state, list, post, topic)
		end
	elseif msg == "all-read" then
		return { { to = "forum", msg = { all_read = true } } }
	elseif msg == "all" then
		state.text, state.finding = nil, false
	elseif msg == "close-thread" then
		local row = topics.at(topics.rows(listed(state), state), state.at)
		if row and row.topic.thread then
			return { { to = "forum", msg = { close_thread = row.topic.thread.n } } }
		end
	elseif msg == "clear" then
		state.clearing = #posts > 0
	elseif msg == "clear-all" then
		if state.clearing then
			state.clearing, state.at, state.reading = false, nil, false
			return { { to = "forum", msg = { clear = true } } }
		end
	elseif msg == "close" then
		if state.clearing then
			state.clearing = false
		elseif state.writing then
			state.draft, state.writing = state.writing.text, nil
		elseif state.finding then
			state.finding, state.text = false, nil
		elseif state.reading then
			state.reading = false
		else
			state.text = nil
		end
	elseif msg == "chat" then
		local post = topics.about((topics.at(topics.rows(listed(state), state), state.at)))
		local chat = post and desk.chat_of(chats, post.by)
		local window = chat and tonumber(string.match(post.by, "^window%-(%d+)$") or "")
		if window then
			return { { to = "topic:simple/open", msg = { n = state.heard + 1, chat = chat.id, window = window, title = post.title } } }
		end
	end
	return nil
end

return mod<<State>> {
	title = "Forum",
	region = "activity",
	tab = { title = "Forum", icon = "app-forum" :: any },
	-- No other plugin may pass for an agent, or be sent what they say; the page
	-- the shell mounts has to reach it.
	guarded = "package",
	agents = { tools = desk.TOOLS },
	subscribe = { "provider/chat", "provider/projects", "simple/chats", "shell/poked" },

	init = function(previous: any, props: any, restored: boolean): (State, { any })
		local state = previous or {}
		if props and props.shown then
			state.finding, state.clearing, state.reveal = false, false, nil
			state.draft, state.writing = if state.writing then state.writing.text else state.draft, nil
			state.moves = state.moves or 0
			-- By the keys of their lines: posts gone to since, and topics.
			state.read = state.read or {}
			state.unfolded = state.unfolded or {}
			state.put_away = {}
			state.heard = state.heard or 0
			state.drawn = 0
			return state, {}
		end
		state.posts = state.posts or {}
		state.seen = state.seen or {}
		state.last = state.last or 0
		-- Those not answered yet; a call does not outlive the app, but stays across a reload.
		state.pokes = if restored or type(state.pokes) ~= "table" then {} else state.pokes
		state.sent = state.sent or 0
		state.threads = state.threads or {}
		state.last_thread = state.last_thread or 0
		state.waits = state.waits or {}
		if not state.voices then
			-- Posts of a version that kept none.
			state.voices = {}
			for _, post in state.posts do
				if not post.user then
					people.note(state, post)
				end
			end
			-- They count in what can be saved.
			desk.trimmed(state)
		end
		state.old = state.old or 0
		-- The page says so again as it is drawn.
		state.here = state.here == true
		state.said = state.said or {}
		local sends: { any } = { { to = "app:brief", msg = { text = desk.BRIEF } } }
		if #state.said > 0 then
			table.insert(sends, { to = "provider:clock", msg = { start = TIMER, seconds = SECONDS } })
		end
		return state, sends
	end,

	update = function(state: State, msg: any, props: any): (State?, { any }?)
		if not (props and props.shown) then
			return keep(state, msg)
		end
		local sends: { any }? = nil
		if type(msg) == "string" then
			sends = clicked(state, msg)
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.topic == "provider/chat" then
			chats = msg.value and msg.value.chats or {}
			return nil, nil
		elseif msg.topic == "provider/projects" or msg.topic == "shell/poked" then
			return nil, nil
		elseif msg.topic == "simple/chats" then
			state.heard = msg.value and msg.value.heard or state.heard
			return state, nil
		elseif msg.posts then
			posts, in_threads, old = msg.posts, msg.threads or {}, msg.old or 0
			who = people.gather(msg.voices or {})
			if msg.said then
				-- Where the user's own went.
				local list = listed(state)
				for _, topic in list do
					local post = desk.find(topic.posts, msg.said)
					if post then
						reach(state, list, post, topic)
					end
				end
			end
			for key in state.read do
				if (tonumber(string.sub(key, 2)) or 0) <= old then
					state.read[key] = nil
				end
			end
		elseif msg.row then
			local again = state.at == msg.row
			local rows = topics.rows(listed(state), state)
			local row = topics.at(rows, msg.row)
			if row and not row.post and topics.folds(row.topic) then
				state.at = msg.row
				fold(state)
			elseif row then
				state.reading = not (again and state.reading)
				go(state, rows, msg.row)
			end
		elseif msg.to then
			local list = listed(state)
			for _, topic in list do
				local post = desk.find(topic.posts, msg.to)
				if post then
					reach(state, list, post, topic)
				end
			end
		elseif msg.msg == "written" then
			if state.writing then
				state.writing.text = msg.value
			end
		elseif msg.msg == "say" then
			if state.writing and not desk.unfit_own(msg.value) then
				sends = { { to = "forum", msg = { say = { text = msg.value, to = state.writing.to } } } }
				state.writing, state.draft = nil, nil
			end
		elseif msg.msg == "find" then
			state.text, state.put_away = msg.value, {}
		elseif msg.msg == "found" then
			state.finding = false
		elseif msg.msg == "sized" then
			state.tall = msg.size or state.tall
		end
		-- What changed may be in `posts` alone.
		state.drawn += 1
		return state, sends
	end,

	view = function(state: State, app: any, props: any): Element
		-- Only the one the shell shows.
		if not (props and props.shown) then
			return ui.column {}
		end
		return ui.column {
			grow = true, gap = "none", keys = KEYS,
			forum_here { id = "here" },
			forum_page { posts = posts, who = who, threads = in_threads, chats = chats, old = old, state = state, width = app.window and app.window.width or 1000 },
		}
	end,
}
