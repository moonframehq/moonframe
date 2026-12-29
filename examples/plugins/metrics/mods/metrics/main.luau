-- Simple's own numbers over time, from its activity bar: the tokens and turns
-- of its chats, the memory it uses and the actions taken most.
--
-- `provider:metrics` reads and measures them, and only answers while the page
-- is on screen (components/metrics-here). What it told stays out of the state,
-- which is saved to disk.

local bar_chart = use "bar-chart"
local empty_state = use "empty-state"
local metrics_actions = use "metrics-actions"
local metrics_here = use "metrics-here"
local segmented = use "segmented"
local series_chart = use "series-chart"
local stat_tile = use "stat-tile"

type State = {
	range: string,
	error: string?,
	-- Counts what the local below was given, so the view draws it.
	told: number,
}
type Bucket = { label: string, title: string, tokens: { number }, turns: number }

local page: any = nil

-- Each agent and part keeps its color, whichever of them there are.
local BLUE, ORANGE, GREEN = "#257de0", "#f47230", "#00b894"
local AGENTS: { [string]: string } = { claude = BLUE, codex = ORANGE, pi = GREEN }
local MEMORY = {
	{ id = "agents", name = "Chats' agents", color = BLUE },
	{ id = "app", name = "Simple", color = ORANGE },
	{ id = "helpers", name = "Helpers", color = GREEN },
}
local RANGES = { { id = "24h", label = "24 hours" }, { id = "7d", label = "7 days" }, { id = "30d", label = "30 days" } }
-- One name under every so many bars.
local EVERY: { [string]: number } = { ["24h"] = 4, ["7d"] = 1, ["30d"] = 5 }

-- The activity bar beside, the page's padding, and between two panels.
local RAIL, PADDING, GAP = 49, 24, 12
-- Two panels side by side, and four tiles, from here on.
local WIDE = 860
local PLOT = 170

-- 950, 81k, 1.2M.
local function amount(value: number): string
	for _, step in { { 1e9, "B" }, { 1e6, "M" }, { 1e3, "k" } } do
		local size, unit = step[1] :: number, step[2] :: string
		-- 999,950 is 1M, not 1000k.
		if value >= size * 0.9995 then
			local scaled = value / size
			return (string.gsub(string.format(if scaled < 99.95 then "%.1f" else "%.0f", scaled), "%.0$", "")) .. unit
		end
	end
	return tostring(math.round(value))
end

-- Memory comes in megabytes.
local function gigabytes(value: number): string
	return string.format("%.1f", value / 1000)
end

local function megabytes(value: number): string
	return if value < 100 then `{value} MB` else `{gigabytes(value)} GB`
end

local function change(now: number, before: number?): string?
	if not before then
		return nil
	end
	local percent = math.round((now - before) / before * 100)
	-- Against next to nothing a percentage says little.
	if percent == 0 or percent > 999 then
		return nil
	end
	return if percent > 0 then `+{percent}%` else `−{-percent}%`
end

local function lasting(milliseconds: number): string
	local seconds = math.round(milliseconds / 1000)
	return if seconds < 120 then `{seconds} s` else `{math.round(seconds / 60)} min`
end

-- A round number at or above `value`, for the top of a scale with two steps.
local function top(value: number): number
	if value <= 2 then
		return 2
	end
	local size = 10 ^ math.floor(math.log10(value))
	for _, step in { 1, 2, 4, 6, 8, 10 } do
		if value <= step * size and step * size % 2 == 0 then
			return step * size
		end
	end
	return 10 * size
end

local function small(text: string): Element
	return ui.text { text, size = "small", tone = "muted", wrap = false }
end

local function key(color: string, name: string, value: string): Element
	return ui.row {
		hug = true, align = "center", style = { gap = 6 },
		ui.row { width = 8, height = 8, shrink = false, style = { background = color, radius = 2 } },
		small(name),
		ui.text { value, size = "small", wrap = false },
	}
end

local function panel(width: number, title: string, keys: { Element }, body: Element): Element
	return ui.column {
		class = "metrics-panel", width = width, height = PLOT + 96, shrink = false,
		ui.row {
			align = "center", shrink = false, style = { gap = 12 },
			ui.text { title, weight = "semibold", wrap = false },
			ui.spacer(),
			ui.row { hug = true, align = "center", style = { gap = 14 }, table.unpack(keys) },
		},
		body,
	}
end

