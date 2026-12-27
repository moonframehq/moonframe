-- Every agent at work and what it costs, as the film asks for it. The agents,
-- their logs and the figures are examples.
local AGENTS = {
	{ name = "Otto", on = "Offline sync", model = "Claude Code", color = "#fbbf24", minutes = 42, cost = 3.18, icon = "refresh-cw",
		log = { "read src/store.rs", "edit src/store.rs +31 −8", "cargo check", "ok in 4.1s", "edit src/queue.rs +12 −2", "cargo test sync", "38 passed" } },
	{ name = "Juno", on = "Photo upload", model = "Codex", color = "#f472b6", minutes = 17, cost = 1.04, icon = "image",
		log = { "npm test", "214 passed, 1 failed", "read upload.ts", "edit upload.ts +6 −3", "npm test upload", "12 passed", "npm test" } },
	{ name = "Mika", on = "Dark mode", model = "Claude Code", color = "#38bdf8", minutes = 6, cost = 0.37, icon = "moon",
		log = { "read theme.css", "grep -r '#fff' src", "61 matches", "edit theme.css +44 −9", "edit button.css +8 −8", "edit card.css +5 −5", "open preview" } },
	{ name = "Remy", on = "Weekly email", model = "OpenCode", color = "#4ade80", minutes = 28, cost = 0.92, icon = "mail",
		log = { "read digest.py", "edit digest.py +19 −4", "pytest digest", "9 passed", "send test to myself", "looks right", "write notes.md" } },
	{ name = "Vera", on = "Security check", model = "Codex", color = "#a78bfa", minutes = 51, cost = 4.6, icon = "shield",
		log = { "audit packages", "0 critical, 2 low", "read session.rs", "read cookies.rs", "note: token never expires", "read login.rs", "write report.md" } },
	{ name = "Pico", on = "Slow start", model = "Pi", color = "#fb7185", minutes = 12, cost = 0.21, icon = "gauge",
		log = { "trace launch", "820 ms", "read main.rs", "edit main.rs +9 −14", "trace launch", "410 ms", "edit fonts.rs +3 −1" } },
}
local WIDE = 250

local function money(value) return string.format("$%.2f", value) end

return mod {
	tab = { title = "Mission control", icon = "radar", props = { chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".mission-tile"] = { background = "#0b0d10", radius = 14, border = "all", padding = 14, gap = 10 },
		[".mission-log"] = { font = "mono", size = 11, line_height = 1.6 },
		[".mission-bar"] = { radius = 2, transition = "800ms ease-out" },
	},
	init = function(previous)
		return previous or { tick = 0 }, { { to = "provider:clock", msg = { start = "mission", seconds = 3600 } } }
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.clock == "mission" then
			state.tick += 1
		end
	end,
	view = function(state)
		local total = 0
		local rows, row = { style = { gap = 14 } }, nil
		for index, agent in AGENTS do
			local cost = agent.cost + state.tick * (0.01 + index * 0.003)
			total += cost
			local at = state.tick + index * 2
			local lines = { style = { gap = 2 }, height = 78 }
			for back = 3, 0, -1 do
				local line = agent.log[(at - back - 1) % #agent.log + 1]
				table.insert(lines, ui.text { line, class = "mission-log", truncate = true,
					style = { color = if back == 0 then agent.color else "#c9d1d9", opacity = 1 - back * 0.2 } })
			end
			local bars = { height = 26, align = "end", style = { gap = 3 } }
			for n = 1, 28 do
				local wave = 0.5 + 0.5 * math.sin((n + at) * 0.9 + index * 1.7) * math.cos((n + at) * 0.37)
				local high = 3 + math.floor(23 * wave)
				table.insert(bars, ui.row { class = "mission-bar", width = 5, height = high, style = { background = `{agent.color}/{30 + n * 2}` } })
			end
			if not row or #row == 3 then
				row = { style = { gap = 14 } }
				table.insert(rows, row)
			end
			table.insert(row, ui.column { class = "mission-tile", width = WIDE, style = { border_color = `{agent.color}/45` },
				ui.row { align = "center", style = { gap = 9 },
					ui.row { width = 30, height = 30, align = "center", justify = "center", style = { background = `{agent.color}/18`, radius = 9 },
						ui.icon { agent.icon, size = 16, style = { color = agent.color } } },
					ui.column { gap = "none", grow = true,
						ui.text { agent.on, weight = "semibold", truncate = true, style = { color = "#ffffff" } },
						ui.text { `{agent.name} · {agent.model}`, size = "small", style = { color = "#8b949e" }, truncate = true } } },
				ui.column(lines),
				ui.row(bars),
				ui.row { ui.text { `{agent.minutes} min`, size = "small", style = { color = "#8b949e" } }, ui.spacer(),
					ui.text { money(cost), weight = "semibold", style = { color = "#ffffff" } } } })
		end
		for index, tiles in rows do
			if type(index) == "number" then
				rows[index] = ui.row(tiles)
			end
		end
		return ui.column { grow = true, scroll = true, align = "center", style = { padding = { 30, 12 } },
			ui.column { width = 3 * WIDE + 28, style = { gap = 20 },
				ui.row { align = "end",
					ui.column { gap = "none",
						ui.text { `{#AGENTS} agents at work`, size = "headline", weight = "semibold" },
						ui.text { "In 5 projects", tone = "muted" } },
					ui.spacer(),
					ui.column { gap = "none", align = "end",
						ui.text { money(total), size = "headline", weight = "semibold" },
						ui.text { "today", tone = "muted" } } },
				ui.column(rows) },
		}
	end,
}
