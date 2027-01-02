local FLOOR = "shift#shown"

local function open(test: PluginTest): PluginTestApp
	local app = test.open "simple"
	app.host("chat", { available = true, cwd = "/profile/mods", chats = {} })
	app.send("shell", { activity = "shift" })
	return app
end

return {
	["only user sessions appear and stale work does not survive exit"] = function(test: PluginTest)
		local app = open(test)
		test.has(app.text(FLOOR), "Start a chat")
		local chat: any = {
			id = "one", owner = "shell", agent = "claude", status = "live", cwd = "/profile/mods/window-1",
			view = { title = "Rover", status = "working", rows = { { type = "answer", text = "Private" } } },
		}
		local service: any = { available = true, cwd = "/profile/mods", chats = {
			chat, { owner = "helper", id = "two", cwd = "/project", view = { title = "Hidden" } },
			{ owner = "shell", id = "job", cwd = "/profile/jobs", view = { title = "Internal" } },
		} }
		app.host("chat", service)
		test.has(app.text(FLOOR), "Rover · Working")
		test.lacks(app.text(FLOOR), "Hidden")
		test.lacks(app.text(FLOOR), "Internal")
		test.lacks(app.text(FLOOR), "Private")
		chat.waiting, chat.asks = true, "permission"
		app.host("chat", service)
		test.has(app.text(FLOOR), "Rover · Permission")
		chat.status, chat.unread = "ended", true
		app.host("chat", service)
		test.has(app.text(FLOOR), "Rover · Ended")
		test.lacks(app.text(FLOOR), "New reply")
		chat.view, chat.name = nil, "Release investigation"
		app.topic("simple/chats", { titles = { one = "Old title" } })
		app.host("chat", service)
		test.has(app.text(FLOOR), "Release investigation · Ended")
		chat.name = nil
		app.host("chat", service)
		test.has(app.text(FLOOR), "Old title · Ended")
		service.chats = {}
		app.host("chat", service)
		test.lacks(app.text(FLOOR), "Rover")
	end,
	["follow-ups stay on the selected chat and wait for delivery"] = function(test: PluginTest)
		local app = open(test)
		app.host("chat", { available = true, chats = {
			{ owner = "shell", id = "a", cwd = "/project", status = "live", view = { title = "Rover" } },
			{ owner = "shell", id = "b", cwd = "/project", status = "live", view = { title = "Habitat" } },
		} })
		local function send(id: string)
			app.send(FLOOR, { page = "floor", data = { action = "send", id = id, text = "Give it a callsign" } })
		end
		app.send(FLOOR, { page = "floor", data = { action = "select", id = "a" } })
		send("b")
		test.equal(app.state(FLOOR).serial, 0)
		send("a")
		send("a")
		local pending = app.state(FLOOR).delivery.key
		test.equal(pending, "1")
		app.topic("shell/poked", { key = pending, by = "another", ok = true })
		test.equal(app.state(FLOOR).delivery.kind, "pending")
		app.send(FLOOR, { page = "floor", data = { action = "select", id = "b" } })
		app.topic("shell/poked", { key = pending, by = "shift", ok = false, error = "Chat ended" })
		local result = app.state(FLOOR).delivery
		test.equal(result.kind, "finished")
		test.equal(result.id, "a")
		test.equal(result.error, "Chat ended")
		send("b")
		test.equal(app.state(FLOOR).serial, 2)
		app.send(FLOOR, { page = "floor", data = { action = "select" } })
		app.send(FLOOR, { asked = "2", ok = false, error = "Denied" })
		test.equal(app.state(FLOOR).delivery.id, "b")
		test.equal(app.state(FLOOR).delivery.error, "Denied")
	end,
	["other plugins cannot operate a station"] = function(test: PluginTest)
		local app = open(test)
		local ok, problem = pcall(app.send, FLOOR, { page = "floor", data = { action = "new" } }, "settings-chats")
		test.equal(ok, false)
		test.has(tostring(problem), "guarded")
	end,
}
