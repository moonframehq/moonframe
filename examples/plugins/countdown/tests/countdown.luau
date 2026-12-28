return {
	["the nearest day to come shows"] = function(test: PluginTest)
		local app = test.open "simple"
		-- An app without a clock shows nothing.
		test.equal(app.text "countdown", "")
		app.host("clock", { today = "2026-12-22", day = 20809 })
		for _, entry in { { "Lisbon", "20823" }, { "Demo", "20810" }, { "Party", "20800" } } do
			app.send("countdown", { titled = true, value = entry[1] })
			app.send("countdown", { select = entry[2] })
			app.send("countdown", "add")
		end
		test.equal(app.text "countdown", "Demo tomorrow")
		app.send("countdown", "toggle")
		test.has(app.text "countdown", "Lisbon | Jan 5, 2027 | in 14 days")
		test.has(app.text "countdown", "Party | Dec 13, 2026 | 9 days ago")
		-- Midnight, twice.
		app.host("clock", { today = "2026-12-24", day = 20811 })
		test.equal(string.find(app.text "countdown", "Lisbon in 12 days", 1, true), 1)
		-- Its calendar: December, then January of the next year.
		app.send("countdown", "pick")
		test.has(app.text "countdown", "December 2026")
		app.send("countdown", "next")
		test.has(app.text "countdown", "January 2027")
	end,
}
