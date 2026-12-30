local SHOWN = "studio#shown"
local NAV = "studio#navigation"
local TOPBAR = "studio#topbar"

local function open_studio(test: PluginTest)
	local app = test.open "simple"
	app.send("shell", { activity = "studio" })
	local sent = app.sent("collections")
	test.equal(sent[1], { watch = true })
	return app
end

return {
	["opening studio mounts own navigation, own topbar, and film workshop"] = function(test: PluginTest)
		local app = open_studio(test)
		test.has(app.text(NAV), "Studio")
		test.has(app.text(NAV), "Director")
		test.has(app.text(NAV), "Editor")
		test.has(app.text(TOPBAR), "Film Workshop")
		test.has(app.text(SHOWN), "Pick a video file to start reviewing")
	end,

	["topbar tabs switch the active surface and add or close tabs"] = function(test: PluginTest)
		local app = open_studio(test)
		app.send(TOPBAR, { tab_pick = "studio" })
		test.has(app.text(SHOWN), "Studio Workspace")
		app.send(TOPBAR, "tab_new")
		test.has(app.text(TOPBAR), "Cut 3")
		app.send(TOPBAR, { tab_close = "workshop-3" })
		test.lacks(app.text(TOPBAR), "Cut 3")
	end,

	["collections sync projects, beats, and comments across navigation and workshop"] = function(test: PluginTest)
		local app = open_studio(test)
		local items = {
			{ id = "p1", kind = "project", title = "JD · Film", status = "active", data = { icon = "film" } },
			{ id = "p2", kind = "project", title = "Other Cut", status = "active", data = { icon = "film" } },
			{ id = "b02", kind = "beat", parent = "p1", title = "B02 - The embrace", data = { from = 44 } },
			{ id = "b99", kind = "beat", parent = "p2", title = "B99 - Different project", data = { from = 12 } },
			{ id = "c1", kind = "comment", parent = "p1", title = "Tighten the cut-in", status = "open", data = { at = 44.2, timecode = "0:44", frame = 1061 } },
			{ id = "c99", kind = "comment", parent = "p2", title = "Other project note", status = "open", data = { at = 12.0, timecode = "0:12", frame = 288 } },
		}
		app.answer("collections", { collections = { namespace = "studio", revision = 1, items = items } }, NAV)
		app.answer("collections", { collections = { namespace = "studio", revision = 1, items = items } }, SHOWN)
		test.has(app.text(NAV), "JD · Film")
		app.send(NAV, { nav_project = "p1" })
		test.has(app.text(SHOWN), "Beats (1)")
		test.has(app.text(SHOWN), "Comments (1)")

		app.send(SHOWN, { subview = "beats" })
		test.has(app.text(SHOWN), "B02 - The embrace")
		test.lacks(app.text(SHOWN), "B99 - Different project")
		app.send(SHOWN, { msg = "beat_title", value = "B03 - Pull back" })
		app.send(SHOWN, { msg = "beat_from", value = "62" })
		app.send(SHOWN, "add_beat")
		local puts = app.sent("collections")
		test.equal(puts[1].put.kind, "beat")
		test.equal(puts[1].put.parent, "p1")
		test.equal(puts[1].put.title, "B03 - Pull back")
		test.equal(puts[1].put.data.from, 62)

		app.send(SHOWN, { subview = "comments" })
		test.has(app.text(SHOWN), "Tighten the cut-in")
		test.lacks(app.text(SHOWN), "Other project note")
		app.send(SHOWN, { toggle_comment = "c1", status = "resolved" })
		local patches = app.sent("collections")
		test.equal(patches[1].patch, { id = "c1", status = "resolved" })

		-- Explicit user-initiated grant & revoke for a Studio chat window.
		app.send(SHOWN, { share_records = "window-7" })
		test.equal(app.sent("collections")[1], { grant = { chat = "window-7" } })
		app.answer("collections", { collections = { ok = true, granted = "studio", chat = "window-7" } }, SHOWN)
		app.send(SHOWN, { unshare_records = "window-7" })
		test.equal(app.sent("collections")[1], { revoke = "window-7" })
	end,

	["navigation persona click and editorial review callbacks drive app-chat and live pins"] = function(test: PluginTest)
		local app = open_studio(test)
		app.send(NAV, { nav_agent = "editor" })
		local editor_chat = "shell/app-chat#app-chat/agent-chat#talk-app-studio-editor-1"
		test.has(app.text(editor_chat), "Editor")
		test.has(app.text(editor_chat), "Pacing, cuts, rhythm, and shot assembly")
		test.has(app.text(SHOWN), "Editor open")

		app.send(SHOWN, { msg = "moment", at = 44.2, frame = 1063, fps = 24, timecode = "0:44", marker = { id = "b02", label = "B02 - The embrace", from = 44 } })
		test.has(app.text(editor_chat), "Film · 0:44 · B02 - The embrace")

		app.send(SHOWN, { msg = "comment", at = 44.2, frame = 1063, timecode = "0:44", note = "Hold two frames longer" })
		local saved = app.sent("collections")
		test.equal(saved[1].put.kind, "comment")
		test.equal(saved[1].put.title, "Hold two frames longer")
		local director_chat = "shell/app-chat#app-chat/agent-chat#talk-app-studio-director-1"
		test.has(app.text(director_chat), "Director")
		test.has(app.text(director_chat), "Note · 0:44")
	end,
}
