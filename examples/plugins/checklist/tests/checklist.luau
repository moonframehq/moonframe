return {
	["a checklist belongs to its chat"] = function(test: PluginTest)
		local app = test.open "simple"
		local function show(chat: string)
			app.topic("simple/chats", { current = chat, titles = {}, heard = 0 })
		end
		test.has(app.text "checklist", "No chat yet")
		show "a"
		for _, text in { "book the train", "  ", "pack" } do
			app.send("checklist", { add = true, value = text })
		end
		app.send("checklist", { toggle = 1 })
		-- What is left comes first.
		test.has(app.text "checklist", "pack | book the train | 1 of 2 done")
		show "b"
		test.has(app.text "checklist", "Nothing to do")
		show "a"
		app.send("checklist", { clear = true })
		test.has(app.text "checklist", "0 of 1 done")
	end,
}
