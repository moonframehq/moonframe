local SHOWN = "video-studio#shown"

local function open(test: PluginTest)
	local app = test.open "simple"
	app.host("edit", { document = { name = "Global" } })
	test.equal(#app.sent("edit"), 0)
	app.send("shell", { activity = "video-studio" })
	test.equal(app.sent("edit"), { { watch = true } })
	test.lacks(app.text(SHOWN), "Global")
	app.answer("edit", { project = {
		document = {
			name = "Sunrise", fps = 25, width = 1920, height = 1080,
			media = { m = { path = "/private/take.mov", duration = 3.17, video = true, audio = true } },
			tracks = {
				{ id = "V1", name = "Camera", kind = "video", clips = {} },
				{ id = "A1", name = "Voice", kind = "audio", clips = {} },
			},
		},
		playhead = 0, duration = 0, selected = {}, revision = 1,
	} }, SHOWN)
	test.has(app.text(SHOWN), "Sunrise")
	return app
end

return {
	["a dirty project requires confirmation before replacement"] = function(test: PluginTest)
		local app = open(test)
		app.answer("edit", { project = {
			document_json = { '{"tracks":[]}' }, playhead = 0, duration = 0, dirty = true,
		} }, SHOWN)
		test.has(app.text(SHOWN), "Large project")
		app.send(SHOWN, "new")
		test.has(app.text(SHOWN), "Discard unsaved changes?")
		app.send(SHOWN, "cancel")
		test.equal(#app.sent("edit"), 0)
		app.send(SHOWN, "open")
		app.send(SHOWN, "discard")
		test.equal(app.sent("edit"), { { panel = "open" } })
	end,

	["track creation and captions are native edit operations"] = function(test: PluginTest)
		local app = open(test)
		app.send(SHOWN, { menu = "tracks" })
		app.send(SHOWN, { addTrack = "caption" })
		test.equal(app.sent("edit")[1].apply, { op = "add_track", track = { id = "", kind = "caption", name = "caption" } })
		app.answer("edit", { project = {
			document = { name = "Sunrise", tracks = { { id = "CC", kind = "caption", name = "Captions", clips = {} } } },
			playhead = 1, duration = 0, selected = {}, revision = 2,
		} }, SHOWN)
		app.send(SHOWN, { msg = "words", value = "At dawn" })
		app.send(SHOWN, { lettering = "caption" })
		test.equal(app.sent("edit")[1].apply, {
			op = "insert", track = "CC", clip = { id = "", start = 1, duration = 3, text = "At dawn" },
		})
	end,

	["one append links the picture and sound in one undo step"] = function(test: PluginTest)
		local app = open(test)
		app.send(SHOWN, { append = "m" })
		local ops = app.sent("edit")[1].apply
		test.equal(ops[1].track, "V1")
		test.equal(ops[2].track, "A1")
		test.equal(ops[1].clip.duration, 3.16)
		test.equal(ops[1].clip.link, ops[2].clip.link)
		app.send(SHOWN, { destination = "A1" })
		app.send(SHOWN, { append = "m" })
		test.equal(app.sent("edit")[1].apply, {
			{ op = "insert", track = "A1", clip = { id = "", media = "m", start = 0, ["in"] = 0, duration = 3.16 } },
		})
		test.equal(#app.sent("media"), 0)
	end,

	["a cancelled picker and stale replies cannot save"] = function(test: PluginTest)
		local app = open(test)
		app.send(SHOWN, "save")
		test.equal(app.sent("edit"), { { panel = "save" } })
		app.answer("edit", { panel = "save", token = "single-use" }, SHOWN)
		app.send(SHOWN, { picked = "save", token = "single-use", cancelled = true })
		app.send(SHOWN, { picked = "save", token = "single-use", path = "/private/foo.json" })
		test.equal(#app.sent("edit"), 0)
		app.send("shell", { activity = false })
		app.send("shell", { activity = "video-studio" })
		test.equal(app.sent("edit"), { { watch = true } })
		test.lacks(app.text(SHOWN), "Sunrise")
	end,
}
