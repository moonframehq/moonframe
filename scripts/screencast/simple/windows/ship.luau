-- A release, as the film asks for it: several agents do their part of it at
-- once, and the last button is the user's. The work is made up.
local checkbox = use "checkbox"
local pill = use "pill"

local FIXES = {
	{ id = "login", title = "Login fix", says = "+48 −12 in 3 files" },
	{ id = "sync", title = "Offline sync", says = "+210 −64 in 9 files" },
	{ id = "photos", title = "Photo upload", says = "+96 −31 in 4 files" },
}
local TESTS = {
	{ id = "upgrade", title = "Upgrade from 1.9" },
	{ id = "offline", title = "Work with no network" },
	{ id = "photos", title = "Send 200 photos" },
	{ id = "slow", title = "Start on an old Mac" },
}
local NOTES = {
	{ id = "new", title = "New" },
	{ id = "better", title = "Better" },
	{ id = "fixed", title = "Fixed" },
}
local ALL = #FIXES + #TESTS + #NOTES
local WIDE = 232

local function lane(title, icon, color, done, of, rows)
	local all = { class = "ship-lane", width = WIDE,
		ui.row { align = "center", gap = "small",
			ui.icon { icon, size = 18, style = { color = color } },
			ui.text { title, size = "large", weight = "semibold" },
			ui.spacer(),
			ui.text { `{done} of {of}`, tone = "muted" } } }
	table.move(rows, 1, #rows, #all + 1, all)
	return ui.column(all)
end

return mod {
	tab = { title = "Ship 2.0", icon = "rocket", props = { app = true, chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".ship-lane"] = { background = "card", radius = 14, border = "all", padding = 16, gap = 14 },
		[".ship-item"] = { radius = 10, background = "muted-foreground/8", padding = 11, gap = 9 },
		[".ship-small"] = { radius = 8, padding = { 5, 0 }, background = "#a78bfa/22", color = "#a78bfa", weight = "medium", size = "small" },
		[".ship-done"] = { radius = 8, padding = { 5, 0 }, color = "#34d399", weight = "medium", size = "small" },
		[".ship-field"] = { radius = 8, border = "all", padding = 9, height = 62 },
		[".ship-go"] = { radius = 11, padding = { 11, 26 }, background = "muted-foreground/14", color = "muted-foreground", weight = "semibold", size = "large", transition = "400ms ease-out" },
		[".ship-go:ready"] = { background = "#22c55e", color = "#ffffff" },
	},
	init = function(previous)
		return previous or { fixes = {}, tests = {}, notes = {}, out = false }
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.approve then
			state.fixes[msg.approve] = true
		elseif msg.test then
			state.tests[msg.test] = not state.tests[msg.test]
		elseif msg.note then
			state.notes[msg.note] = msg.value
		elseif msg.ship then
			state.out = true
		end
	end,
	view = function(state)
		local fixes, tests, notes = {}, {}, {}
		local fixed, tested, noted = 0, 0, 0
		for _, item in FIXES do
			local done = state.fixes[item.id]
			fixed += if done then 1 else 0
			table.insert(fixes, ui.column { key = item.id, class = "ship-item",
				ui.text { item.title, weight = "semibold" },
				ui.text { item.says, size = "small", tone = "muted" },
				if done
					then ui.row { class = "ship-done", justify = "center", align = "center", gap = "small", ui.icon { "check", size = 14 }, "Approved" }
					else ui.row { class = "ship-small", justify = "center", msg = { approve = item.id }, tooltip = `Approve {item.title}`, "Approve" } })
		end
		for _, item in TESTS do
			local done = state.tests[item.id] == true
			tested += if done then 1 else 0
			table.insert(tests, ui.row { key = item.id, class = "ship-item", align = "center",
				checkbox { label = item.title, checked = done, msg = { test = item.id } } })
		end
		for _, item in NOTES do
			local text = state.notes[item.id] or ""
			noted += if text ~= "" then 1 else 0
			table.insert(notes, ui.column { key = item.id, gap = "small",
				ui.text { item.title, weight = "medium" },
				ui.input { id = `note-{item.id}`, class = "ship-field", multiline = true, value = text,
					placeholder = "Nothing yet", change = { note = item.id } } })
		end
		local done = fixed + tested + noted
		local ready = done == ALL
		local go = if state.out then "Shipped" else "Ship it"
		return ui.column { grow = true, scroll = true, align = "center", style = { padding = { 34, 16 } },
			ui.column { width = 3 * WIDE + 32, style = { gap = 22 },
				ui.row { align = "center", style = { gap = 14 },
					ui.column { gap = "none",
						ui.text { "Ship 2.0", size = "headline", weight = "semibold" },
						ui.text { if state.out then "Live just now" elseif ready then "Everything is done" else `{done} of {ALL} done`, tone = "muted" } },
					ui.spacer(),
					if state.out then pill { label = "Live", icon = "rocket", tone = "success", size = "normal" } else nil,
					ui.row { class = "ship-go", state = if ready then "ready" else nil, align = "center", justify = "center",
						msg = if ready and not state.out then { ship = true } else nil, go } },
				ui.row { align = "start", style = { gap = 16 },
					lane("Code", "git-pull-request", "#a78bfa", fixed, #FIXES, fixes),
					lane("Tests", "flask-conical", "#38bdf8", tested, #TESTS, tests),
					lane("Release notes", "pencil", "#f59e0b", noted, #NOTES, notes) } } }
	end,
}
