local function report(app: PluginTestApp, now: number, at: number, stale: boolean?)
	app.host("usage", {
		updated = now,
		providers = { {
			id = "codex", stale = stale,
			windows = { { title = "Weekly", kind = "weekly", resets_at = at } },
		} },
	})
end

return {
	["only new, upcoming reset times count on the chosen cadence"] = function(test: PluginTest)
		local app = test.open "simple"
		local now = 1800000000
		local at = now + 86400
		test.has(app.text "reset-watch", "No fresh reset times")
		report(app, now, at, true)
		report(app, now, now - 1)
		test.equal(app.state("reset-watch").checked, nil)
		report(app, now, at)
		test.has(app.text "reset-watch", "Weekly")
		test.equal(app.state("reset-watch").seen["local:weekly:Weekly"], at)
		report(app, now + 1800, at + 600)
		test.equal(app.state("reset-watch").checked, now)
		report(app, now + 3600, at + 600)
		test.equal(app.state("reset-watch").seen["local:weekly:Weekly"], at + 600)
		app.send("reset-watch", { minutes = 30 })
		report(app, now + 5400, at + 600)
		test.equal(app.state("reset-watch").checked, now + 5400)
		report(app, now + 7200, at + 1200, true)
		test.equal(app.state("reset-watch").seen["local:weekly:Weekly"], at + 600)
	end,
}