-- Says why a panel is empty, where its chart would be.
local function nothing(text: string): Element
	return ui.column { grow = true, align = "center", justify = "center", ui.text { text, size = "small", tone = "muted", wrap = true } }
end

-- Bars over the span, their scale in the unit that suits them.
local function bars(width: number, series: { any }, values: (Bucket) -> { number }, say: (Bucket) -> string): Element
	local most = 0
	for _, bucket: Bucket in page.buckets do
		local total = 0
		for _, value in values(bucket) do
			total += value
		end
		most = math.max(most, total)
	end
	-- The scale shows whole numbers: 900k is drawn up to 2M, not to 1000k.
	local size, unit = 1, ""
	if most > 8e5 then
		size, unit = 1e6, "M"
	elseif most > 8e2 then
		size, unit = 1e3, "k"
	end
	local count = #page.buckets
	local slot = math.floor((width - 48) / count) - 4
	local buckets = {}
	for index, bucket: Bucket in page.buckets do
		local scaled = {}
		for at, value in values(bucket) do
			scaled[at] = value / size
		end
		-- The last is still going on.
		table.insert(buckets, { label = bucket.label, values = scaled, tooltip = `{bucket.title}\n{say(bucket)}`, dim = index == count })
	end
	return bar_chart {
		height = PLOT, slot = slot, bar = math.clamp(math.floor(slot * 0.6), 3, 44), max = top(most / size), ticks = 2, unit = unit,
		every = EVERY[page.range], legend = false, series = series, buckets = buckets,
	}
end

local function tokens_panel(width: number, inner: number): Element
	local series, keys = {}, {}
	for index, agent in page.agents do
		series[index] = { name = agent.name, color = AGENTS[agent.id] }
		if agent.tokens > 0 then
			table.insert(keys, key(AGENTS[agent.id], agent.name, amount(agent.tokens)))
		end
	end
	if #keys == 0 then
		return panel(width, "New tokens by agent", {}, nothing "No chat with Claude, Codex or Pi used any in this time.")
	end
	return panel(width, "New tokens by agent", keys, bars(inner, series, function(bucket)
		return bucket.tokens
	end, function(bucket)
		local lines = {}
		for index, agent in page.agents do
			if agent.tokens > 0 then
				table.insert(lines, `{agent.name}  {amount(bucket.tokens[index])}`)
			end
		end
		return table.concat(lines, "\n")
	end))
end

local function turns_panel(width: number, inner: number): Element
	local title = if page.range == "24h" then "Turns per hour" else "Turns per day"
	if page.turns.count == 0 then
		return panel(width, title, {}, nothing "A turn is one message to a chat and all its agent does for it.")
	end
	return panel(width, title, {}, bars(inner, { { name = "Turns", color = BLUE } }, function(bucket)
		return { bucket.turns }
	end, function(bucket)
		return if bucket.turns == 1 then "1 turn" else `{bucket.turns} turns`
	end))
end

local function memory_panel(width: number, inner: number): Element
	local memory = page.memory
	if not memory.peak then
		return panel(width, "Memory", {}, nothing "Recorded every five minutes from now on.")
	end
	local series, keys = {}, {}
	local most = 0
	for index, part in MEMORY do
		local points: { number } = memory.points[part.id]
		series[index] = { name = part.name, color = part.color, points = points }
		table.insert(keys, key(part.color, part.name, megabytes(memory.parts[part.id])))
		for _, value in points do
			most = math.max(most, value)
		end
	end
	local high = top(most / 500) * 500
	return panel(width, "Memory", keys, series_chart {
		series = series, width = inner - 58, height = PLOT, min = 0, max = high, unit = " MB", legend = false,
		ticks = { `{gigabytes(high)} GB`, `{gigabytes(high / 2)} GB`, "0" },
		labels = memory.labels, titles = memory.titles, bands = memory.bands,
	})
end

local function actions_panel(width: number, inner: number): Element
	local title = "Most used actions"
	if #page.actions == 0 then
		return panel(width, title, {}, nothing "None recorded. They come from the activity log, off until you turn it on in Developer Mode, under Developer Tools and Activity.")
	end
	return panel(width, title, { small "Names only, never content" }, metrics_actions { actions = page.actions, width = inner, color = BLUE })
end

