local PAGE = "weather-settings"
local SAMPLE = "providers/weather/published.json"
local LISBON = 2267057

return {
	["a place shows with its week"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("weather", { places = {}, searching = false })
		test.has(app.text "weather", "Pick a place")
		app.host("weather", test.json(SAMPLE))
		test.has(app.text "weather", "Lisbon | Partly cloudy · 10° to 17°")
		app.send("weather", { open = LISBON })
		app.send("weather", { unit = "f" })
		-- 2026-12-23 is a Wednesday.
		test.has(app.text "weather", "Wed | 80% | 52° | 60°")
	end,
	["its settings change the unit and the places"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("weather", test.json(SAMPLE))
		test.has(app.text(PAGE), "Lisbon | Lisbon District, Portugal")
		app.send(PAGE, { unit = "f" })
		test.has(app.text "weather", "50° to 63°")
		test.equal(app.state(PAGE).fahrenheit, true)
		app.sent "weather"
		app.send(PAGE, { remove = LISBON })
		test.equal(app.sent "weather", { { remove = LISBON } })
	end,
}
