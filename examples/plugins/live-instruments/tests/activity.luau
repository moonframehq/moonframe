local SHOWN = "live-instruments#shown"
local WATCH = SHOWN .. "/live-instruments-session#run"
local ENGINE = "signalbench"

local function open(test: PluginTest): PluginTestApp
	local app = test.open "simple"
	test.equal(#app.sent(ENGINE), 0)
	app.send("shell", { activity = "live-instruments" })
	test.has(app.text(SHOWN), "Idle")
	test.has(app.text(SHOWN), "No signal")
	test.equal(#app.sent(ENGINE), 0)
	return app
end

local function start(test: PluginTest, app: PluginTestApp): number
	app.send(SHOWN, { instrument = "start" })
	local id = app.state(SHOWN).session
	test.equal(app.sent(ENGINE), { { start = id, exposure = 1 } })
	test.has(app.text(SHOWN), "Starting")
	app.host(ENGINE, { running = true, session = id, frame = 1, rate = 8, exposure = 1, clipped = 0.25 })
	test.has(app.text(SHOWN), "Measured")
	test.has(app.text(SHOWN), "25.0%")
	return id
end

return {
	["idle controls and other senders cannot start a run"] = function(test: PluginTest)
		local app = open(test)
		app.send("live-instruments", { instrument = "start" })
		app.send(SHOWN, { instrument = "start" }, "window-1#shown")
		app.send(SHOWN, { instrument = "exposure", value = 1.5 })
		app.send(SHOWN, { instrument = "parade" })
		app.send(SHOWN, { instrument = "linear" })
		test.has(app.text(SHOWN), "Overlay")
		test.has(app.text(SHOWN), "Linear")
		test.equal(#app.sent(ENGINE), 0)
	end,

	["only layout renews the lease and exposure stays bounded"] = function(test: PluginTest)
		local app = open(test)
		local id = start(test, app)
		app.send(WATCH, { drawn = 1, width = 320 })
		test.equal(app.sent(ENGINE), { { session = id, drawn = 1 } })
		app.send(SHOWN, { instrument = "exposure", value = 1.5, command = "/tmp/ignored" })
		app.send(SHOWN, { instrument = "exposure", value = 3 })
		test.equal(app.sent(ENGINE), { { session = id, exposure = 1.5 } })
		test.has(app.text(SHOWN), "1.00×")
		test.has(app.text(SHOWN), "1.50×")
		app.send(SHOWN, { instrument = "stop" })
		test.equal(app.sent(ENGINE), { { stop = id } })
		test.has(app.text(SHOWN), "Idle")
	end,

	["expired signals require another Start and a failed engine says why"] = function(test: PluginTest)
		local app = open(test)
		local id = start(test, app)
		app.host(ENGINE, { session = id, running = false })
		test.has(app.text(SHOWN), "Signal stopped")
		test.lacks(app.text(SHOWN), "Measured")
		test.equal(app.sent(ENGINE), { { stop = id } })
		app.host("providers", { signalbench = { state = "stopped", why = "failed" } })
		test.has(app.text(SHOWN), "Engine unavailable")
		test.equal(#app.sent(ENGINE), 0)
	end,

	["leaving stops the engine and stale data cannot restart it"] = function(test: PluginTest)
		local app = open(test)
		local id = start(test, app)
		app.send("shell", { activity = false })
		test.equal(app.sent(ENGINE), { { stop = id } })
		app.send("shell", { activity = "live-instruments" })
		test.has(app.text(SHOWN), "Idle")
		test.lacks(app.text(SHOWN), "Measured")
		test.equal(#app.sent(ENGINE), 0)
	end,
}
