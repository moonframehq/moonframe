local DESK = "agent-desk#shown"

local function open(test: PluginTest): PluginTestApp
	local app = test.open "simple"
	app.host("chat", { available = true, cwd = "/profile/mods", chats = {} })
	app.send("shell", { activity = "agent-desk" })
	return app
end

return {
	["the selected session follows live updates and disappears on removal"] = function(test: PluginTest)
		local app = open(test)
		test.has(app.text(DESK), "No sessions yet")
		local chat: any = {
			owner = "shell", id = "a", cwd = "/profile/mods/window-1", status = "live", agent = "codex",
			view = { title = "Deployment", status = "working", activities = { { call_id = "s", label = "Watch build", detail = "hidden" } } },
		}
		local service: any = { available = true, cwd = "/profile/mods", chats = { chat } }
		app.host("chat", service)
		test.lacks(app.text(DESK), "Watch build")
		app.send(DESK, { select = "a" })
		test.has(app.text(DESK), "Watch build")
		test.lacks(app.text(DESK), "hidden")
		chat.view.activities = {}
		chat.view.rows = { { type = "tools", status = "running", current = "Publish artifacts", items = {} } }
		app.host("chat", service)
		test.has(app.text(DESK), "Publish artifacts")
		service.list_only = true
		app.host("chat", service)
		test.lacks(app.text(DESK), "Publish artifacts")
		app.host("chat", { available = true, chats = {} })
		test.lacks(app.text(DESK), "Deployment")
	end,
	["another mod cannot press the desk's controls"] = function(test: PluginTest)
		local app = open(test)
		local ok, problem = pcall(app.send, DESK, { beside = true }, "settings-plugins")
		test.equal(ok, false)
		test.has(tostring(problem), "guarded")
	end,
}
