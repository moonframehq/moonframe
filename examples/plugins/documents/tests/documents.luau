-- Exercise the package through the plugin test host without touching user files.
local SHOWN = "documents#shown"

return {
	["only a private reply opens a page"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("library", { current = { id = "Shared", opened = "other", text = "Untrusted" } })
		test.equal(#app.sent("library"), 0)
		app.send("shell", { activity = "documents" })
		test.equal(app.sent("library"), { { watch = true } })
		test.has(app.text(SHOWN), "Opening documents")
		local doc = { id = "Draft", opened = "first", text = "# Hello", trashed = false }
		app.answer("library", { library = { documents = {}, current = doc } }, SHOWN)
		test.has(app.text(SHOWN), "Draft.md")
		test.lacks(app.text(SHOWN), "Shared.md")
		app.send(SHOWN, { typed = "Draft", opened = "first", value = "# A change" })
		test.equal(app.sent("library"), { { save = { id = "Draft", opened = "first", text = "# A change" } } })
		test.equal(app.state(SHOWN).library, nil)
	end,

	["switching away and back asks for the current draft again"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send("shell", { activity = "documents" })
		app.sent("library")
		app.send("shell", { activity = false })
		test.equal(app.sent("library"), { { watch = false } })
		app.send("shell", { activity = "documents" })
		test.equal(app.sent("library"), { { watch = true } })
	end,
}
