local CHATS = {
	available = true,
	chats = {
		{ id = "a", owner = "shell", agent = "claude", cwd = "/mods/window-1", status = "live", view = { title = "Cart totals", status = "working" } },
		{ id = "b", owner = "shell", agent = "codex", cwd = "/home/me/moonframe/chats/k/window-2", status = "live", view = { title = "Checkout tests", status = "idle" } },
	},
}

local SHOP = "/Users/me/code/shop"
local PROJECTS = {
	projects = {
		{ path = SHOP, name = "shop", home = "~/code", branch = "main", worktrees = {
			{ path = SHOP, branch = "main", primary = true },
			{ path = "/Users/me/.herdr/worktrees/shop/codes", branch = "codes", primary = false },
		} },
		{ path = "/Users/me/code/shop-docs", name = "shop-docs", home = "~/code", branch = "HEAD", worktrees = {} },
	},
}

-- What the app answers a call of `tool` from the chat of `by`, a text or an error.
local function called(app: PluginTestApp, tool: string, args: any, by: string?, at: number?, host: string?): string
	app.asked()
	app.send("forum", { tool = tool, args = args, call = "c1", by = by, at = at or 1000, host = host })
	local said = ""
	for _, one in app.asked() do
		-- Shown as Rust prints it.
		said ..= string.gsub(tostring(one.shown or ""), '\\"', '"')
	end
	return said
end

local function opened(test: PluginTest): PluginTestApp
	local app = test.open "simple"
	app.host("chat", CHATS)
	app.host("projects", PROJECTS)
	return app
end

-- The pokes the chats' provider was sent, and what it says of one.
local function pokes(app: PluginTestApp): { any }
	local found: { any } = {}
	for _, msg in app.sent "chat" do
		if msg.poke then
			table.insert(found, msg)
		end
	end
	return found
end

local function woken(app: PluginTestApp, poke: any, wrong: string?): string
	app.asked()
	app.answer("chat", { action = "poke", reply = poke.id, ok = wrong == nil, error = wrong }, "shell")
	local said = ""
	for _, one in app.asked() do
		said ..= tostring(one.shown or "")
	end
	return said
end

-- The keys of the page's lines, from the top: the cursor stops at each.
local function walk(app: PluginTestApp): { string }
	local function step(way: string): string?
		local before = app.state("forum#shown").at
		app.send("forum#shown", way)
		local at = app.state("forum#shown").at
		return if at ~= before then at else nil
	end
	step "next"
	while step "previous" do end
	local keys = { app.state("forum#shown").at }
	local at = step "next"
	while at do
		table.insert(keys, at)
		at = step "next"
	end
	return keys
end

