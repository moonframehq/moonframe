local PAGE = "metrics#shown"

local function buckets(count: number): { any }
	local out = {}
	for index = 1, count do
		out[index] = { label = `d{index}`, title = `Day {index}`, tokens = { index * 100000, 0, 0 }, turns = index }
	end
	return out
end

local function told(range: string, count: number): any
	return {
		metrics = {
			range = range,
			agents = { { id = "claude", name = "Claude", tokens = 2800000 }, { id = "codex", name = "Codex", tokens = 0 }, { id = "pi", name = "Pi", tokens = 0 } },
			buckets = buckets(count),
			tokens = { new = 2800000, cached = 41600000, share = 0.937, before = 3500000, cost = 12.4, unpriced = 0 },
			turns = { count = 28, before = 14, median = 48000 },
			memory = {
				now = 812, parts = { agents = 400, app = 380, helpers = 32 }, peak = 2140, at = "Thursday",
				points = { agents = { 0, 1500, 400 }, app = { 0, 600, 380 }, helpers = { 0, 40, 32 } },
				titles = { "Monday, 08:00", "Monday, 10:00", "Monday, 12:00" },
				labels = { { index = 2, text = "Mon" } }, bands = { { from = 1, to = 1 } },
			},
			actions = { { module = "shell", name = "activity", count = 40 }, { module = "shell/app-rail", name = "pick", count = 24 }, { module = "checklist", name = "add", count = 9 } },
		},
	}
end

local function opened(test: PluginTest): PluginTestApp
	local app = test.open "simple"
	app.host("metrics", { available = true })
	app.send("shell", { activity = "metrics" }, "shell")
	return app
end

return {
	["nothing is asked until the page is on screen"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("metrics", { available = true })
		test.equal(#app.sent "metrics", 0)
		app.send("shell", { activity = "metrics" }, "shell")
		test.equal(app.sent "metrics", { { look = true, range = "7d" } })
		-- Back to chats works without any other activity plugin installed.
		app.send("shell", { activity = false }, "shell")
		test.equal(app.state("shell").app, nil)
		test.equal(app.sent "metrics", { { look = false } })
		app.send("shell", { activity = "metrics" }, "shell")
		test.equal(app.sent "metrics", { { look = true, range = "7d" } })
	end,

	["it says why it cannot record"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send("shell", { activity = "metrics" }, "shell")
		test.has(app.text(PAGE), "Not in this build")
		app.host("metrics", { available = false, error = "a newer version of the app wrote the metrics" })
		test.has(app.text(PAGE), "a newer version of the app wrote the metrics")
		test.lacks(app.text(PAGE), "Not in this build")
	end,

	["it shows what it was told"] = function(test: PluginTest)
		local app = opened(test)
		test.has(app.text(PAGE), "Reading what your chats used")
		app.answer("metrics", told("7d", 7), PAGE)
		local text = app.text(PAGE)
		for _, part in { "2.8M", "−20%", "About $12 at API prices", "41.6M", "93% of all tokens", "0.8", "32 MB", "Peak 2.1 GB, Thursday", "+100%", "Half end within 48 s", "Turns per day" } do
			test.has(text, part)
		end
		-- Two ways to do one thing are one row, and an agent not used has no key.
		test.has(text, "Switch app | 64")
		test.has(text, "Checklist: add | 9")
		test.lacks(text, "Codex")
	end,

	["actions are put together before the most used are picked"] = function(test: PluginTest)
		local app = opened(test)
		local all = told("7d", 7)
		local actions: { any } = {}
		for index, name in { "one", "two", "three", "four", "five" } do
			table.insert(actions, { module = "notes", name = name, count = 20 - index })
		end
		table.insert(actions, { module = "shell", name = "activity", count = 10 })
		table.insert(actions, { module = "shell/app-rail", name = "pick", count = 11 })
		all.metrics.actions = actions
		app.answer("metrics", all, PAGE)
		local text = app.text(PAGE)
		test.has(text, "Switch app | 21 | Notes: one | 19")
		test.lacks(text, "Notes: five")
	end,

	["an answer for another range is not shown"] = function(test: PluginTest)
		local app = opened(test)
		test.equal(#app.sent "metrics", 1)
		app.send(PAGE, { range = "24h" })
		test.equal(app.sent "metrics", { { look = true, range = "24h" } })
		app.answer("metrics", told("7d", 7), PAGE)
		test.lacks(app.text(PAGE), "Turns per day")
		app.answer("metrics", told("24h", 24), PAGE)
		test.has(app.text(PAGE), "Turns per hour")
		app.send(PAGE, { range = "forever" })
		test.equal(#app.sent "metrics", 0)
	end,

	["an empty span says so"] = function(test: PluginTest)
		local app = opened(test)
		local empty = told("7d", 7)
		local page = empty.metrics
		page.agents[1].tokens, page.actions = 0, {}
		page.tokens, page.turns, page.memory = { new = 0, cached = 0, unpriced = 0 }, { count = 0 }, { points = {} }
		app.answer("metrics", empty, PAGE)
		local text = app.text(PAGE)
		test.has(text, "used any in this time")
		test.has(text, "Recorded every five minutes from now on")
		test.has(text, "come from the activity log")
	end,

	["what it was told is not saved"] = function(test: PluginTest)
		local app = opened(test)
		app.answer("metrics", told("7d", 7), PAGE)
		test.equal(app.state(PAGE), { range = "7d", told = 1 })
	end,
}
