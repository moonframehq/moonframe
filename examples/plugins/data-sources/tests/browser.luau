local ACTIVITY = "data-sources#shown"
local NAME = "data_sources"

local function open(test: PluginTest): PluginTestApp
	local app = test.open "simple"
	test.equal(app.sent(NAME), {})
	app.send("shell", { activity = "data-sources" })
	test.has(app.text(ACTIVITY), "Choose file")
	return app
end

local function page(app: PluginTestApp)
	app.answer(NAME, { page = {
		file = "sales.csv", tables = { "Sales", "Archive" }, table = 1, columns = { "City", "Revenue" },
		projection = { 1, 2 }, rows = { { "Lyon", "9" }, { "Rome", "-4" }, { "Rome", "15" } },
		limit = 25, offset = 0, more = true,
	} }, ACTIVITY)
end

return {
	["the picker must be pending and cancelled picks leave the provider asleep"] = function(test: PluginTest)
		local app = open(test)
		app.send(ACTIVITY, { picked = true, paths = { "/tmp/unexpected.csv" } })
		test.equal(app.sent(NAME), {})
		app.asked()
		app.send(ACTIVITY, "pick")
		local asks = app.asked()
		test.equal(#asks, 1)
		app.send(ACTIVITY, { picked = true, cancelled = true })
		test.equal(app.sent(NAME), {})
		app.send(ACTIVITY, "pick")
		app.send(ACTIVITY, { picked = true, paths = { "/tmp/sales.csv" } })
		test.equal(app.sent(NAME), { { action = "open", path = "/tmp/sales.csv" } })
		app.answer(NAME, { problem = "Bad CSV" }, ACTIVITY)
		test.has(app.text(ACTIVITY), "Bad CSV")
	end,
	["private pages support charts, filtering, projection, paging and refresh"] = function(test: PluginTest)
		local app = open(test)
		app.send(ACTIVITY, "pick")
		app.send(ACTIVITY, { picked = true, paths = { "/tmp/sales.csv" } })
		app.sent(NAME)
		page(app)
		test.has(app.text(ACTIVITY), "Lyon")
		test.equal(app.state(ACTIVITY).page, nil)
		test.equal(app.state(ACTIVITY).path, nil)
		app.send(ACTIVITY, { chart = 2 })
		test.has(app.text(ACTIVITY), "Values on this page")
		test.has(app.text(ACTIVITY), "-4")
		app.send(ACTIVITY, { chart = 1 })
		test.has(app.text(ACTIVITY), "Counts on this page")
		app.send(ACTIVITY, "table")
		app.send(ACTIVITY, "next")
		test.equal(app.sent(NAME), { { action = "page", table = 1, limit = 25, offset = 25, filter = "", projection = { 1, 2 } } })
		page(app)
		app.send(ACTIVITY, { submit = true, value = "Lyon" })
		test.equal(app.sent(NAME)[1].filter, "Lyon")
		page(app)
		app.send(ACTIVITY, { toggle = 2 })
		test.equal(app.sent(NAME)[1].projection, { 1 })
		page(app)
		app.send(ACTIVITY, { source = 2 })
		test.equal(app.sent(NAME)[1].table, 2)
		page(app)
		app.send(ACTIVITY, "refresh")
		test.equal(app.sent(NAME), { { action = "refresh" } })
		page(app)
		app.send(ACTIVITY, "close")
		test.equal(app.sent(NAME), { { action = "close" } })
		app.answer(NAME, { closed = true }, ACTIVITY)
		test.lacks(app.text(ACTIVITY), "Lyon")
		test.has(app.text(ACTIVITY), "Choose file")
	end,
	["the largest page fits in the guarded view"] = function(test: PluginTest)
		local app = open(test)
		app.send(ACTIVITY, "pick")
		app.send(ACTIVITY, { picked = true, paths = { "/tmp/sample.db" } })
		local columns: { string } = {}
		local projection: { number } = {}
		local rows: { any } = {}
		for i = 1, 128 do
			table.insert(columns, `Field {i}`)
		end
		for i = 1, 16 do
			table.insert(projection, i)
		end
		for i = 1, 50 do
			local cells = {}
			for j = 1, 16 do
				table.insert(cells, `Cell {i} by {j}`)
			end
			table.insert(rows, cells)
		end
		app.answer(NAME, { page = {
			file = "sample.db", tables = columns, table = 1, columns = columns, projection = projection,
			rows = rows, limit = 50, offset = 0, more = false,
		} }, ACTIVITY)
		test.has(app.text(ACTIVITY), "Cell 50 by 16")
	end,
}
