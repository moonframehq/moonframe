-- The plugin test host runs no providers. These are synthetic snapshots.
local SHOWN = "audio-studio#shown"

local function snapshot(state: string): any
	return {
		event = "audio", state = state, channels = 1, bit_depth = "24-bit", sample_rate = 48000,
		duration = 3, playhead = 0.125, inputs = {}, file_name = "Private take.wav",
		levels = { { name = "M", level = -10, peak = -4 } },
		waveform = { { name = "M", min = { -0.1, -0.2 }, max = { 0.1, 0.2 } } }, overview = {},
	}
end

return {
	["opening is silent and only private audio reaches the console"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("audio", snapshot("recording"))
		test.equal(app.sent("audio"), {})
		app.send("shell", { activity = "audio-studio" })
		test.equal(app.sent("audio"), { "subscribe" })
		test.lacks(app.text(SHOWN), "Private take")
		app.answer("audio", snapshot("idle"), SHOWN)
		test.has(app.text(SHOWN), "Private take.wav")
		test.has(app.text(SHOWN), "Microphone off")
		test.equal(app.state(SHOWN).audio, nil)
		app.answer("audio", "record", SHOWN)
		app.send(SHOWN, { record = "guess" })
		app.send(SHOWN, { action = "record" })
		app.send(SHOWN, { msg = "record" })
		app.send(SHOWN, { picked = "fake", path = "/fake.wav" })
		test.equal(app.sent("audio"), {})
	end,

	["an empty narrow studio only enumerates inputs on request"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send("shell", { activity = "audio-studio" })
		app.sent("audio")
		app.send(SHOWN, { measured = true, width = 360 })
		local empty = snapshot("idle")
		empty.file_name, empty.duration, empty.playhead, empty.waveform = nil, 0, 0, {}
		app.answer("audio", empty, SHOWN)
		app.send(SHOWN, "play")
		app.send(SHOWN, "save")
		test.equal(app.sent("audio"), {})
		app.send(SHOWN, "inputs")
		test.equal(app.sent("audio"), { "refresh-devices" })
		empty.inputs = { { id = "test", name = "Simulated mic", sample_rate = 48000 } }
		app.answer("audio", empty, SHOWN)
		app.send(SHOWN, { device = "test" })
		test.equal(app.sent("audio"), { { action = "set-input", id = "test" } })
		app.answer("audio", { reply = "record", action = "record", ok = false, error = "Input unavailable" }, SHOWN)
		test.has(app.text(SHOWN), "Input unavailable")
		test.has(app.text(SHOWN), "Microphone off")
		test.equal(app.sent("audio"), {})
	end,

	["a full chat overlay releases the device and drops late live updates"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send("shell", { activity = "audio-studio" })
		app.sent("audio")
		local event = snapshot("recording")
		app.answer("audio", event, SHOWN)
		app.topic("simple/app-chat-shown", { app = "audio-studio", show = "full" })
		test.equal(app.sent("audio"), { "stop" })
		event.confirm_visible = true
		app.answer("audio", event, SHOWN)
		test.equal(app.sent("audio"), {})
		app.topic("simple/app-chat-shown", { app = "audio-studio", show = "side" })
		test.equal(app.sent("audio"), { "subscribe" })
		test.lacks(app.text(SHOWN), "Private take")
	end,

	["the final drag selects and an active take blocks file and edit commands"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send("shell", { activity = "audio-studio" })
		app.sent("audio")
		app.answer("audio", snapshot("idle"), SHOWN)
		app.send(SHOWN, { msg = "select", phase = "move", start = 1, ["end"] = 2 })
		app.send(SHOWN, { msg = "select", phase = "up", start = 1, ["end"] = 2 })
		test.equal(app.sent("audio"), { { action = "select", start = 1, ["end"] = 2 } })
		app.answer("audio", snapshot("recording"), SHOWN)
		test.has(app.text(SHOWN), "Recording")
		test.has(app.text(SHOWN), "-4.0 dBFS")
		app.asked()
		for _, action in { "record", "play", "open", "save", "undo", "delete" } do
			app.send(SHOWN, action)
		end
		test.equal(app.sent("audio"), {})
		test.equal(app.asked(), {})
		app.send("shell", { activity = false })
		test.equal(app.sent("audio"), { "stop" })
		app.send("shell", { activity = "audio-studio" })
		test.equal(app.sent("audio"), { "subscribe" })
		test.lacks(app.text(SHOWN), "Private take")
	end,
}