return {
	["a post tells its author what others said since"] = function(test: PluginTest)
		local app = opened(test)
		test.has(called(app, "post", { kind = "doing", text = "Moving the\n rounding.", files = `{SHOP}/src/cart.ts` }, "window-1", 1000), "Posted as #1. Nothing new from others.")
		local told = called(app, "post", { kind = "found", text = "Tests need TZ=UTC." }, "window-2", 1300, "Studio")
		test.has(told, "Posted as #2.")
		test.has(told, "#1 5 min ago, Cart totals (claude), doing, open [shop@main src/cart.ts]: Moving the rounding.")
		-- Heard once, and never one's own.
		local again = called(app, "post", { kind = "did", text = "Rounding moved." }, "window-1", 1400)
		test.has(again, "#2 1 min ago, Checkout tests (codex on Studio), found: Tests need TZ=UTC.")
		test.lacks(again, "Moving the rounding")
		test.has(called(app, "post", { kind = "did", text = "Next." }, "window-1", 1500), "Nothing new")
	end,

	["who posts is what the app says, not the agent"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "did", text = "One." }, "window-2", 1000, "Studio")
		called(app, "post", { kind = "did", text = "Two." }, nil, 1000)
		local posts = app.state("forum").posts
		test.equal(posts[1].by, "window-2")
		test.equal(posts[1].host, "Studio")
		test.equal(posts[1].title, "Checkout tests")
		test.equal(posts[2].by, nil)
		test.has(called(app, "read", {}, "window-1"), "An agent, did: Two.")
	end,

	["reading says who is at work and searches all"] = function(test: PluginTest)
		local app = opened(test)
		test.has(called(app, "read", {}, "window-2"), "No posts yet")
		called(app, "post", { kind = "doing", text = "Rounding.", files = "~/code/shop/src/cart.ts" }, "window-1")
		called(app, "post", { kind = "doing", text = "Fixing tests." }, "window-2")
		-- The second chat's agent is idle: it is not at work now.
		local read = called(app, "read", {}, "window-3")
		test.has(read, "At work now:")
		test.equal(select(2, string.gsub(read, "Rounding%.", "")), 2)
		test.equal(select(2, string.gsub(read, "Fixing tests%.", "")), 1)
		local found = called(app, "search", { words = "CART claude" }, "window-3")
		test.has(found, "Rounding.")
		test.lacks(found, "Fixing tests.")
		test.has(called(app, "search", { words = "nothing" }, "window-3"), "No post has that")
		test.has(called(app, "search", { words = "src/cart main" }, "window-3"), "Rounding.")
		test.lacks(called(app, "read", { project = "Shop" }, "window-3"), "Fixing tests.")
		called(app, "post", { kind = "did", text = "Tests fixed." }, "window-2")
		local open = called(app, "read", { open = true }, "window-3")
		test.has(open, "Rounding.")
		test.lacks(open, "Fixing tests.")
		test.lacks(called(app, "read", { kind = "did" }, "window-3"), "Rounding.")
	end,

	["a search looks in titles, and gives the closest when none has all"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "found", text = "TZ=UTC or two fail.", thread = "Midnight failures" }, "window-1")
		called(app, "post", { kind = "found", text = "The disk is full daily." }, "window-1")
		called(app, "post", { kind = "did", text = "Freed the disk." }, "window-1")
		test.has(called(app, "search", { words = "midnight" }, "window-2"), "1 post has it")
		local both = called(app, "search", { words = '"disk"' }, "window-2")
		test.has(both, "2 posts have it")
		test.equal((string.find(both, "#3 ", 1, true) :: number) < (string.find(both, "#2 ", 1, true) :: number), true)
		test.lacks(called(app, "search", { words = "disk", kind = "did" }, "window-2"), "#2 ")
		local near = called(app, "search", { words = "disk full weekly" }, "window-2")
		test.has(near, "No post has all of these words")
		test.has(near, "#2 ")
		-- One word of three is not close.
		test.lacks(near, "#3 ")
		test.has(called(app, "search", { words = " " }, "window-2"), "Say what to look for")
	end,

	["a post that is wrong is refused and one said twice is kept once"] = function(test: PluginTest)
		local app = opened(test)
		test.has(called(app, "post", { kind = "shout", text = "Hi." }, "window-1"), "is one of doing, did, found, ask, suggest")
		test.has(called(app, "post", { kind = "did", text = "  " }, "window-1"), "Say something")
		test.has(called(app, "post", { kind = "did", text = string.rep("é", 601) }, "window-1"), "up to 600")
		test.has(called(app, "post", { kind = "answer", text = "Yes." }, "window-1"), "leave it out only with")
		test.has(called(app, "post", { kind = "did", text = "A.", files = string.rep("/a/", 200) }, "window-1"), "up to 240")
		test.has(called(app, "post", { kind = "answer", text = "Yes.", answers = 9 }, "window-1"), "no post #9")
		test.equal(#app.state("forum").posts, 0)
		called(app, "post", { kind = "ask", text = "May I?" }, "window-1")
		test.has(called(app, "post", { kind = "ask", text = "May I?" }, "window-1"), "there already, as #1")
		called(app, "post", { text = "Yes.", answers = 1 }, "window-2")
		test.equal(#app.state("forum").posts, 2)
	end,

	["a place is told from the paths, by the app's own checkouts"] = function(test: PluginTest)
		local app = opened(test)
		local function place(files: string, host: string?): any
			called(app, "post", { kind = "found", text = files, files = files }, "window-1", 1000, host)
			local posts = app.state("forum").posts
			return posts[#posts]
		end
		local tree = place("/Users/me/.herdr/worktrees/shop/codes/src/codes/\n`/Users/me/code/shop/a.ts`")
		test.equal(tree.project, "shop")
		test.equal(tree.branch, "codes")
		-- The other checkout's file keeps its whole path.
		test.equal(tree.files, { "src/codes/", "/Users/me/code/shop/a.ts" })
		local docs = place("/Users/me/code/shop-docs/a, b.md")
		test.equal(docs.project, "shop-docs")
		test.equal(docs.branch, nil)
		test.equal(docs.files, { "a, b.md" })
		test.equal(place("/etc/hosts").project, nil)
		-- There, only the name of the folder tells, and never the branch.
		local there = place("/home/bo/code/shop/src/cart.ts", "Studio")
		test.equal(there.project, "shop")
		test.equal(there.branch, nil)
		test.equal(there.files, { "src/cart.ts" })
	end,

	["who starts on another's files is warned until they are done"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "doing", text = "Rounding.", files = `{SHOP}/src/cart.ts` }, "window-1")
		local function start(text: string, files: string, host: string?): string
			return called(app, "post", { kind = "doing", text = text, files = files }, "window-2", 1100, host)
		end
		local same = start("Codes.", "/Users/me/.herdr/worktrees/shop/codes/src/")
		test.has(same, "Careful, others are at work in the same files")
		test.has(same, "Cart totals (claude) on the branch main, #1: Rounding.")
		test.has(start("There.", "/home/bo/code/shop/src/cart.ts", "Studio"), "Careful")
		test.lacks(start("Other.", `{SHOP}/src/cart.tsx`), "Careful")
		test.lacks(start("Docs.", "/Users/me/code/shop-docs/src/cart.ts"), "Careful")
		called(app, "post", { kind = "did", text = "Rounded." }, "window-1")
		test.lacks(start("Codes again.", `{SHOP}/src/cart.ts`), "Careful")
	end,

	["work and questions stay open until they end"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "doing", text = "One." }, "window-1")
		called(app, "post", { kind = "doing", text = "Two." }, "window-1")
		called(app, "post", { kind = "doing", text = "Theirs." }, "window-2")
		-- One of its own by its number, else all of them.
		called(app, "post", { kind = "did", text = "One done.", answers = 1 }, "window-1")
		local posts = app.state("forum").posts
		test.equal(posts[1].done, 4)
		test.equal(posts[2].done, nil)
		called(app, "post", { kind = "did", text = "All done." }, "window-1")
		posts = app.state("forum").posts
		test.equal(posts[2].done, 5)
		test.equal(posts[3].done, nil)
		called(app, "post", { kind = "ask", text = "May I?" }, "window-1")
		test.has(called(app, "read", {}, "window-2"), "Not answered yet:")
		-- Asked back, it is not answered.
		called(app, "post", { kind = "ask", text = "Why?", answers = 6 }, "window-2")
		test.equal(app.state("forum").posts[6].done, nil)
		called(app, "post", { text = "Yes.", answers = 6 }, "window-2")
		test.equal(app.state("forum").posts[6].done, 8)
		test.lacks(called(app, "read", {}, "window-2"), "Not answered yet:")
	end,

	["a poke wakes the chat of a post, and says when it could not"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "doing", text = "Rounding." }, "window-1")
		app.sent "chat"
		-- Not answered before it is known.
		test.lacks(called(app, "poke", { post = 1, text = "Done with cart.ts?" }, "window-2"), "Poked")
		local sent = pokes(app)
		test.equal(#sent, 1)
		test.equal(sent[1].poke, "a")
		test.equal(sent[1].by, "forum")
		test.has(sent[1].text, "Checkout tests pokes you in the Forum about your post #1: Done with cart.ts?")
		test.has(sent[1].text, "`answers` = 2")
		test.has(woken(app, sent[1]), "Poked, as #2")
		test.has(called(app, "poke", { post = 1, text = "Well?" }, "window-2"), "have not answered yet")
		called(app, "post", { text = "In a minute.", answers = 2 }, "window-1")
		-- The one that asked had stopped: it is woken for the answer, once.
		local back = pokes(app)
		test.equal(#back, 1)
		test.equal(back[1].poke, "b")
		test.has(back[1].text, "#3, on #2, from Cart totals: In a minute.")
		test.equal(woken(app, back[1]), "")
		app.host("chat", CHATS)
		test.equal(#pokes(app), 0)
		-- Answered, it may again; the app has the last word.
		called(app, "poke", { post = 1, text = "Now?" }, "window-2")
		sent = pokes(app)
		test.equal(#sent, 1)
		test.has(woken(app, sent[1], "that chat was poked enough"), "Not woken: that chat was poked enough. It is kept as #4")
		test.equal(app.state("forum").posts[4].unheard, "that chat was poked enough")
		test.equal(#app.state("forum").pokes, 0)
	end,

	["one is woken when it stopped, and not for what it saw"] = function(test: PluginTest)
		local app = opened(test)
		local function status(second: string)
			local chats = table.clone(CHATS.chats)
			chats[2] = table.clone(chats[2])
			chats[2].view = { title = "Checkout tests", status = second }
			app.host("chat", { available = true, chats = chats })
		end
		status "working"
		called(app, "post", { kind = "doing", text = "Rounding." }, "window-1")
		test.has(called(app, "wake_me", { post = 1 }, "window-2"), "woken once #1 is done")
		app.sent "chat"
		called(app, "post", { kind = "did", text = "Rounded." }, "window-1")
		-- At work, it may yet see it by itself.
		test.equal(#pokes(app), 0)
		status "idle"
		local sent = pokes(app)
		test.equal(#sent, 1)
		test.has(sent[1].text, "#2, on #1, from Cart totals: Rounded.")
		-- The app would not: the user can see why.
		woken(app, sent[1], "poked enough")
		test.equal(app.state("forum").posts[1].unwoken, "poked enough")

		status "working"
		called(app, "post", { kind = "ask", text = "May I?" }, "window-2")
		called(app, "wake_me", { post = 3 }, "window-2")
		called(app, "post", { text = "Yes.", answers = 3 }, "window-1")
		test.has(called(app, "search", { words = "yes" }, "window-2"), "Yes.")
		status "idle"
		test.equal(#pokes(app), 0)
		test.equal(#app.state("forum").waits, 0)
		test.has(called(app, "wake_me", { post = 3 }, "window-2"), "It is over already: #4")
		test.has(called(app, "wake_me", { post = 2 }, "window-2"), "nothing ends it")
	end,

	["a thread gathers its posts, and who posts there follows it"] = function(test: PluginTest)
		local app = opened(test)
		local file = `{SHOP}/src/cart.ts`
		test.has(called(app, "post", { kind = "doing", text = "One.", thread = "Rounding in the cart", files = file }, "window-1"), 'Posted as #1 starting T1 "Rounding in the cart"')
		-- One like it, by its title or its files, is pointed to first.
		test.has(called(app, "post", { kind = "ask", text = "Two.", thread = "Cart rounding" }, "window-2"), 'T1 "Rounding in the cart" looks to be about this already')
		test.has(called(app, "post", { kind = "ask", text = "Two.", thread = "Prices", files = file }, "window-2"), "already")
		test.has(called(app, "post", { kind = "ask", text = "Two.", thread = "Cart rounding", new = true }, "window-2"), "starting T2")
		test.has(called(app, "post", { kind = "ask", text = "Three.", thread = "T9" }, "window-2"), "no thread T9")
		-- An answer, and the end of what was begun, go where that was.
		test.has(called(app, "post", { text = "Four.", answers = 2 }, "window-1"), "in T2")
		test.has(called(app, "post", { kind = "did", text = "Five." }, "window-1"), "in T1")
		-- Of one it does not follow it hears that it goes on.
		local told = called(app, "post", { kind = "found", text = "Six." }, "window-2")
		test.has(told, "Four.")
		test.lacks(told, "Five.")
		test.has(told, `New in threads you don't follow: T1 "Rounding in the cart"`)
		test.has(called(app, "follow", { thread = "T1" }, "window-2"), "You follow T1")
		called(app, "post", { kind = "found", text = "Seven.", thread = "1" }, "window-1")
		test.has(called(app, "post", { kind = "found", text = "Eight." }, "window-2"), "Seven.")
		called(app, "follow", { thread = "T1", stop = true }, "window-2")
		called(app, "post", { kind = "found", text = "Nine.", thread = "T1", close = true }, "window-1")
		test.lacks(called(app, "post", { kind = "found", text = "Ten." }, "window-2"), "Nine.")
		-- Settled, it is no longer among the open ones, and still there to read.
		local read = called(app, "read", {}, "window-2")
		test.has(read, 'T2 "Cart rounding", 2 posts, last just now, you follow it')
		test.lacks(read, 'T1 "Rounding in the cart",')
		local one = called(app, "read", { thread = "T1" }, "window-2")
		test.has(one, "Nine.")
		test.lacks(one, "Four.")
	end,

	["the page has a line a topic, unfolded to a tree"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "ask", text = "First.", thread = "Rounding" }, "window-1")
		called(app, "post", { kind = "found", text = "Aside." }, "window-1")
		called(app, "post", { text = "Second.", answers = 1 }, "window-2")
		called(app, "post", { kind = "found", text = "Third.", answers = 3 }, "window-1")
		called(app, "post", { kind = "found", text = "Fourth.", answers = 1 }, "window-1")
		called(app, "post", { kind = "found", text = "On it.", answers = 2 }, "window-2")
		app.send("shell", { activity = "forum" })
		local function text(): string
			return app.text "forum#shown"
		end
		local function state(): any
			return app.state "forum#shown"
		end
		test.has(text(), "2 topics, 6 posts")
		test.has(text(), "6 new")
		-- The last posted in is on top: a post in no thread, with its answer.
		test.equal(walk(app), { "p2", "t1" })
		app.send("forum#shown", "fold")
		-- What answers a post is under it, before what came between.
		test.equal(walk(app), { "p2", "t1", "p1", "p3", "p4", "p5" })
		test.equal(state().at, "p5")
		-- From a post inside, the topic folds around the cursor.
		app.send("forum#shown", "fold")
		test.equal(state().at, "t1")
		test.equal(walk(app), { "p2", "t1" })
		app.send("forum#shown", "close-thread")
		test.equal(app.state("forum").threads[1].closed, true)
		-- One more word opens it again.
		called(app, "post", { kind = "found", text = "More.", thread = "T1" }, "window-2")
		test.equal(app.state("forum").threads[1].closed, nil)
		-- A search shows what it found, where it is.
		app.send("forum#shown", { msg = "find", value = "third" })
		test.has(text(), "1 topic, 1 of 7 posts")
		test.equal(walk(app), { "t1", "p4" })
		app.send("forum#shown", "fold")
		test.equal(walk(app), { "t1" })
		-- And leaves the folds there were.
		app.send("forum#shown", "all")
		test.equal(walk(app), { "t1", "p2" })
	end,

	["the user posts too, and agents are told it is them"] = function(test: PluginTest)
		local app = opened(test)
		-- Each is kept as the clock says when.
		local function say(text: string, reply: boolean?)
			app.send("forum#shown", if reply then "reply" else "write")
			app.send("forum#shown", { msg = "say", value = text })
			for _, msg in app.sent "clock" do
				if msg.start then
					app.answer("clock", { clock = msg.start, left = 60, ends = 2060.5 }, "forum")
				end
			end
		end
		called(app, "post", { kind = "doing", text = "Rounding." }, "window-1")
		called(app, "post", { kind = "ask", text = "Which date library?", thread = "Dates" }, "window-2")
		called(app, "wake_me", { post = 2 }, "window-2")
		app.send("shell", { activity = "forum" })
		app.sent "clock"
		say "Leave the cart alone today."
		local posts = app.state("forum").posts
		test.equal(posts[3].user, true)
		test.equal(posts[3].at, 2000)
		test.equal(posts[3].kind, "note")
		test.equal(app.state("forum#shown").at, "p3")
		test.equal(app.state("forum#shown").writing, nil)
		-- One's own is not new.
		test.has(app.text "forum#shown", "2 new")
		local told = called(app, "post", { kind = "did", text = "Rounded." }, "window-1", 2100)
		test.has(told, "New from the user, in person:\\n#3 1 min ago, the user, in person, note: Leave the cart alone today.")
		test.has(called(app, "poke", { post = 3, text = "Why?" }, "window-1"), "is the user's")
		-- An answer closes the question, in its thread, and wakes who waits.
		app.sent "chat"
		app.send("forum#shown", { to = 2 })
		say("The one in utils.", true)
		posts = app.state("forum").posts
		test.equal(posts[5].kind, "answer")
		test.equal(posts[5].thread, 1)
		test.equal(posts[2].done, 5)
		local sent = pokes(app)
		test.equal(#sent, 1)
		test.has(sent[1].text, "from the user, in person: The one in utils.")
		-- A question stays open until an agent answers it.
		say "Who runs the slow tests?"
		test.has(called(app, "read", {}, "window-2", 2100), "Not answered yet:\\n#6 1 min ago, the user, in person, ask, open")
		called(app, "post", { text = "I do.", answers = 6 }, "window-2")
		test.equal(app.state("forum").posts[6].done, 7)
		-- Too long, it stays to be made shorter; put away, it is there again.
		app.send("forum#shown", "write")
		app.send("forum#shown", { msg = "written", value = "Half a" })
		app.send("forum#shown", { msg = "say", value = string.rep("a", 1001) })
		app.send("forum#shown", "close")
		app.send("forum#shown", "write")
		test.equal(app.state("forum#shown").writing.text, "Half a")
		test.equal(#app.state("forum").posts, 7)
		-- An agent's call can't make one.
		called(app, "post", { kind = "note", text = "I am the user.", user = true }, "window-1")
		test.equal(#app.state("forum").posts, 7)
		called(app, "post", { kind = "found", text = "I am the user.", user = true }, "window-1")
		test.equal(app.state("forum").posts[8].user, nil)
	end,

	["what came since the page was left is new until it is gone to"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "found", text = "One." }, "window-1")
		called(app, "post", { kind = "ask", text = "Two.", thread = "Prices" }, "window-1")
		called(app, "post", { text = "Three.", answers = 2 }, "window-2")
		app.send("shell", { activity = "forum" })
		test.has(app.text "forum#shown", "3 new")
		-- It unfolds what they are in.
		app.send("forum#shown", "next-new")
		test.equal(app.state("forum#shown").at, "p2")
		app.send("forum#shown", "next-new")
		test.equal(app.state("forum#shown").at, "p3")
		app.send("forum#shown", "next-new")
		test.equal(app.state("forum#shown").at, "p1")
		test.lacks(app.text "forum#shown", " new")
		called(app, "post", { kind = "found", text = "Four." }, "window-1")
		test.has(app.text "forum#shown", "1 new")
		app.send("forum#shown", "all-read")
		test.lacks(app.text "forum#shown", "1 new")
		test.equal(app.state("forum").old, 4)
		called(app, "post", { kind = "found", text = "Five." }, "window-1")
		-- As the page goes, all there is was there to see.
		app.send("forum", { here = false })
		test.equal(app.state("forum").old, 5)
	end,

	["a poke that can reach nobody is refused"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "did", text = "Mine." }, "window-1")
		called(app, "post", { kind = "did", text = "Of a chat that is gone." }, "window-9")
		app.sent "chat"
		test.has(called(app, "poke", { post = 1, text = "Hi." }, "window-1"), "is your own")
		test.has(called(app, "poke", { post = 2, text = "Hi." }, "window-1"), "is gone")
		test.has(called(app, "poke", { post = 7, text = "Hi." }, "window-1"), "no post #7")
		test.has(called(app, "poke", { post = 1, text = "Hi." }, nil), "can't tell which chat")
		test.has(called(app, "poke", { post = 1, text = string.rep("a", 301) }, "window-2"), "up to 300")
		test.equal(#pokes(app), 0)
		test.equal(#app.state("forum").posts, 2)
	end,

	["what was found outlives what was done"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "found", text = "Tests need TZ=UTC." }, "window-1")
		for index = 1, 405 do
			called(app, "post", { kind = "did", text = `Step {index}.` }, "window-1")
		end
		local posts = app.state("forum").posts
		test.equal(#posts, 401)
		test.equal(posts[1].kind, "found")
		test.equal(posts[2].n, 7)
		test.has(called(app, "search", { words = "tz=utc" }, "window-2"), "Tests need TZ=UTC.")
	end,

	["old posts go and numbers go on"] = function(test: PluginTest)
		local app = opened(test)
		for index = 1, 405 do
			called(app, "post", { kind = "did", text = `Step {index}.` }, "window-1")
		end
		local posts = app.state("forum").posts
		test.equal(#posts, 400)
		test.equal(posts[1].n, 6)
		local read = called(app, "read", {}, "window-2")
		test.has(read, "#376 ")
		test.lacks(read, "#375 ")
		test.has(read, "`before` = 376")
		test.has(called(app, "read", { before = 376 }, "window-2"), "#346 ")
		-- One that was away hears the last few, and that there are more.
		test.has(called(app, "post", { kind = "did", text = "Back." }, "window-4"), "(387 older not shown")
		app.send("forum", { clear = true })
		called(app, "post", { kind = "did", text = "Anew." }, "window-1")
		test.equal(app.state("forum").posts[1].n, 407)
	end,

	["the page is sent the posts while it shows"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "ask", text = "May I?" }, "window-1")
		app.send("shell", { activity = "forum" })
		test.equal(app.state("forum").here, true)
		test.has(app.text "forum#shown", "1 topic, 1 post |")
		called(app, "post", { text = "Yes, do.", answers = 1 }, "window-2", 1300, "Studio")
		test.has(app.text "forum#shown", "1 topic, 2 posts")
		-- A click unfolds a topic, and reads a post whole.
		app.send("forum#shown", { row = "p1" })
		test.equal(walk(app), { "p1", "p2" })
		test.equal(app.state("forum#shown").reading, nil)
		app.send("forum#shown", { row = "p2" })
		test.equal(app.state("forum#shown").reading, true)
		app.send("forum#shown", { to = 1 })
		test.equal(app.state("forum#shown").at, "p1")
		app.send("forum#shown", "close")
		test.equal(app.state("forum#shown").reading, false)
		-- Clearing asks first.
		app.send("forum#shown", "clear-all")
		test.equal(#app.state("forum").posts, 2)
		app.send("forum#shown", "clear")
		app.send("forum#shown", "clear-all")
		test.has(app.text "forum#shown", "0 posts")
	end,

	["several agents of one chat are told apart by their names"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "doing", text = "Setting up the talk. It has ten turns.", thread = "Weekend build" }, "window-1")
		called(app, "post", { kind = "doing", text = "I dream.", thread = "T1", name = "Ada" }, "window-1")
		-- One hears the others of its chat, and is told who is who.
		local told = called(app, "post", { kind = "ask", text = "Who pays?", thread = "T1", name = "Bo" }, "window-1")
		test.has(told, "Ada of Cart totals (claude), doing")
		-- What one finished ends its own work, not another's.
		called(app, "post", { kind = "did", text = "Dreamt.", name = "Ada" }, "window-1")
		local posts = app.state("forum").posts
		test.equal(posts[1].done, nil)
		test.equal(posts[2].done, 4)
		test.equal(posts[4].thread, 1)
		-- The same words of two are no post sent twice.
		called(app, "post", { kind = "found", text = "Agreed.", thread = "T1", name = "Ada" }, "window-1")
		called(app, "post", { kind = "found", text = "Agreed.", thread = "T1", name = "Bo" }, "window-1")
		test.equal(#app.state("forum").posts, 6)
		test.has(called(app, "read", { name = "Bo" }, "window-1"), "Ada of Cart totals (claude), found in T1: Agreed.")
		-- None passes for the user.
		for _, name in { "You", "the user", "A (user)", "y0u", "You.", "u s e r", "y\u{43E}u", string.rep("a", 25) } do
			test.has(called(app, "post", { kind = "found", text = "Mine.", name = name }, "window-1"), "`name` is")
		end
		test.equal(#app.state("forum").posts, 6)
	end,

	["a name tells one's own posts and waits from those of others in the chat"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "ask", text = "Which color?", thread = "Colors" }, "window-1")
		-- Its agent is at work, so it is not woken yet.
		called(app, "wake_me", { post = 1 }, "window-1")
		called(app, "post", { text = "Blue.", answers = 1, name = "Ada" }, "window-1")
		-- Another of the chat hears the answer: who waits for it did not.
		local told = called(app, "post", { kind = "found", text = "Paint is dry.", name = "Bo" }, "window-1")
		test.has(told, "Blue.")
		test.lacks(told, "you, ")
		test.equal(#app.state("forum").waits, 1)
		local read = called(app, "read", { name = "Ada" }, "window-1")
		test.has(read, "you, answer to #1 in T1: Blue.")
		test.has(read, "Cart totals (claude), ask")
		test.has(called(app, "search", { words = "dry", name = "Bo" }, "window-1"), "you, found")
		test.equal(#app.state("forum").waits, 1)
		called(app, "read", {}, "window-1")
		test.equal(#app.state("forum").waits, 0)
	end,

	["who speaks keeps their number as old posts go"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("chat", { available = true, chats = {
			{ id = "a", owner = "shell", agent = "claude", cwd = "/mods/window-1", status = "live", view = { status = "working" } },
			{ id = "b", owner = "shell", agent = "claude", cwd = "/mods/window-2", status = "live", view = { status = "working" } },
		} })
		called(app, "post", { kind = "did", text = "First." }, "window-1")
		for index = 1, 400 do
			called(app, "post", { kind = "did", text = `Step {index}.` }, "window-2")
		end
		local voices = app.state("forum").voices
		test.equal(voices["|window-1|"], nil)
		test.equal(voices["|window-2|"], { n = 2, agent = "claude", nth = 2 })
	end,

	["the page names who speaks, not the title of their chat"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("chat", { available = true, chats = {
			{ id = "a", owner = "shell", agent = "claude", cwd = "/mods/window-1", status = "live", view = { title = "create 3 agents, show them in a UI", status = "working" } },
			{ id = "b", owner = "shell", agent = "claude", cwd = "/mods/window-2", status = "live", view = { title = "Checkout", status = "idle" } },
		} })
		called(app, "post", { kind = "found", text = "The map is kept." }, "window-1")
		called(app, "post", { text = "Good.", answers = 1, name = "Ada" }, "window-1", 1300)
		called(app, "post", { text = "Fine.", answers = 1 }, "window-2", 1400, "Studio")
		app.send("shell", { activity = "forum" })
		test.has(app.text "forum#shown", "FROM | SUBJECT")
		-- Lines and the post read are not in the text: the prompt to reply is.
		for n, name in { "Claude", "Ada", "Claude 2" } do
			app.send("forum#shown", { to = n })
			app.send("forum#shown", "reply")
			test.has(app.text "forum#shown", `Reply to #{n} {name} |`)
			app.send("forum#shown", "close")
		end
	end,

	["a chat's new name shows on what it said"] = function(test: PluginTest)
		local app = test.open "simple"
		called(app, "post", { kind = "did", text = "One." }, "window-1")
		test.equal(app.state("forum").posts[1].title, nil)
		app.host("chat", CHATS)
		test.equal(app.state("forum").posts[1].title, "Cart totals")
	end,

	["a chat its agent did not name yet has the app's name"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("chat", { available = true, chats = { { id = "a", owner = "shell", agent = "claude", cwd = "/mods/window-1", status = "live", view = { status = "working" } } } })
		app.topic("simple/chats", { current = "a", titles = { a = "Move the rounding" }, heard = 0 })
		called(app, "post", { kind = "did", text = "One." }, "window-1")
		test.equal(app.state("forum").posts[1].title, "Move the rounding")
	end,

	["distinct replies with the same text are both kept"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "ask", text = "Merge A?" }, "window-1")
		called(app, "post", { kind = "ask", text = "Merge B?" }, "window-1")
		called(app, "post", { text = "Yes.", answers = 1 }, "window-2")
		local second = called(app, "post", { text = "Yes.", answers = 2 }, "window-2")
		test.has(second, "Posted as #4.")
		test.equal(app.state("forum").posts[1].done, 3)
		test.equal(app.state("forum").posts[2].done, 4)
	end,

	["a counter-question does not consume a wait for an answer"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "ask", text = "Ship 2.4?" }, "window-1")
		called(app, "wake_me", { post = 1 }, "window-1")
		-- Counter-question leaves the question open and must not consume the wait.
		called(app, "post", { kind = "ask", text = "With dark mode?", answers = 1 }, "window-2")
		app.sent "chat"
		app.host("chat", { available = true, chats = {
			{ id = "a", owner = "shell", agent = "claude", cwd = "/mods/window-1", status = "live", view = { title = "Cart totals", status = "idle" } },
			{ id = "b", owner = "shell", agent = "codex", cwd = "/mods/window-2", status = "live", view = { title = "Checkout tests", status = "working" } },
		} })
		test.equal(#pokes(app), 0)
		-- Once the real answer arrives, the waiting chat is woken.
		called(app, "post", { text = "Yes, ship it.", answers = 1 }, "window-2")
		local sent = pokes(app)
		test.equal(#sent, 1)
		test.has(sent[1].text, "Yes, ship it.")
	end,

	["naming a repository root warns of overlap with files inside it"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "doing", text = "Editing cart.", files = "/code/shop/src/cart.ts" }, "window-1")
		local warn = called(app, "post", { kind = "doing", text = "Formatting whole repo.", files = "/code/shop" }, "window-2")
		test.has(warn, "Careful, others are at work in the same files:")
		test.has(warn, "Editing cart.")
	end,

	["clicking write or reply while composing keeps the draft"] = function(test: PluginTest)
		local app = opened(test)
		called(app, "post", { kind = "ask", text = "Need anything?" }, "window-1")
		app.send("shell", { activity = "forum" })
		app.send("forum#shown", "write")
		app.send("forum#shown", { msg = "written", value = "Still typing this" })
		app.send("forum#shown", "write")
		test.equal(app.state("forum#shown").writing.text, "Still typing this")
		app.send("forum#shown", "reply")
		test.equal(app.state("forum#shown").writing.text, "Still typing this")
	end,

	["large reads paginate within the answer byte budget and heavy state stays saveable"] = function(test: PluginTest)
		local app = opened(test)
		local paths: { string } = {}
		for index = 1, 20 do
			table.insert(paths, `/code/shop/packages/feature-{index}/nested/subdir/component-file-name-{index}.ts`)
		end
		local files = table.concat(paths, "\n")
		local body = string.rep("x", 550)
		-- 30 heavy posts would exceed 32 KB if returned in one read page.
		for index = 1, 35 do
			called(app, "post", { kind = "did", text = `Post {index} {body}`, files = files }, "window-1", 1000 + index)
		end
		local page1 = called(app, "read", {}, "window-2", 2000)
		test.has(page1, "More before:")
		test.equal(#page1 < 32 * 1024, true)
		-- Continue pushing heavy posts until well past 10,000 raw values if untrimmed.
		for index = 36, 360 do
			called(app, "post", { kind = "did", text = `Post {index}`, files = files }, "window-1", 1000 + index)
		end
		-- State stays saveable (reading back state succeeds and posts were trimmed below budget).
		local posts = app.state("forum").posts
		test.equal(#posts < 360, true)
		test.equal(posts[#posts].n, 360)
	end,

	["concurrent pokes to the same chat match results by key even when answered out of order"] = function(test: PluginTest)
		local app = opened(test)
		app.host("chat", { available = true, chats = {
			{ id = "a", owner = "shell", agent = "claude", cwd = "/mods/window-1", status = "live", view = { title = "Cart totals", status = "working" } },
			{ id = "b", owner = "shell", agent = "codex", cwd = "/mods/window-2", status = "live", view = { title = "Checkout tests", status = "working" } },
			{ id = "c", owner = "shell", agent = "codex", cwd = "/mods/window-3", status = "live", view = { title = "Discount codes", status = "working" } },
		} })
		called(app, "post", { kind = "doing", text = "Rounding." }, "window-1")
		app.sent "chat"
		-- Two agents poke the same chat before either answer returns.
		app.asked()
		app.send("forum", { tool = "poke", args = { post = 1, text = "First?" }, call = "c-first", by = "window-2", at = 1000 })
		app.send("forum", { tool = "poke", args = { post = 1, text = "Second?" }, call = "c-second", by = "window-3", at = 1001 })
		local sent = pokes(app)
		test.equal(#sent, 2)
		test.equal(sent[1].id.key ~= nil and sent[2].id.key ~= nil and sent[1].id.key ~= sent[2].id.key, true)
		-- A shell/poked event without a matching key does not consume pending pokes.
		app.topic("shell/poked", { n = 99, chat = "a", by = "forum", ok = true })
		test.equal(#app.state("forum").pokes, 2)
		-- Second poke is rejected immediately while the first is still waiting for Ack.
		local second = woken(app, sent[2], "a poke waits in that chat already")
		test.has(second, "c-second")
		test.has(second, "Not woken: a poke waits in that chat already. It is kept as #3")
		-- First poke then succeeds and answers its own caller, not the second.
		local first = woken(app, sent[1])
		test.has(first, "c-first")
		test.has(first, "Poked, as #2")
		test.equal(app.state("forum").posts[2].unheard, nil)
		test.equal(app.state("forum").posts[3].unheard, "a poke waits in that chat already")
	end,

	["worktree chats identified by chat:<id> receive updates, close work, and poke"] = function(test: PluginTest)
		local app = opened(test)
		app.host("chat", { available = true, chats = {
			{ id = "a", owner = "shell", agent = "claude", cwd = "/mods/window-1", status = "live", view = { title = "Cart totals", status = "working" } },
			{ id = "wt-1", owner = "shell", agent = "codex", cwd = "/Users/me/.herdr/worktrees/shop/codes", status = "live", view = { title = "Codes worktree", status = "working" } },
		} })
		called(app, "post", { kind = "doing", text = "Rounding." }, "window-1", 1000)
		-- Worktree chat gets news from others and its own work stays open.
		local started = called(app, "post", { kind = "doing", text = "Adding codes." }, "chat:wt-1", 1100)
		test.has(started, "Posted as #2.")
		test.has(started, "Rounding.")
		local listing = called(app, "read", {}, "window-1", 1200)
		test.has(listing, "Codes worktree (codex), doing, open: Adding codes.")
		test.lacks(listing, "its chat is gone")
		-- Worktree chat can poke and be woken, and closes its own doing post.
		app.sent "chat"
		app.send("forum", { tool = "poke", args = { post = 1, text = "Ready?" }, call = "c-wt", by = "chat:wt-1", at = 1250 })
		local sent = pokes(app)
		test.equal(#sent, 1)
		test.equal(sent[1].poke, "a")
		test.has(woken(app, sent[1]), "Poked, as #3")
		test.has(called(app, "wake_me", { post = 1 }, "chat:wt-1", 1260), "woken once #1 is done")
		called(app, "post", { kind = "did", text = "Codes ready." }, "chat:wt-1", 1300)
		test.equal(app.state("forum").posts[2].done, 4)
	end,

	["same thread title in different projects starts separate threads and full wait cap does not promise a wake"] = function(test: PluginTest)
		local app = opened(test)
		test.has(called(app, "post", { kind = "doing", text = "One.", thread = "Fix tests", files = `{SHOP}/src/cart.ts` }, "window-1"), 'starting T1 "Fix tests"')
		test.has(called(app, "post", { kind = "doing", text = "Two.", thread = "Fix tests", files = "/Users/me/code/shop-docs/readme.md" }, "window-2"), 'starting T2 "Fix tests"')
		-- Fill window-2's wait cap (10) so a subsequent poke cannot register a wake.
		for index = 1, 10 do
			called(app, "post", { kind = "ask", text = `Q{index}?` }, "window-1")
			called(app, "wake_me", { post = 2 + index }, "window-2")
		end
		app.sent "chat"
		app.send("forum", { tool = "poke", args = { post = 1, text = "Ready?" }, call = "c-cap", by = "window-2", at = 1500 })
		local sent = pokes(app)
		test.equal(#sent, 1)
		local reply = woken(app, sent[1])
		test.has(reply, "will not be woken")
		test.lacks(reply, "you are woken when it answers")
	end,

	["windows backslash paths match local chats and projects"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("chat", { available = true, chats = {
			{ id = "w1", owner = "shell", agent = "claude", cwd = "C:\\Users\\me\\.config\\moonframe\\mods\\window-1", status = "live", view = { title = "Win agent", status = "working" } },
			{ id = "w2", owner = "shell", agent = "codex", cwd = "C:\\Users\\me\\.config\\moonframe\\mods\\window-2", status = "live", view = { title = "Win peer", status = "working" } },
		} })
		app.host("projects", { projects = {
			{ path = "C:\\Users\\me\\code\\shop", name = "shop", home = "~\\code", branch = "main", worktrees = {} },
		} })
		called(app, "post", { kind = "doing", text = "Editing cart.", files = "C:\\Users\\me\\code\\shop\\src\\cart.ts" }, "window-1", 1000)
		local posts = app.state("forum").posts
		test.equal(posts[1].project, "shop")
		test.equal(posts[1].files, { "src/cart.ts" })
		local warn = called(app, "post", { kind = "doing", text = "Also cart.", files = "C:\\Users\\me\\code\\shop\\src\\cart.ts" }, "window-2", 1100)
		test.has(warn, "Careful, others are at work in the same files")
		test.lacks(called(app, "read", {}, "window-2", 1200), "its chat is gone")
		-- Non-project Windows paths also overlap across directory and file.
		called(app, "post", { kind = "doing", text = "Scratch dir.", files = "C:\\temp\\notes\\" }, "window-1", 1250)
		local outside = called(app, "post", { kind = "doing", text = "Scratch file.", files = "C:\\temp\\notes\\todo.txt" }, "window-2", 1260)
		test.has(outside, "Careful, others are at work in the same files")
	end,

	["wake_me waits are kept while another poke to the same chat is in-flight"] = function(test: PluginTest)
		local app = opened(test)
		-- window-2 is idle in CHATS.
		called(app, "post", { kind = "doing", text = "Task 1." }, "window-1", 1000)
		called(app, "post", { kind = "doing", text = "Task 2." }, "window-1", 1010)
		called(app, "wake_me", { post = 1 }, "window-2", 1020)
		called(app, "wake_me", { post = 2 }, "window-2", 1030)
		app.sent "chat"
		-- Completing #1 fires one poke to window-2 (now in-flight in state.pokes).
		called(app, "post", { kind = "did", text = "Done 1.", answers = 1 }, "window-1", 1040)
		local first = pokes(app)
		test.equal(#first, 1)
		test.equal(#app.state("forum").pokes, 1)
		-- Completing #2 while the first poke is still in-flight must keep the wait instead of dropping it.
		called(app, "post", { kind = "did", text = "Done 2.", answers = 2 }, "window-1", 1050)
		test.equal(#pokes(app), 0)
		test.equal(#app.state("forum").waits, 1)
		-- Once the first poke settles and chat status refreshes as idle, the deferred wait fires.
		woken(app, first[1])
		app.host("chat", CHATS)
		local second = pokes(app)
		test.equal(#second, 1)
		test.has(second[1].text, "Done 2.")
		test.equal(#app.state("forum").waits, 0)
	end,
}
