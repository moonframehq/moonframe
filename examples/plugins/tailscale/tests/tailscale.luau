return {
	["another mod cannot operate the menu"] = function(test: PluginTest)
		local app = test.open "simple"
		local ok, problem = pcall(app.send, "tailscale", "toggle", "settings-plugins")
		test.equal(ok, false)
		test.has(tostring(problem), "guarded")
	end,
	["status line is icon only and the open menu follows the daemon"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("tailscale", { state = "Running", ip = "100.64.0.1" })
		test.equal(app.text "tailscale", "")
		app.send("tailscale", "toggle")
		test.has(app.text "tailscale", "Connected")
		test.has(app.text "tailscale", "100.64.0.1")
		app.host("tailscale", { state = "Running", busy = true })
		test.has(app.text "tailscale", "Disconnecting")
		app.host("tailscale", { state = "Stopped" })
		test.has(app.text "tailscale", "Disconnected")
		test.lacks(app.text "tailscale", "100.64.0.1")
		app.host("tailscale", { state = "Stopped", busy = true })
		test.has(app.text "tailscale", "Connecting")
		app.send("tailscale", "close")
		test.equal(app.text "tailscale", "")
		test.equal(app.sent "tailscale", {})
	end,
	["shows recovery and authentication states"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("tailscale", { state = "Unavailable", error = "Daemon unavailable" })
		app.send("tailscale", "toggle")
		test.has(app.text "tailscale", "Retry")
		test.has(app.text "tailscale", "Daemon unavailable")
		app.host("tailscale", { state = "NeedsLogin" })
		test.has(app.text "tailscale", "Sign in")
		test.lacks(app.text "tailscale", "Retry")
	end,
}
