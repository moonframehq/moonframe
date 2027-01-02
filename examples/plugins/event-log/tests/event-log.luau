local function event(stream: string, seq: number, preview: string, day: string?): any
	return {
		stream = stream, seq = seq, by = string.match(stream, "^[^/]+"), package = "packages/github.com/ada/sky",
		day = day or "2026-12-29", time = "09:30:05", preview = preview,
	}
end

local function told(events: { any }, more: any?): any
	local log: any = {
		today = "2026-12-29", more = false, events = events,
		streams = { { name = "weather/reading", package = "", last = 2, bytes = 20, kept = 2 } },
	}
	for key, value in more or {} do
		log[key] = value
	end
	return { log = log }
end

-- The page, and the part of it that asks.
local function opened(test: PluginTest): (PluginTestApp, string)
	local app = test.open "simple"
	app.host("events", { available = true })
	app.send("shell", { activity = "event-log" }, "shell")
	return app, "event-log#shown/event-log-page#page"
end

return {
	-- Whether the app answers it is tested with the app: crates/moonframe-core/src/tests/plugin_events.rs.
	["it lists events, and says when there are none"] = function(test: PluginTest)
		local app, page = opened(test)
		app.answer("events", told {}, page)
		test.has(app.text(page), "No events yet")
		app.answer("events", told { event("weather/reading", 2, '{"high":21}'), event("cups/cup", 1, "7", "2026-12-24") }, page)
		test.lacks(app.text(page), "No events yet")
		-- What there was stays.
		app.answer("events", { log = { error = "the disk is gone" } }, page)
		test.has(app.text(page), "the disk is gone")
		test.has(app.text(page), "Every stream")
	end,

	["it searches, and shows one stream"] = function(test: PluginTest)
		local app, page = opened(test)
		app.answer("events", told { event("weather/reading", 1, "1") }, page)
		app.send(page, { msg = "find", value = "paris" }, page)
		app.send(page, { stream = "weather/reading" }, page)
		local state = app.state(page)
		test.equal({ state.find, state.stream }, { "paris", "weather/reading" })
		app.answer("events", told {}, page)
		test.has(app.text(page), "No event matches")
		app.send(page, "all", page)
		test.equal({ app.state(page).find, app.state(page).stream }, { "" })
	end,

	["it says when there are more than it lists"] = function(test: PluginTest)
		local app, page = opened(test)
		local events = {}
		for seq = 1, 400 do
			table.insert(events, event("weather/reading", seq, "1"))
		end
		app.send(page, "older", page)
		app.answer("events", told({ table.unpack(events, 1, 200) }, { more = true }), page)
		app.send(page, "older", page)
		app.answer("events", told(events, { more = true }), page)
		test.lacks(app.text(page), "are listed")
		app.send(page, "older", page)
		-- Not while the next ones are on their way.
		test.lacks(app.text(page), "are listed")
		app.answer("events", told(events, { more = true }), page)
		test.has(app.text(page), "The newest 400 are listed")
		-- And asks for no more.
		app.send(page, "older", page)
		test.equal(app.state(page).limit, 600)
	end,

	["an open event says where it came from and who heard it"] = function(test: PluginTest)
		local app, page = opened(test)
		local one = event("weather/reading", 1, "1")
		app.answer("events", told { one }, page)
		app.send(page, { open = { stream = "weather/reading", seq = 1 } }, page)
		local whole = table.clone(one)
		whole.text = '{\n  "city": "Paris"\n}'
		whole.others = 3
		whole.followers = {
			{ name = "day-log (packages/day-log)", past = true, attempts = 0, of = 8, aside = 0 },
			{ name = "dash", past = false, attempts = 3, of = 8, aside = 1 },
		}
		app.answer("events", told({ one }, { open = whole }), page)
		local text = app.text(page)
		for _, part in { "Dec 29, 2026, 09:30:05", "installed at packages/github.com/ada/sky", '"city": "Paris"', "day-log", "Nothing left to hear", "3 of 8 tries · 1 set aside", "And 3 more" } do
			test.has(text, part)
		end
	end,

	["the longest event it is told can be drawn"] = function(test: PluginTest)
		local app, page = opened(test)
		local one = event("weather/reading", 1, "1")
		app.answer("events", told { one }, page)
		app.send(page, { open = { stream = "weather/reading", seq = 1 } }, page)
		local whole = table.clone(one)
		-- `MAX_TEXT` in crates/moonframe-events/src/store/log.rs.
		whole.text, whole.cut, whole.followers = string.rep("a", 16 * 1024), true, {}
		app.answer("events", told({ one }, { open = whole }), page)
		test.has(app.text(page), "The rest is too long to show here.")
	end,

	["it shows who tells whom over some days"] = function(test: PluginTest)
		local app, page = opened(test)
		app.answer("events", told { event("weather/reading", 1, "1") }, page)
		app.send(page, { show = "flow" }, page)
		app.send(page, { days = "7" }, page)
		test.equal({ app.state(page).flow, app.state(page).days }, { true, 7 })
		-- The list is there still when it goes back.
		app.answer("events", { log = { today = "2026-12-29", streams = {}, flow = "{}" } }, page)
		app.send(page, { show = "list" }, page)
		test.lacks(app.text(page), "No events yet")
		test.lacks(app.text(page), "Reading the events")
	end,

	["what events say is not saved"] = function(test: PluginTest)
		local app, page = opened(test)
		app.answer("events", told { event("weather/reading", 1, "secret") }, page)
		test.equal(app.state(page), { find = "", limit = 200, told = app.state(page).told })
	end,
}
