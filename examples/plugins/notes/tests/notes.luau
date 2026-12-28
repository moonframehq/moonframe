return {
	["notes are kept by chat"] = function(test: PluginTest)
		local app = test.open "simple"
		app.topic("simple/chats", { current = "a", titles = {}, heard = 0 })
		app.send("notes", { write = "chat:a", value = "milk" })
		app.topic("simple/chats", { current = "b", titles = {}, heard = 0 })
		test.has(app.text "notes", "This chat")
		test.equal(app.state("notes").notes["chat:a"], "milk")
	end,
	["the starter keeps them by project"] = function(test: PluginTest)
		local app = test.open "moonframe"
		app.host("docs", { available = true, root = "/code/one" })
		test.has(app.text "notes", "This project")
	end,
}
