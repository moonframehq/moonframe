local PAGE = "focus-timer-settings"

local function works(test: PluginTest, name: string)
	local app = test.open(name)
	app.host("clock", { today = "2026-12-22", day = 20809 })
	app.send("focus-timer", "start")
	test.equal(app.sent "clock", { { start = "focus", seconds = 1500 } })
	app.answer("clock", { clock = "focus", left = 1440, ends = 1800000000 }, "focus-timer")
	test.has(app.text "focus-timer", "24 min")

	-- A pause is to the second, and starts from there.
	app.send("focus-timer", "pause")
	app.answer("clock", { clock = "focus", stopped = true, left = 1401 }, "focus-timer")
	app.sent "clock"
	app.send("focus-timer", "start")
	test.equal(app.sent "clock", { { start = "focus", seconds = 1401 } })

	app.asked()
	app.answer("clock", { clock = "focus", done = true }, "focus-timer")
	local told = false
	for _, asked in app.asked() do
		told = told or asked.to == "app:notify"
	end
	test.equal(told, true)
	test.has(app.text "focus-timer", "Break")
	test.equal(app.state("focus-timer").finished, 1)
	app.host("clock", { today = "2026-12-23", day = 20810 })
	test.equal(app.state("focus-timer").finished, 0)
end

return {
	["it works then rests in Simple"] = function(test: PluginTest)
		works(test, "simple")
	end,
	["it works then rests in the starter"] = function(test: PluginTest)
		works(test, "moonframe")
	end,
	["its settings change its lengths"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("clock", { today = "2026-12-22", day = 20809 })
		app.send(PAGE, { length = "work", value = 40 })
		app.send("focus-timer", "start")
		test.equal(app.sent "clock", { { start = "focus", seconds = 2400 } })
		-- The time that runs is left as it is; what is no length changes nothing.
		app.send(PAGE, { length = "work", value = 50 })
		app.send(PAGE, { length = "work", value = "soon" })
		app.send(PAGE, { length = "work", value = -1 })
		test.equal(app.state("focus-timer").left, 2400)
		test.equal(app.state(PAGE).work, 50)
		-- And told as the time it was, not as the new length.
		app.asked()
		app.answer("clock", { clock = "focus", done = true }, "focus-timer")
		local told = ""
		for _, asked in app.asked() do
			told ..= `{asked.title} {asked.body}`
		end
		test.has(told, "40 minutes of focus done.")
	end,
}
