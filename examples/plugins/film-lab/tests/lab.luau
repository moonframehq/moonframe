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
		{ index = 18, name = "Sunset.jpg", thumb = "one.jpg", notes = { rating = 2 } },
		{ index = 24, name = "Morning.jpg", thumb = "two.jpg", notes = { rating = 0 } },
	},
	page = 2, pages = 3, total = 45, selected = 18, query = "", stars = 0, location = false,
}

return {
	["browsing is grant bound and page changes clear the batch"] = function(test: PluginTest)
		local app = open(test)
		app.send(id, "folder")
		test.equal(app.sent("photo"), { { action = "panel", kind = "folder" } })
		app.answer("photo", { panel = "folder", token = "a" }, id)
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
		test.equal(app.sent("photo"), { { action = "select", index = 24 } })
	end,
	["a batch freezes the marked indices and cancellation targets the job"] = function(test: PluginTest)
		local app = open(test)
		app.answer("photo", { photo = photo, library = library }, id)
		app.send(id, { mark = 24 })
		app.send(id, "batch")
		test.equal(app.sent("photo"), { { action = "panel", kind = "batch" } })
		app.answer("photo", { panel = "batch", token = "b" }, id)
		app.send(id, { picked = "batch", token = "b", path = "/tmp/prints" })
		test.equal(app.sent("photo"), { { action = "batch", path = "/tmp/prints", token = "b", indices = { 24 } } })
		app.answer("photo", { started = true, job = { done = false, total = 1, items = {} } }, id)
		app.send(id, "cancel")
		test.equal(app.sent("photo"), { { action = "cancel" } })
	end,
	["a single track click requests a settled preview"] = function(test: PluginTest)
		local app = open(test)
		app.answer("photo", { photo = photo }, id)
		app.send(id, { adjust = "grain", value = 42, phase = "down" })
		local sent = app.sent("photo")[1]
		test.equal(sent.draft, nil)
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
