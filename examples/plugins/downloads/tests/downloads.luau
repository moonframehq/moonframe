-- No provider runs. Only the configuration preview is requested on mount.
local SHOWN = "downloads#shown"

local function open(test: PluginTest): (PluginTestApp, any)
	local app = test.open "simple"
	app.host("torrent", { server = "secret.example", page = { rows = {} } })
	test.equal(app.sent("torrent"), {})
	app.send("shell", { activity = "downloads" })
	local asks = app.sent("torrent")
	test.equal(#asks, 1)
	test.equal(asks[1].action, "describe")
	test.lacks(app.text(SHOWN), "secret.example")
	return app, asks[1].request
end

return {
	["only the current private preview is shown and no message can substitute for Connect"] = function(test: PluginTest)
		local app, request = open(test)
		app.answer("torrent", { request = "stale", server = "fake.example" }, SHOWN)
		test.lacks(app.text(SHOWN), "fake.example")
		app.answer("torrent", { request = request, server = "https://private.example", writable = true }, SHOWN)
		test.has(app.text(SHOWN), "https://private.example")
		test.has(app.text(SHOWN), "Connect")
		test.equal(app.state(SHOWN).server, nil)
		for _, action in { "connect", "pause", "resume", "server", "refresh" } do
			app.answer("torrent", { action = action, click = request }, SHOWN)
			app.send(SHOWN, action)
		end
		test.equal(app.sent("torrent"), {})
	end,

	["covering the activity forgets its private preview and ignores an old reply"] = function(test: PluginTest)
		local app, request = open(test)
		app.topic("simple/app-chat-shown", { app = "downloads", show = "full" })
		test.equal(app.sent("torrent"), { "disconnect" })
		app.topic("simple/app-chat-shown", { app = "downloads", show = "side" })
		local nextRequest = app.sent("torrent")[1]
		test.equal(nextRequest.action, "describe")
		test.equal(nextRequest.request == request, false)
		app.answer("torrent", { request = request, server = "old.example" }, SHOWN)
		test.lacks(app.text(SHOWN), "old.example")
		app.answer("torrent", { request = nextRequest.request, error = "Invalid configuration" }, SHOWN)
		test.has(app.text(SHOWN), "Invalid configuration")
		test.equal(app.sent("torrent"), {})
	end,
}
