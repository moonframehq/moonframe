-- From the drawing in the film: a circle for the timer, a box of steps, Start.
local RADIUS = 150
local STEPS = {
	{ text = "Rinse the filter", at = "0:00" },
	{ text = "Bloom, 60 g of water", at = "0:00" },
	{ text = "Pour to 200 g", at = "0:45" },
	{ text = "Pour to 320 g", at = "1:30" },
	{ text = "Swirl, and let it drain", at = "2:15" },
}

local function arc(share: number): { number }
	local points = {}
	for step = 0, 90 do
		local angle = -math.pi / 2 + 2 * math.pi * share * step / 90
		table.insert(points, RADIUS + 14 + math.cos(angle) * RADIUS)
		table.insert(points, RADIUS + 14 + math.sin(angle) * RADIUS)
	end
	return points
end

return mod {
	tab = { title = "Pour-over", icon = "coffee", props = { chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".brew-step"] = { padding = { 14, 18 }, gap = 14 },
		[".brew-steps"] = { radius = 14, border = "all" },
	},
	init = function(previous)
		return previous or { left = 180 }
	end,
	update = function(state, msg)
		if msg == "start" then
			state.running = not state.running
			state.left = 180
			return state, { { to = "provider:clock", msg = if state.running then { start = "brew", seconds = 180 } else { stop = "brew" } } }
		elseif type(msg) == "table" and msg.clock == "brew" then
			state.running = not (msg.done or msg.stopped)
			state.left = if state.running then msg.left or state.left else 180
		end
	end,
	view = function(state)
		local left = state.left
		local size = RADIUS * 2 + 28
		local rows: { any } = { gap = "none" }
		for index, step in STEPS do
			if index > 1 then
				table.insert(rows, ui.divider())
			end
			table.insert(rows, ui.row { class = "brew-step", align = "center",
				ui.text { tostring(index), weight = "semibold", tone = "accent", size = "large" },
				ui.text { step.text, size = "large" }, ui.spacer(), ui.text { step.at, tone = "muted" } })
		end
		return ui.column { grow = true, align = "center", justify = "center", style = { gap = 36 },
			ui.row { align = "center", style = { gap = 48 },
				ui.column { width = size, height = size,
					ui.row { float = "fill", ui.paths { width = size, height = size, paths = {
						{ points = arc(1), stroke = 12, color = "muted-foreground/20" },
						{ points = arc(math.max(0.01, left / 180)), stroke = 12, color = "accent" },
					} } },
					ui.column { float = "fill", align = "center", justify = "center", gap = "none",
						ui.text { string.format("%d:%02d", left // 60, left % 60), weight = "light", style = { size = 64 } },
						ui.text { "320 g water, 20 g coffee", tone = "muted" } } },
				ui.column { width = 380, class = "brew-steps", ui.column(rows) } },
			ui.column { width = 260, ui.button { if state.running then "Stop" else "Start", variant = "primary", msg = "start" } },
		}
	end,
}