local function tiles(width: number): { Element }
	local tokens, turns, memory = page.tokens, page.turns, page.memory
	-- A plan does not bill this way: it only gives the number a size. More or
	-- less use is neither good nor bad, so a change has no colour.
	local cost: number? = tokens.cost
	return {
		stat_tile {
			label = "New tokens", value = amount(tokens.new), delta = change(tokens.new, tokens.before), trend = "flat", width = width,
			-- Some models have no known price.
			detail = if cost then `{if tokens.unpriced > 0 then "Over" else "About"} ${string.format(if cost < 10 then "%.2f" else "%.0f", cost)} at API prices` else "Input and output",
		},
		stat_tile {
			label = "Read from cache", value = amount(tokens.cached), width = width,
			detail = if tokens.share then `{math.floor(tokens.share * 100)}% of all tokens` else "Nothing read yet",
		},
		stat_tile {
			label = "Memory now", value = if memory.now then gigabytes(memory.now) else "–", unit = if memory.now then "GB" else nil, width = width,
			detail = if memory.peak then `Peak {gigabytes(memory.peak)} GB, {memory.at}` else "Not recorded yet",
		},
		stat_tile {
			label = "Turns", value = tostring(turns.count), delta = change(turns.count, turns.before), trend = "flat", width = width,
			detail = if turns.median then `Half end within {lasting(turns.median)}` else "None finished yet",
		},
	}
end

-- `columns` to a row, however many there are.
local function rows(cells: { Element }, columns: number): { Element }
	local out: { Element } = {}
	for first = 1, #cells, columns do
		table.insert(out, ui.row { shrink = false, style = { gap = GAP }, table.unpack(cells, first, math.min(first + columns - 1, #cells)) })
	end
	return out
end

local function board(room: number): { Element }
	local columns = if room >= WIDE then 2 else 1
	local width = math.floor((room - GAP * (columns - 1)) / columns)
	local across = columns * 2
	-- Its padding and border.
	local inner = width - 34
	local out = rows(tiles(math.floor((room - GAP * (across - 1)) / across)), across)
	local panels = { tokens_panel(width, inner), memory_panel(width, inner), turns_panel(width, inner), actions_panel(width, inner) }
	return table.move(rows(panels, columns), 1, #panels, #out + 1, out)
end

return mod {
	title = "Metrics",
	region = "activity",
	tab = { title = "Metrics", icon = "chart-column" },
	guarded = true,
	styles = {
		[".metrics-panel"] = { background = "card", border = "all", border_color = "border", radius = 10, padding = 16, gap = 16, clip = true },
	},

	init = function(previous: State?): State
		local was: any = previous or {}
		return { range = if EVERY[was.range] then was.range else "7d", told = 0 }
	end,

	update = function(state: State, msg: any): (any, any)
		if type(msg) ~= "table" then
			return nil, nil
		elseif EVERY[msg.range] then
			state.range = msg.range
			return state, { { to = "provider:metrics", msg = { look = true, range = msg.range } } }
		elseif msg.metrics then
			state.error = msg.metrics.error
			-- An answer to what was asked before the range changed.
			if not state.error and msg.metrics.range == state.range then
				page = msg.metrics
				state.told += 1
			end
		elseif msg.error then
			state.error = msg.error
		else
			return nil, nil
		end
		return state, nil
	end,

	view = function(state: State, app: any, props: any): Element
		-- Only the one the shell shows.
		if not (props and props.shown) then
			return ui.column {}
		elseif app.metrics and app.metrics.error then
			return empty_state { icon = "chart-column", title = "Nothing can be recorded", message = app.metrics.error }
		elseif not (app.metrics and app.metrics.available) then
			return empty_state { icon = "chart-column", title = "Not in this build", message = "This build of Simple cannot measure itself." }
		end
		local room = math.max((app.window.width or 1000) - RAIL - PADDING * 2, 320)
		return ui.column {
			grow = true, scroll = true, style = { padding = PADDING, gap = GAP },
			metrics_here { id = "here", range = state.range },
			ui.row {
				shrink = false, align = "center",
				ui.text { "Metrics", size = "headline", weight = "semibold" },
				ui.spacer(),
				segmented { selected = state.range, event = "range", small = true, options = RANGES },
			},
			state.error and ui.text { state.error, size = "small", tone = "danger", wrap = true },
			if page then ui.column { shrink = false, style = { gap = GAP }, table.unpack(board(room)) }
				elseif state.error then nil
				else small "Reading what your chats used…",
		}
	end,
}
