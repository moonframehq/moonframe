local id = "film-lab#shown"

local function open(test: PluginTest)
	local app = test.open "simple"
	test.equal(#app.sent("photo"), 0)
	app.send("shell", { activity = "film-lab" })
	test.equal(app.sent("photo"), { { action = "watch" } })
	app.answer("photo", { empty = true }, id)
	test.has(app.text(id), "Open photo")
	return app
end

local photo = {
	name = "Sunset.jpg", width = 4000, height = 3000, preview = "view.jpg", original = "before.jpg",
	swatches = { "p.jpg", "v.jpg", "s.jpg" },
	recipe = { stock = "portra", grain = 20, exposure = 0, contrast = 0 },
}

local library = {
	entries = {
		{ index = 18, id = "one", name = "Sunset.jpg", thumb = "one.jpg", notes = { rating = 2 } },
		{ index = 24, id = "two", name = "Morning.jpg", thumb = "two.jpg", notes = { rating = 0 } },
	},
	page = 2, pages = 3, total = 45, selected = 18, query = "", stars = 0, location = false,
}

return {
	["crop anchors position both axes using the slider value"] = function(test: PluginTest)
		local app = open(test)
		local cropped: any = table.clone(photo)
		cropped.recipe = table.clone(photo.recipe)
		cropped.recipe.crop = { 0.25, 0.125, 0.5, 0.75 }
		app.answer("photo", { photo = cropped }, id)
		app.send(id, { anchor = "x", value = 75, phase = "up" })
		local horizontal = app.sent("photo")[1]
		test.equal(horizontal.recipe.crop, { 0.375, 0.125, 0.5, 0.75 })
		cropped.recipe = horizontal.recipe
		app.answer("photo", { photo = cropped }, id)
		app.send(id, { anchor = "y", value = 25, phase = "up" })
		test.equal(app.sent("photo")[1].recipe.crop, { 0.375, 0.0625, 0.5, 0.75 })
	end,
	["navigation ignores superseded replies and drops replaced marks"] = function(test: PluginTest)
		local app = open(test)
		app.answer("photo", { photo = photo, library = library }, id)
		app.send(id, { mark = 24 })
		app.send(id, "next")
		app.send(id, "previous")
		test.equal(app.sent("photo")[2], { action = "select", index = 18, generation = 2 })
		app.answer("photo", { generation = 1, problem = "Stale" }, id)
		app.send(id, "save")
		test.equal(#app.sent("photo"), 0)
		local changed: any = table.clone(library)
		changed.entries = { library.entries[1], { index = 24, id = "new", name = "Replaced", notes = { rating = 0 } } }
		app.answer("photo", { generation = 2, photo = photo, library = changed }, id)
		test.has(app.text(id), "Mark page")
	end,
	["a loupe tracks panning while a still is available"] = function(test: PluginTest)
		local app = open(test)
		local still: any = table.clone(photo)
		still.ring = "test-frame"
		app.answer("photo", { photo = still }, id)
		app.send(id, "loupe")
		test.equal(app.sent("photo"), { { action = "inspect", center = { 0.5, 0.5 } } })
		app.send(id, { msg = "view", zoom = 2, center = { 0.2, 0.6 } })
		still.loupe = "detail.jpg"
		app.answer("photo", { photo = still }, id)
		test.equal(app.sent("photo"), { { action = "inspect", center = { 0.2, 0.6 } } })
	end,
	["zoomed drags settle exactly once"] = function(test: PluginTest)
		local app = open(test)
		app.answer("photo", { photo = photo }, id)
		app.send(id, { msg = "view", zoom = 2 })
		for i, phase in { "down", "move", "move", "up" } do
			app.send(id, { adjust = "grain", value = 30 + i, phase = phase })
			local sent = app.sent("photo")[1]
			test.equal(sent.draft, if phase == "up" then nil else true)
			test.equal(sent.zoomed, sent.draft)
			app.answer("photo", { photo = photo }, id)
		end
	end,
	["browsing is grant bound and page changes clear the batch"] = function(test: PluginTest)
		local app = open(test)
		app.send(id, "folder")
		test.equal(app.sent("photo"), { { action = "panel", kind = "folder" } })
		app.answer("photo", { panel = "folder", token = "a" }, id)
		app.answer("photo", { tile_problem = "Busy" }, id)
		app.send(id, { picked = "folder", token = "a", paths = { "/tmp/roll" } })
		test.equal(app.sent("photo"), { { action = "folder", token = "a", path = "/tmp/roll" } })
		app.answer("photo", { indexing = true }, id)
		app.answer("photo", { empty = true, library = library }, id)
		test.has(app.text(id), "Sunset.jpg")
		app.send(id, { mark = 24 })
		test.has(app.text(id), "Export marked")
		app.send(id, { action = "page", page = 3 })
		test.equal(app.sent("photo"), { { action = "page", page = 3 } })
		app.answer("photo", { empty = true, library = library }, id)
		test.has(app.text(id), "Mark page")
	end,
	["late thumbnails never replace the current edit or cancel a queued change"] = function(test: PluginTest)
		local app = open(test)
		app.answer("photo", { photo = photo, library = library }, id)
		app.send(id, { adjust = "halo", value = 15, phase = "move" })
		test.equal(app.sent("photo")[1].draft, true)
		app.answer("photo", { tiles = library }, id)
		app.answer("photo", { tile_problem = "Busy" }, id)
		app.send(id, { adjust = "halo", value = 22, phase = "up" })
		test.equal(#app.sent("photo"), 0)
		app.answer("photo", { photo = photo, library = library }, id)
		local final = app.sent("photo")[1]
		test.equal(final.recipe.halo, 22)
		test.equal(final.draft, nil)
	end,
	["review, rate and navigate the selected photo"] = function(test: PluginTest)
		local app = open(test)
		app.answer("photo", { photo = photo, library = library }, id)
		app.send(id, { field = "changes", value = '{"contrast":12}' })
		app.send(id, "review")
		test.equal(app.sent("photo"), { { action = "review", text = '{"contrast":12}' } })
		local preview: any = table.clone(photo)
		preview.proposal = { preview = "new.jpg", recipe = '{"contrast":12}' }
		app.answer("photo", { photo = preview, library = library }, id)
		test.has(app.text(id), "Apply to this photo")
		app.send(id, { action = "decide", accept = false })
		test.equal(app.sent("photo"), { { action = "decide", accept = false } })
		app.answer("photo", { photo = photo, library = library }, id)
		app.send(id, { rating = 4 })
		test.equal(app.sent("photo"), { { action = "organize", tags = "", album = "", rating = 4 } })
		app.answer("photo", { photo = photo, library = library }, id)
		app.send(id, "next")
		test.equal(app.sent("photo"), { { action = "select", index = 24, generation = 1 } })
	end,
	["a batch freezes the marked indices and cancellation targets the job"] = function(test: PluginTest)
		local app = open(test)
		app.answer("photo", { photo = photo, library = library }, id)
		app.send(id, { mark = 24 })
		app.send(id, "batch")
		test.equal(app.sent("photo"), { { action = "panel", kind = "batch" } })
		app.answer("photo", { panel = "batch", token = "b" }, id)
		app.send(id, { picked = "batch", token = "b", path = "/tmp/prints" })
		test.equal(app.sent("photo"), { { action = "batch", path = "/tmp/prints", token = "b", indices = { { index = 24, id = "two" } } } })
		app.answer("photo", { started = true, job = { done = false, total = 1, items = {} } }, id)
		app.send(id, "cancel")
		test.equal(app.sent("photo"), { { action = "cancel" } })
	end,
	["a single track click requests a settled preview"] = function(test: PluginTest)
		local app = open(test)
		app.answer("photo", { photo = photo }, id)
		app.send(id, { adjust = "grain", value = 42, phase = "down" })
		local sent = app.sent("photo")[1]
		test.equal(sent.draft, true)
		app.send(id, { adjust = "grain", value = 42, phase = "up" })
		app.answer("photo", { photo = photo }, id)
		test.equal(app.sent("photo")[1].draft, nil)
		test.equal(sent.recipe.grain, 42)
	end,
	["release refines an unchanged drag value"] = function(test: PluginTest)
		local app = open(test)
		app.answer("photo", { photo = photo }, id)
		app.send(id, { adjust = "exposure", value = 1.2, phase = "move" })
		test.equal(app.sent("photo")[1].draft, true)
		app.send(id, { adjust = "exposure", value = 1.2, phase = "up" })
		test.equal(#app.sent("photo"), 0)
		app.answer("photo", { photo = photo }, id)
		local final = app.sent("photo")[1]
		test.equal(final.draft, nil)
		test.equal(final.recipe.exposure, 1.2)
	end,
	["a cancelled picker cannot authorize a stale reply"] = function(test: PluginTest)
		local app = open(test)
		app.send(id, "open")
		test.equal(app.sent("photo"), { { action = "panel", kind = "open" } })
		app.answer("photo", { panel = "open", token = "token" }, id)
		app.send(id, { picked = "open", token = "token", cancelled = true })
		app.send(id, { picked = "open", token = "token", paths = { "/tmp/late.jpg" } })
		test.equal(#app.sent("photo"), 0)
	end,
	["a drag keeps only the latest adjustment and exports the committed recipe"] = function(test: PluginTest)
		local app = open(test)
		app.send(id, "open")
		app.sent("photo")
		app.answer("photo", { panel = "open", token = "abc" }, id)
		app.send(id, { picked = "open", token = "abc", paths = { "/tmp/photo.jpg" } })
		test.equal(app.sent("photo"), { { action = "open", token = "abc", path = "/tmp/photo.jpg" } })
		app.answer("photo", { photo = photo }, id)
		test.has(app.text(id), "Velvia 100")
		app.send(id, { stock = "velvia" })
		test.equal(app.sent("photo")[1].recipe.stock, "velvia")
		app.send(id, { adjust = "contrast", value = 5 })
		app.send(id, { adjust = "contrast", value = 15 })
		app.send(id, "save")
		test.equal(#app.sent("photo"), 0)
		app.answer("photo", { photo = photo }, id)
		test.equal(app.sent("photo"), { { action = "develop", recipe = { stock = "velvia", contrast = 15, grain = 20, exposure = 0 } } })
		app.answer("photo", { photo = photo }, id)
		app.send(id, "compare")
		test.has(app.text(id), "Show edit")
		app.send(id, "save")
		test.equal(app.sent("photo"), { { action = "panel", kind = "save" } })
		app.answer("photo", { panel = "save", token = "export" }, id)
		app.send(id, { picked = "save", token = "export", path = "/tmp/out.png" })
		test.equal(app.sent("photo"), { { action = "save", path = "/tmp/out.png", token = "export" } })
	end,
}
