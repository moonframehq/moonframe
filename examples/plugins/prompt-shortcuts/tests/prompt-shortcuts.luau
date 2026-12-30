local MOD = "prompt-shortcuts"

return {
	["closed trigger stays compact and defaults appear on open"] = function(test: PluginTest)
		local app = test.open "simple"
		test.equal(app.text(MOD), "Shortcuts")
		app.send(MOD, "toggle")
		local shown = app.text(MOD)
		for _, title in { "Prompt Shortcuts", "Commit", "Fix CI", "Merge main", "Screenshots", "Code review", "Security review", "Proceed", "PR & CI status", "Test in VM" } do
			test.has(shown, title)
		end
		test.has(shown, "No chat open")
		app.send(MOD, "close")
		test.equal(app.text(MOD), "Shortcuts")
	end,

	["clicking a shortcut suggests into Simple and closes the popover"] = function(test: PluginTest)
		local app = test.open "simple"
		app.topic("simple/chats", { current = "c1", titles = { c1 = "Fix login" }, heard = 0 })
		app.send(MOD, "toggle")
		test.has(app.text(MOD), 'Inserts into "Fix login"')
		-- Pick "Fix CI" (id 2).
		app.send(MOD, { pick = 2 })
		test.equal(app.state(MOD).open, false)
		test.equal(app.state(MOD).error, nil)
		local suggested = app.state("shell").suggested
		test.equal(suggested.by, "prompt-shortcuts")
		test.has(suggested.text, "Check failing CI checks")
	end,

	["panel-chat open shows main chat destination and works when no chat is open"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("chat", {
			available = true,
			chats = {
				{ id = "c1", owner = "shell", agent = "claude", status = "live", view = { title = "Main chat", status = "idle" } },
				{ id = "p1", owner = "shell", agent = "claude", status = "live", view = { title = "Panel chat", status = "idle" } },
			},
		})
		app.topic("simple/chats", { current = "c1", titles = { c1 = "Main chat" }, heard = 0 })
		app.topic("shell/panel-chat", "p1")
		app.send(MOD, "toggle")
		-- app:suggest routes to Simple's main chat (closing any app panel), never the panel chat.
		test.has(app.text(MOD), 'Inserts into "Main chat" (switches to chat)')
		test.lacks(app.text(MOD), "Panel chat")
		-- Clearing panel chat returns to the normal main-chat footer.
		app.topic("shell/panel-chat", false)
		test.has(app.text(MOD), 'Inserts into "Main chat" — you send')
		-- Clearing both still allows inserting into a new chat without crashing.
		app.topic("simple/chats", { current = nil, titles = {}, heard = 1 })
		test.has(app.text(MOD), "No chat open")
		app.send(MOD, { pick = 1 })
		test.equal(app.state(MOD).open, false)
		test.has(app.state("shell").suggested.text, "Commit, push, and create a PR")
	end,

	["inline form validates, adds, edits, and deletes shortcuts"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send(MOD, "toggle")
		app.send(MOD, "start_add")
		test.has(app.text(MOD), "New shortcut")
		-- Empty submission is rejected with an inline error.
		app.send(MOD, "save_form")
		test.has(app.text(MOD), "Title cannot be empty")
		-- Over-limit prompt body is rejected.
		app.send(MOD, { field = "title", value = "Too long" })
		app.send(MOD, { field = "body", value = string.rep("a", 501) })
		app.send(MOD, "save_form")
		test.has(app.text(MOD), "at most 500 characters")
		-- Too many lines are rejected.
		app.send(MOD, { field = "body", value = "1\n2\n3\n4\n5\n6\n7\n8\n9" })
		app.send(MOD, "save_form")
		test.has(app.text(MOD), "at most 8 lines")
		-- Control characters (tabs) are rejected.
		app.send(MOD, { field = "body", value = "Run\ttests" })
		app.send(MOD, "save_form")
		test.has(app.text(MOD), "control or invisible character")
		-- Valid shortcut saves and can be picked.
		app.send(MOD, { field = "title", value = "  Bench perf  " })
		app.send(MOD, { field = "body", value = "  Run just tabbench and compare against 8.33 ms.  " })
		app.send(MOD, "save_form")
		test.has(app.text(MOD), "Bench perf")
		local added_id = app.state(MOD).last
		-- Edit the new shortcut.
		app.send(MOD, { start_edit = added_id })
		test.has(app.text(MOD), "Edit shortcut")
		app.send(MOD, { field = "title", value = "Perf check" })
		app.send(MOD, { field = "body", value = "Run tabbench and report median frame time." })
		app.send(MOD, "save_form")
		test.has(app.text(MOD), "Perf check")
		test.lacks(app.text(MOD), "Bench perf")
		-- Pick edited shortcut and confirm its updated body goes to Simple.
		app.send(MOD, { pick = added_id })
		test.equal(app.state("shell").suggested.text, "Run tabbench and report median frame time.")
		-- Delete edited shortcut.
		app.send(MOD, "toggle")
		app.send(MOD, { delete = added_id })
		test.lacks(app.text(MOD), "Perf check")
	end,

	["deleting all shortcuts shows empty state and restore defaults brings them back"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send(MOD, "toggle")
		local initial = #app.state(MOD).shortcuts
		test.equal(initial > 0, true)
		local ids = {}
		for _, item in app.state(MOD).shortcuts do
			table.insert(ids, item.id)
		end
		for _, id in ids do
			app.send(MOD, { delete = id })
		end
		test.equal(#app.state(MOD).shortcuts, 0)
		test.equal(app.state(MOD).seeded, true)
		local empty = app.text(MOD)
		test.has(empty, "No shortcuts yet.")
		test.has(empty, "Restore defaults")
		app.send(MOD, "restore_defaults")
		test.equal(#app.state(MOD).shortcuts, initial)
		test.has(app.text(MOD), "Commit")
		test.has(app.text(MOD), "Security review")
	end,

	["refusal when chats.suggest is off shows a clear note and never crashes"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send(MOD, "toggle")
		-- Simulate the host refusing `app:suggest` because `chats.suggest` was turned off.
		app.send(MOD, {
			suggested = 1,
			ok = false,
			error = "the user did not allow it: list `chats.suggest` in the package's moonframe.toml",
		})
		test.equal(app.state(MOD).open, true)
		test.has(app.text(MOD), 'Permission "chats.suggest" is off')
		app.send(MOD, "clear_error")
		test.lacks(app.text(MOD), 'Permission "chats.suggest" is off')
	end,

	["starter app without a chat box refuses cleanly without crashing"] = function(test: PluginTest)
		local app = test.open "moonframe"
		app.send(MOD, "toggle")
		app.send(MOD, { pick = 1 })
		test.equal(app.state(MOD).open, true)
		test.has(app.text(MOD), "No chat message box is open in this app.")
	end,

	["guarded mod blocks messages from other mods"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send(MOD, "toggle")
		local count = #app.state(MOD).shortcuts
		app.send(MOD, { delete = 1 }, "other-mod")
		test.equal(#app.state(MOD).shortcuts, count)
	end,

	["cancelling forms and multiline prompts work cleanly"] = function(test: PluginTest)
		local app = test.open "simple"
		app.send(MOD, "toggle")
		-- Cancel an edit without changing the saved shortcut.
		app.send(MOD, { start_edit = 1 })
		app.send(MOD, { field = "title", value = "Discarded" })
		app.send(MOD, "cancel_form")
		test.equal(app.state(MOD).mode, "list")
		test.has(app.text(MOD), "Commit")
		test.lacks(app.text(MOD), "Discarded")
		-- Add a multiline prompt with CRLF; normalized newlines are preserved when suggested.
		app.send(MOD, "start_add")
		app.send(MOD, { field = "title", value = "Two steps" })
		app.send(MOD, { field = "body", value = "Step one.\r\nStep two." })
		app.send(MOD, "save_form")
		local added_id = app.state(MOD).last
		-- Deleting the shortcut being edited resets back to the list view.
		app.send(MOD, { start_edit = added_id })
		app.send(MOD, { delete = added_id })
		test.equal(app.state(MOD).mode, "list")
		test.lacks(app.text(MOD), "Two steps")
		-- Re-add and verify the suggested text keeps clean LF newlines.
		app.send(MOD, "start_add")
		app.send(MOD, { field = "title", value = "Two steps" })
		app.send(MOD, { field = "body", value = "Step one.\r\nStep two." })
		app.send(MOD, "save_form")
		app.send(MOD, { pick = app.state(MOD).last })
		test.equal(app.state("shell").suggested.text, "Step one.\nStep two.")
	end,
}
