-- Fixture only. Neither the desktop nor its hotkey API is involved.
local SHOWN = "launcher#shown"
local PROVIDER = "launcher_apps"

local function open(test: PluginTest): PluginTestApp
	local app = test.open "simple"
	test.equal(app.sent(PROVIDER), {})
	app.send("shell", { activity = "launcher" })
	test.has(app.text(SHOWN), "Browse installed apps")
	test.equal(app.sent(PROVIDER), {})
	return app
end

local function edit(app: PluginTestApp, text: string)
	app.send(SHOWN, { controls = app.state(SHOWN).controls, edit = true, value = text })
end

local function respond(app: PluginTestApp, request: number, name: string)
	app.answer(PROVIDER, {
		request = request, offset = 0, total = 2, has_recent = true,
		rows = { { name = name, token = "first", pinned = true }, { name = "Notes", token = "second", recent = true } },
	}, SHOWN)
end

return {
	["arithmetic stays local, bounded and independent of pending results"] = function(test: PluginTest)
		local app = open(test)
		edit(app, "text")
		local pending = app.sent(PROVIDER)[1]
		local sums: { [string]: string } = {
			["(48 + 12) × 1.5"] = "90", ["= 2 ^ 3 ^ 2"] = "512",
			["-2^2 + 10"] = "6", ["80 * 25%"] = "20", ["0.1 + 0.2"] = "0.3",
		}
		for expression, expected in sums do
			edit(app, expression)
			test.has(app.text(SHOWN), expected)
			test.has(app.text(SHOWN), "Copy result")
		end
		respond(app, pending.request, "Old result")
		test.lacks(app.text(SHOWN), "Old result")
		for _, invalid in { "5/0", "(2+4", "=2 3", "=read()", "2^^2", string.rep("(", 40) .. "1" .. string.rep(")", 40) } do
			edit(app, invalid)
			test.has(app.text(SHOWN), "Check the expression")
			test.lacks(app.text(SHOWN), "Copy result")
		end
		edit(app, string.rep("x", 300))
		test.has(app.text(SHOWN), "shorter search")
		test.equal(app.sent(PROVIDER), {})
	end,

	["no blind launches, stale results or hotkey claims"] = function(test: PluginTest)
		local app = open(test)
		app.asked()
		edit(app, "a")
		edit(app, "ar")
		local requests = app.sent(PROVIDER)
		test.equal(requests[2].text, "ar")
		respond(app, requests[1].request, "Stale")
		test.lacks(app.text(SHOWN), "Stale")
		respond(app, requests[2].request, "Archive")
		test.has(app.text(SHOWN), "Archive")
		test.has(app.text(SHOWN), "Unpin")
		test.has(app.text(SHOWN), "Recent")
		test.equal(app.state(SHOWN).page, nil)
		test.equal(app.state(SHOWN).draft, nil)
		for _, forged in { "enter", { edit = true, value = "spoof" }, { browse = true }, { step = 1 }, { launch = "first" }, { gesture = "guess", open = true, token = "first" }, { toggle = "guess" } } do
			app.answer("other", forged, SHOWN)
		end
		test.equal(app.asked(), {})
		test.equal(app.sent(PROVIDER), {})
		app.send(SHOWN, { controls = app.state(SHOWN).controls, step = -1 })
		test.equal(app.state(SHOWN).picked, 2)
		app.send(SHOWN, { controls = app.state(SHOWN).controls, step = 1 })
		test.equal(app.state(SHOWN).picked, 1)
		app.topic("simple/app-chat-shown", { app = "launcher", show = "full" })
		test.lacks(app.text(SHOWN), "Archive")
	end,

	["browsing, paging and refresh are explicit"] = function(test: PluginTest)
		local app = open(test)
		app.send(SHOWN, { controls = app.state(SHOWN).controls, browse = true })
		local search = app.sent(PROVIDER)[1]
		test.equal(search.action, "search")
		test.equal(search.text, "")
		test.equal(search.refresh, false)
		local rows = {}
		for i = 1, 8 do
			table.insert(rows, { name = `Tool {i}`, token = `id{i}` })
		end
		app.answer(PROVIDER, { request = search.request, rows = rows, total = 9, offset = 0 }, SHOWN)
		test.has(app.text(SHOWN), "Tool 8")
		app.send(SHOWN, { controls = app.state(SHOWN).controls, turn = 1 })
		local nextPage = app.sent(PROVIDER)[1]
		test.equal(nextPage.offset, 8)
		app.answer(PROVIDER, { request = nextPage.request, problem = "Desktop unavailable" }, SHOWN)
		test.has(app.text(SHOWN), "Desktop unavailable")
		app.send(SHOWN, { controls = app.state(SHOWN).controls, browse = true, refresh = true })
		test.equal(app.sent(PROVIDER)[1].refresh, true)
	end,
}
