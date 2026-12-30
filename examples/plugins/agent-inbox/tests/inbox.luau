local NAME = "agent-inbox"

local function notify(app: PluginTestApp, title: string)
	app.send(NAME, { tool = "notify", call = "one", args = { title = title, body = "Ready for review." } })
end

return {
	["opening a notification shows its chat and closes the panel without starting the agent"] = function(test: PluginTest)
		local app = test.open "simple"
		local header = "shell/header-plugins#plugins"
		local args = { title = "Build", body = "Finished.", origin = { chat = "fake", window = 99 } }
		app.send(NAME, { tool = "notify", call = "a", agent = "Codex", origin = { chat = "first", window = 2 }, args = args })
		app.send(NAME, { tool = "notify", call = "b", agent = "Codex", origin = { chat = "second", window = 12 }, args = args })
		app.topic("simple/open", { n = 1, home = true })
		app.send(header, { open = NAME })
		test.has(app.text(NAME), "2 unread")
		app.sent("chat")
		app.send(NAME, { read = 2 })
		test.equal(#app.sent("chat"), 0)
		test.has(app.text(NAME), "1 unread")
		for number, id in { "first", "second", "first" } do
			if number > 1 then app.send(header, { open = NAME }) end
			app.send(NAME, { open = if number == 2 then 2 else 1 })
			local sent = app.sent("chat")
			test.equal(sent[1].open_past, id)
			test.equal(sent[1].wake, false)
			if number == 1 then test.equal(app.state(NAME).alerts[2].read, false) end
			app.answer("chat", { reply = sent[1].id, ok = true, chat = id }, "shell")
			test.equal(app.sent("chat")[1].focus, id)
			test.equal(app.state(NAME).open, false)
			test.equal(app.state(NAME).alerts[2].read, true)
		end
		test.equal(app.state("shell").chats[1].window, 2)
		test.equal(app.state("shell").chats[2].window, 12)
	end,
	["a delayed open cannot replace a newer destination or read the alert"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send(NAME, { tool = "notify", call = "a", origin = { chat = "old", window = 3 }, args = { title = "Build", body = "Done" } })
		for _, destination in { "history", "history", "home" } do
			app.sent("chat")
			app.send(NAME, { open = 1 })
			local pending = app.sent("chat")[1]
			app.send("shell", destination)
			local before = app.state("shell")
			test.equal(before.opening, nil)
			app.sent("chat")
			app.answer("chat", { reply = pending.id, ok = true, chat = "old" }, "shell")
			test.equal(app.state("shell").history, before.history)
			test.equal(app.state("shell").home, before.home)
			test.equal(app.state(NAME).alerts[1].read, false)
			test.equal(#app.sent("chat"), 0)
		end
	end,
	["retention unlinks every deleted chat and cancels a pending open"] = function(test: PluginTest)
		local app = test.open "simple"
		for i, id in { "old", "older", "kept" } do
			app.send(NAME, { tool = "notify", call = id, origin = { chat = id, window = i }, args = { title = id, body = "Ready" } })
		end
		app.sent("chat")
		app.send(NAME, { open = 1 })
		local pending = app.sent("chat")[1]
		local deleted = { "older" }
		for i = 2, 127 do table.insert(deleted, `gone-{i}`) end
		table.insert(deleted, "old")
		app.answer("chat", { deleted_chats = deleted }, "shell")
		test.equal(app.state("shell").opening, nil)
		test.equal(app.state(NAME).pending, nil)
		app.answer("chat", { reply = pending.id, ok = true, chat = "old" }, "shell")
		local alerts = app.state(NAME).alerts
		test.equal(alerts[1].origin.chat, "kept")
		test.equal(alerts[2].origin, nil)
		test.equal(alerts[3].origin, nil)
		test.equal(alerts[3].read, false)
		test.equal(#app.sent("chat"), 0)
	end,
	["an unavailable chat leaves its alert unread and keeps the current chat"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send(NAME, { tool = "notify", call = "a", origin = { chat = "old", window = 3 }, args = { title = "Build", body = "Done" } })
		app.sent("chat")
		local current = app.state("shell").current
		for _, gone in { false, true } do
			app.send(NAME, { open = 1 })
			local pending = app.sent("chat")[1]
			app.answer("chat", { reply = pending.id, ok = false, gone = gone, chat = "old", error = "Unavailable" }, "shell")
			test.equal(app.state("shell").current, current)
			test.equal(app.state(NAME).alerts[1].read, false)
			test.equal(app.state(NAME).alerts[1].origin == nil, gone)
		end
	end,
	["deleted chats, unknown senders and plugin posts have no destination"] = function(test: PluginTest)
		local app = test.open "simple"
		local origin = { chat = "old", window = 3 }
		local args = { id = "event", title = "Build", body = "Finished.", origin = origin }
		app.send(NAME, { tool = "notify", call = "a", origin = origin, args = args })
		app.send(NAME, { tool = "notify", call = "b", args = args })
		app.topic("simple/inbox", args)
		app.topic("shell/closed-chat", "old")
		app.sent("chat")
		for _, alert in app.state(NAME).alerts do
			test.equal(alert.origin, nil)
			app.send(NAME, { open = alert.number })
		end
		test.equal(#app.sent("chat"), 0)
		app.topic("simple/header-open", NAME)
		test.has(app.text(NAME), "3 unread")
	end,
	["a signed tool timestamp needs no extra clock request"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send(NAME, { tool = "notify", call = "a", at = 1800000000, args = { title = "Ready", body = "Done", at = 1 } })
		test.equal(app.state(NAME).alerts[1].at, 1800000000)
		test.equal(#app.sent "clock", 0)
	end,
	["each alert keeps its own sender and receipt time"] = function(test: PluginTest)
		local app = test.open "simple"
		local args = { title = "Done", body = "Build complete.", agent = "Fake", at = 1 }
		app.send(NAME, { tool = "notify", call = "a", agent = "Codex", args = args })
		app.topic("simple/inbox", { id = "reset:1", title = "Reset", body = "Soon", agent = "Fake", at = 1 })
		app.send(NAME, { tool = "notify", call = "b", agent = "Claude Code", args = args })
		test.equal(app.sent "clock", { { stamp = 1 }, { stamp = 2 }, { stamp = 3 } })
		for _, number in { 2, 3, 1 } do
			app.answer("clock", { stamp = number, at = 1800000000 + number * 60 }, NAME)
		end
		app.answer("clock", { stamp = 1, at = 1 }, NAME)
		app.topic("simple/header-open", NAME)
		local alerts = app.state(NAME).alerts
		test.equal(alerts[1].agent, "Claude Code")
		test.equal(alerts[2].agent, nil)
		test.equal(alerts[3].agent, "Codex")
		for _, alert in alerts do
			test.equal(alert.at, 1800000000 + alert.number * 60)
		end
		local text = app.text(NAME)
		test.has(text, "Claude Code")
		test.has(text, "Plugin | · ")
		test.has(text, "Codex | · ")
		test.lacks(text, "Fake")
		test.has(text, "3 unread")
	end,
	["an agent alert waits across chats and opening the panel does not read it"] = function(test: PluginTest)
		local app = test.open "simple"
		app.asked()
		notify(app, "Build finished")
		test.has(app.asked()[1].shown, "Saved to Agent Inbox")
		test.lacks(app.text(NAME), "Build finished")
		app.topic("simple/chats", { current = "another" })
		app.topic("simple/header-open", NAME)
		test.has(app.text(NAME), "1 unread")
		test.has(app.text(NAME), "Build finished | Ready for review.")
		app.topic("simple/header-open", false)
		app.topic("simple/header-open", NAME)
		test.has(app.text(NAME), "1 unread")
		app.send(NAME, { read = 1 })
		test.lacks(app.text(NAME), "unread")
		test.has(app.text(NAME), "Build finished")
		app.send(NAME, "clear")
		test.has(app.text(NAME), "No alerts yet")
	end,
	["a plugin event is shown once even when replayed after clearing"] = function(test: PluginTest)
		local app = test.open "simple"
		local event = { id = "usage:123", title = "Codex reset", body = "New reset time" }
		app.topic("simple/inbox", event)
		app.topic("simple/inbox", event)
		app.topic("simple/header-open", NAME)
		test.has(app.text(NAME), "1 unread")
		test.has(app.text(NAME), "Plugin | Mark read | Codex reset")
		notify(app, "New arrival")
		app.send(NAME, { through = 1 })
		app.send(NAME, "clear")
		app.topic("simple/inbox", event)
		test.lacks(app.text(NAME), "Codex reset")
		test.has(app.text(NAME), "New arrival")
		test.has(app.text(NAME), "1 unread")
	end,
	["malformed messages leave no alerts"] = function(test: PluginTest)
		local app = test.open "simple"
		app.asked()
		notify(app, "   ")
		test.has(app.asked()[1].shown, "Give a title")
		notify(app, string.rep("é", 81))
		app.topic("simple/inbox", { title = "Missing ID", body = "No" })
		app.topic("simple/inbox", false)
		test.equal(app.state(NAME).serial, 0)
		notify(app, string.rep("é", 80))
		test.equal(app.state(NAME).serial, 1)
	end,
	["a full inbox never evicts unread alerts"] = function(test: PluginTest)
		local app = test.open "simple"
		for i = 1, 50 do notify(app, tostring(i)) end
		app.asked()
		notify(app, "One too many")
		test.has(app.asked()[1].shown, "Inbox full")
		app.send(NAME, { read = 2 })
		notify(app, "Replacement")
		local alerts = app.state(NAME).alerts
		test.equal(#alerts, 50)
		test.equal(alerts[1].title, "Replacement")
		test.equal(alerts[50].title, "1")
		test.equal(alerts[49].title, "3")
		app.topic("simple/header-open", NAME)
		test.has(app.text(NAME), "50 unread")
		test.has(app.text(NAME), "Replacement")
		app.send(NAME, { through = alerts[1].number })
		test.lacks(app.text(NAME), "unread")
		app.send(NAME, "clear")
		test.has(app.text(NAME), "No alerts yet")
	end,
}
