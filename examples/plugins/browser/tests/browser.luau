-- Simple with the chat `window` shown, and `ask` as its agent does.
local function open(test: PluginTest)
	local app = test.open "simple"
	local function show(window: string?)
		app.topic("simple/chats", { current = window and `chat-{window}`, window = window, titles = {}, heard = 0 })
	end
	show "window-1"
	local calls = 0
	local function ask(tool: string, args: any?, by: string?): string
		calls += 1
		app.send("browser", { tool = tool, args = args or {}, call = `c{calls}`, by = by or "window-1" })
		return `c{calls}`
	end
	-- All that was asked of the app since the last look, as text.
	local function asked(): string
		local out = {}
		for _, one in app.asked() do
			table.insert(out, one.shown or one.to)
		end
		return table.concat(out, "\n")
	end
	local function loads(loading: boolean, url: string?)
		app.send("browser", { navigated = "window-1", loading = loading, url = url or "http://localhost:3000/", title = "Crumb" })
	end
	asked()
	return app, ask, asked, loads, show
end

local function step(app: any, window: string, index: number): any
	return app.state("browser").pages[window].steps[index]
end

return {
	["an agent opens a page and hears when it loaded"] = function(test: PluginTest)
		local app, ask, asked, loads = open(test)
		ask "read"
		test.has(asked(), "No page is open")
		ask("open", { url = "not an address" })
		test.has(asked(), "not a web address")
		ask("open", { url = "file:///etc/passwd" })
		test.has(asked(), "not a web address")
		ask("open", { url = "localhost:3000" })
		test.equal(app.state("browser").pages["window-1"].url, "http://localhost:3000")
		test.equal(step(app, "window-1", 1).busy, true)
		test.lacks(asked(), "has loaded")
		loads(true)
		loads(false)
		test.has(asked(), "has loaded")
		test.equal(step(app, "window-1", 1).busy, nil)
	end,

	["a click is named as the page names it, and keeps a picture"] = function(test: PluginTest)
		local app, ask, asked, loads = open(test)
		ask("open", { url = "localhost:3000" })
		loads(true)
		loads(false)
		local read = ask "read"
		app.send("browser", { did = read, window = "window-1", read = true, text = 'Elements:\n[s1e2] button "Sign up"' })
		test.has(asked(), "Sign up")
		local click = ask("click", { element = "s1e2" })
		local did = step(app, "window-1", 2)
		test.equal(did.label, "Clicked Sign up")
		app.send("browser", { did = click, window = "window-1", step = did.n, at = { x = 10, y = 20, width = 40, height = 20 } })
		test.equal(app.state("browser").pages["window-1"].at, { x = 30, y = 30 })
		app.send("browser", { shot = did.n, window = "window-1", picture = "/p.png" })
		test.equal(step(app, "window-1", 2).picture, "/p.png")
		-- The agent hears once it is seen whether that loads a page.
		app.send("browser", { did = click, window = "window-1", step = did.n, leaves = true, at = { x = 10, y = 20, width = 40, height = 20 } })
		asked()
		loads(true, "http://localhost:3000/done")
		test.lacks(asked(), "has loaded")
		loads(false, "http://localhost:3000/done")
		test.has(asked(), "has loaded")
		app.send("browser", { did = click, window = "window-1", step = did.n, leaves = true })
		app.answer("clock", { clock = `browser-{click}`, done = true }, "browser")
		test.has(asked(), "Done.")
		-- One the page refused says so to the agent.
		asked()
		local other = ask("click", { element = "s9e9" })
		app.send("browser", { did = other, window = "window-1", step = step(app, "window-1", 3).n, error = "it is gone" })
		test.equal(step(app, "window-1", 3).failed, true)
		test.has(asked(), "it is gone")
	end,

	["an agent that is no chat's gets no page"] = function(test: PluginTest)
		local app, ask, asked = open(test)
		ask("open", { url = "localhost:3000" })
		asked()
		for _, by in { "", "window-0", false } do
			app.send("browser", { tool = "read", args = {}, call = "x", by = by or nil })
			local said = asked()
			test.has(said, "Only the agent of a chat")
			test.lacks(said, "PageRequest")
		end
	end,

	["a paused agent does nothing until it may go on"] = function(test: PluginTest)
		local app, ask, asked, _, show = open(test)
		ask("open", { url = "localhost:3000" })
		asked()
		-- Simple has no chat here, and says so as the page opens.
		show "window-1"
		app.send("browser", { paused = true })
		-- The call that waited hears it too.
		test.has(asked(), "paused you")
		ask("open", { url = "example.com" })
		ask "read"
		test.has(asked(), "paused you")
		test.equal(app.state("browser").pages["window-1"].url, "http://localhost:3000")
		app.send("browser", { paused = false })
		asked()
		ask "read"
		test.lacks(asked(), "paused you")
	end,

	["each chat has a page of its own, first opened as it shows"] = function(test: PluginTest)
		local app, ask, asked, _, show = open(test)
		ask("open", { url = "example.com" }, "window-2")
		test.has(asked(), "another chat open")
		show "window-2"
		ask("open", { url = "example.com" }, "window-2")
		show "window-1"
		test.equal(app.state("browser").pages["window-1"], nil)
		-- Behind, it is still the agent's to use.
		asked()
		ask("read", nil, "window-2")
		test.lacks(asked(), "No page is open")
	end,

	["a recreated page starts at the latest address without navigating a live one"] = function(test: PluginTest)
		local app, ask, _, loads, show = open(test)
		ask("open", { url = "example.com" })
		loads(true)
		loads(false, "https://example.com/later")
		local page = app.state("browser").pages["window-1"]
		test.equal(page.url, "https://example.com")
		test.equal(page.page.resume_url, "https://example.com/later")
		show "window-2"
		app.send("browser", { opens = "https://next.test", window = "window-1", error = "the page is not open" })
		page = app.state("browser").pages["window-1"]
		test.equal(page.url, "https://next.test")
		test.equal(page.page, nil)
	end,

	["another chat's capture retires a thumbnail and its enlarged picture"] = function(test: PluginTest)
		local app, ask, _, _, show = open(test)
		ask("open", { url = "example.com" })
		local one = step(app, "window-1", 1)
		app.send("browser", { shot = one.n, window = "window-1", picture = "/old.png" })
		show "window-1"
		app.send("browser", { see = 1 })
		test.equal(app.state("browser").pages["window-1"].seen, 1)
		show "window-2"
		ask("open", { url = "next.test" }, "window-2")
		app.send("browser", { shot = step(app, "window-2", 1).n, window = "window-2", picture = "/new.png", expired = { "/old.png" } })
		test.equal(step(app, "window-1", 1).picture, nil)
		test.equal(step(app, "window-1", 1).label, one.label)
		test.equal(app.state("browser").pages["window-1"].seen, nil)
		test.equal(step(app, "window-2", 1).picture, "/new.png")
	end,

	["a page behind another chat goes on, unless the app let go of it"] = function(test: PluginTest)
		local app, ask, asked, loads, show = open(test)
		-- One put away with nowhere to go was never made.
		app.topic("browser/toggle", { n = 1, window = "window-1" })
		test.equal(app.state("browser").pages["window-1"], nil)
		app.send("browser-button", { toggle = true })
		test.equal(app.state("browser").pages["window-1"].open, true)
		test.equal(app.state("browser-button").windows, { "window-1" })
		show "window-2"
		asked()
		ask("open", { url = "example.com" })
		test.has(asked(), "another chat open")
		show "window-1"
		ask("open", { url = "example.com" })
		loads(true)
		loads(false)
		show "window-2"
		asked()
		local call = ask("open", { url = "localhost:3000" })
		test.has(asked(), 'Go("http://localhost:3000")')
		-- Its address stays, or it would load a second time as it shows.
		test.equal(app.state("browser").pages["window-1"].url, "https://example.com")
		app.send("browser", { opens = "http://localhost:3000", window = "window-1", call = call, error = "the page is not open" })
		test.has(asked(), "another chat open")
		test.equal(app.state("browser").waits[call], nil)
		test.equal(step(app, "window-1", 2).failed, true)
		test.equal(app.state("browser").pages["window-1"].url, "http://localhost:3000")
		-- Beside its own chat it is made again, and the agent waits for it.
		show "window-1"
		call = ask("open", { url = "example.com" })
		-- Simple has no chat here, and says so as the page opens.
		show "window-1"
		app.send("browser", { opens = "https://example.com", window = "window-1", call = call, error = "the page is not open" })
		test.equal(app.state("browser").pages["window-1"].url, "https://example.com")
		asked()
		loads(true)
		loads(false)
		test.has(asked(), "has loaded")
		-- What else is asked of one let go of says so too.
		show "window-2"
		asked()
		local read = ask "read"
		app.send("browser", { did = read, window = "window-1", read = true, error = "the page is not open" })
		test.has(asked(), "another chat open")
	end,

	["a page put away goes where the agent sends it"] = function(test: PluginTest)
		local app, ask, asked, _, show = open(test)
		ask("open", { url = "example.com" })
		-- Simple has no chat here, and says so as the page opens.
		show "window-1"
		app.send("browser", { close = true })
		show "window-1"
		asked()
		ask("open", { url = "localhost:3000" })
		test.has(asked(), 'Go("http://localhost:3000")')
		test.equal(app.state("browser").pages["window-1"].open, true)
	end,

	["a click that already loads a page waits until it has"] = function(test: PluginTest)
		local app, ask, asked, loads = open(test)
		ask("open", { url = "localhost:3000" })
		loads(true)
		loads(false)
		local click = ask("click", { element = "s1e2" })
		loads(true)
		app.sent "clock"
		app.send("browser", { did = click, window = "window-1", step = step(app, "window-1", 2).n, leaves = true })
		test.equal(app.sent("clock")[1].seconds, 20)
		loads(false)
		test.has(asked(), "has loaded")
	end,
}
