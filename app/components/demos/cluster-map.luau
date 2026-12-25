-- Two days of work in four projects: drag the playhead to go back, and
-- click a bubble or a circle to see what it is linked to.
local activity_timeline = use "activity-timeline"
local cluster_map = use "cluster-map"

local PROJECTS = {
	{ id = "app", label = "App", color = "#5fb4ee", count = 46 },
	{ id = "docs", label = "Docs", color = "#62c896", count = 21 },
	{ id = "site", label = "Website", color = "#e8b445", count = 28 },
	{ id = "help", label = "Support", color = "#e8747c", count = 14 },
}
local HOURS = 48

-- When each piece of work ended, and how long it took: the same every time.
local work: { { any } }, series: { any }, buckets: { any } = {}, {}, {}
for hour = 1, HOURS do
	buckets[hour] = { values = { 0, 0, 0, 0 } }
end
for p, project in PROJECTS do
	series[p] = { name = project.label, color = project.color }
	work[p] = {}
	for n = 1, project.count do
		local seed = (n * 37 + p * 101) % 97
		local took = 1 + seed % 5
		local ended = took + (seed * 13 + n * 7) % (HOURS - took + 1)
		work[p][n] = { id = `{project.id}-{n}`, label = `{project.label} {n}`, took = took, ended = ended }
		for hour = ended - took + 1, ended do
			buckets[hour].values[p] += 1
		end
	end
end

return mod {
	init = function(previous: any): any
		return previous or {}
	end,

	update = function(state: any, msg: any)
		if type(msg) ~= "table" then
			return
		end
		if msg.at then
			state.at = if msg.at < HOURS then msg.at else nil
		elseif msg.select then
			state.selected = if state.selected == msg.select then nil else msg.select
		end
	end,

	view = function(state: any)
		local at = state.at or HOURS
		local groups: { any } = {}
		for p, project in PROJECTS do
			local bubbles: { any } = {}
			for n, piece in work[p] do
				-- Every piece is there at any time, so the map holds still.
				bubbles[n] = {
					id = piece.id,
					label = piece.label,
					size = piece.took,
					live = piece.ended >= at and piece.ended - piece.took < at,
					heat = if piece.ended > at then 0 else math.max(0.1, 1 - (at - piece.ended) / 16),
				}
			end
			groups[p] = { id = project.id, label = project.label, color = project.color, bubbles = bubbles }
		end
		return ui.column {
			width = 720,
			height = 560,
			gap = "none",
			cluster_map {
				id = "work",
				groups = groups,
				selected = state.selected,
				links = {
					{ from = "app", to = "docs", weight = 0.8 },
					{ from = "app-3", to = "site-7", weight = 0.4 },
					{ from = "help-2", to = "docs-5", weight = 0.3 },
				},
			},
			activity_timeline {
				id = "hours",
				at = state.at,
				-- A demo can't ask the app's clock to play it.
				play = false,
				series = series,
				buckets = buckets,
				labels = { { index = 12, text = "Noon" }, { index = 25, text = "Thu", strong = true }, { index = 36, text = "Noon" } },
			},
		}
	end,
}
