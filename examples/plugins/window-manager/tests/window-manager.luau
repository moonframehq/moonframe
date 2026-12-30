local MANAGER = "window-manager#shown"

local function open(test: PluginTest): PluginTestApp
	local app = test.open "simple"
	app.host("chat", { available = true, chats = {} })
	app.send("shell", { activity = "window-manager" })
	return app
end

return {
	["find and organize a window chat without copying its contents"] = function(test: PluginTest)
		local app = open(test)
		test.has(app.text(MANAGER), "No windows or apps yet")
		local chat = {
			id = "plan", owner = "shell", cwd = "/profile/mods/window-12", status = "live",
			view = { title = "Release planning", rows = { { type = "answer", text = "PRIVATE" } } },
		}
		app.host("chat", { available = true, chats = { chat } })
		test.lacks(app.text(MANAGER), "No matches")
		test.lacks(app.text(MANAGER), "PRIVATE")
		app.send(MANAGER, { pin = "chat:plan" })
		app.send(MANAGER, { edit = "chat:plan" })
		test.has(app.text(MANAGER), "Group for Release planning")
		app.send(MANAGER, { assign = "chat:plan", value = "  Sprint  " })
		test.equal(app.state(MANAGER).groups["chat:plan"], "Sprint")
		app.send(MANAGER, { msg = "query", value = "SPRINT window-12" })
		test.lacks(app.text(MANAGER), "No matches")
		app.send(MANAGER, { msg = "query", value = "PRIVATE" })
		test.has(app.text(MANAGER), "No matches")
		app.send(MANAGER, "reset")
		app.send(MANAGER, { edit = "chat:plan" })
		app.send(MANAGER, { assign = "chat:plan", value = "" })
		test.equal(app.state(MANAGER).groups["chat:plan"], nil)
		app.send(MANAGER, "pinned")
		test.lacks(app.text(MANAGER), "No matches")
		app.send(MANAGER, { pin = "chat:plan" })
		test.has(app.text(MANAGER), "No matches")
		app.host("chat", { available = true, chats = {} })
		app.send(MANAGER, "reset")
		test.has(app.text(MANAGER), "No windows or apps yet")
	end,
	["a different mod cannot open anything through the manager"] = function(test: PluginTest)
		local app = open(test)
		local ok, problem = pcall(app.send, MANAGER, { open = { chat = "guess", window = 1 } }, "settings-general")
		test.equal(ok, false)
		test.has(tostring(problem), "guarded")
	end,
}
