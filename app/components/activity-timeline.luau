-- Stacked bars over time with a playhead: drag along it to look at an
-- earlier moment, or play it from there. The mod keeps the moment (`at`);
-- the instance only knows how wide it is and whether it plays.

type Series = { name: string, color: string? }
type Bucket = { values: { number }, tooltip: string? }
type Label = { index: number, text: string, strong: boolean? }
type Props = {
	id: string,
	series: { Series },
	buckets: { Bucket },
	labels: { Label }?,
	at: number?,
	event: string?,
	height: number?,
	play: boolean?,
}
type State = { width: number, playing: boolean?, at: number? }

local COLORS = { "#5fb4ee", "#62c896", "#e8b445", "#e8747c", "#a78bfa", "#e8964a", "#5cc8c8", "#d48ad6" }
-- `ui.paths` takes this many lines.
local MOST_LINES = 500
-- About how many seconds the whole of it takes to play: the app's clock
-- ticks once a second, and for the last minute of a timer only.
local PLAYS, TIMER = 30, 60

local function tell(props: Props, at: number): { any }
	return { { to = "parent", msg = { [props.event or "at"] = at } } }
end

local function clock(props: Props, start: boolean): any
	local id = `timeline-{props.id}`
	return { to = "provider:clock", msg = if start then { start = id, seconds = TIMER } else { stop = id } }
end

return component {
	title = "Activity Timeline",
	category = "Data",
	icon = "chart-column",
	description = "Stacked bars over time with a playhead to drag, a play button, and time labels under it.",
	when = "Going back through what happened: under a `cluster-map` or any view that can show an earlier moment, with up to some 300 steps of time. For bars to read rather than move along use `bar-chart`; to choose a saved version use `revision-timeline`; for sound use `waveform-editor`.",
	props = {
		["id"] = "the instance's id",
		["series"] = "{ name, color? }: what each bar is split into, bottom first",
		["buckets"] = "{ values = { one number per series }, tooltip? }: a bar for each step of time, oldest first",
		["labels"] = '{ index (the bar, from 1), text, strong? }: "6 PM", or a strong "Wed"',
		["at"] = "the bar the playhead is on (default the last: now); those after it are faded",
		["event"] = 'key of the message a drag, a click or playing sends to what draws it, default "at": { at = index }',
		["height"] = "the bars' height in pixels (default 84)",
		["play"] = "false hides the play button, which also needs bars and the app's clock",
	},
	styles = {
		[".activity-timeline"] = { padding = { 12, 16, 8, 8 }, gap = 8 },
		[".activity-timeline-play"] = { radius = 999, color = "muted-foreground" },
		[".activity-timeline-play:hover"] = { background = "list-hover", color = "foreground" },
		[".activity-timeline-line"] = { background = "foreground" },
		[".activity-timeline-knob"] = { background = "foreground", radius = 999 },
		[".activity-timeline-label"] = { size = 11, color = "muted-foreground" },
		[".activity-timeline-strong"] = { color = "foreground", weight = "semibold" },
	},
	example = {
		id = "example",
		series = { { name = "Docs" }, { name = "App" } },
		buckets = {
			{ values = { 1, 2 } },
			{ values = { 2, 4 } },
			{ values = { 3, 3 } },
			{ values = { 1, 5 } },
			{ values = { 0, 2 } },
			{ values = { 2, 1 } },
			{ values = { 4, 3 } },
			{ values = { 3, 6 } },
		},
		labels = { { index = 1, text = "6 AM" }, { index = 5, text = "Thu", strong = true } },
		at = 6,
	},
	usage = [[local activity_timeline = use "activity-timeline"

activity_timeline {
	id = "work", at = state.at, -- nil is now, the last bar
	series = { { name = "Docs", color = "#5fb4ee" }, { name = "App", color = "#a78bfa" } },
	buckets = { { values = { 1, 2 } }, { values = { 2, 4 } }, { values = { 3, 3 } } },
	labels = { { index = 1, text = "6 AM" }, { index = 3, text = "Thu", strong = true } },
}
-- update: msg.at is the bar; keep nil for the last, so that "now" stays now
-- as bars are added]],

	init = function(previous: any): State
		local width = type(previous) == "table" and previous.width
		return { width = if type(width) == "number" then width else 0 }
	end,

	update = function(state: State, msg: any, props: Props)
		local count = #props.buckets
		if msg == "play" then
			if state.playing then
				state.playing = false
				return state, { clock(props, false) }
			end
			if count == 0 then
				return state
			end
			state.playing = true
			local at = props.at or count
			-- From the start when it is at the end.
			local from = if at >= count then 1 else at
			state.at = from
			return state, { clock(props, true), tell(props, from)[1] }
		elseif type(msg) ~= "table" then
			return state
		end
		if msg.measured then
			state.width = msg.width
		elseif msg.clock then
			if not state.playing then
				return state
			end
			if msg.error then
				state.playing = false
				return state
			elseif count == 0 then
				state.playing = false
				return state, { clock(props, false) }
			end
			local at = math.min(count, (state.at or 1) + math.max(1, math.ceil(count / PLAYS)))
			state.at = at
			if at >= count then
				state.playing = false
				return state, { clock(props, false), tell(props, at)[1] }
			end
			return state, tell(props, at)
		elseif msg.scrub and msg.value and count > 0 then
			local at = math.clamp(math.floor(msg.value + 0.5), 1, count)
			local sends: { any } = {}
			if state.playing then
				state.playing = false
				table.insert(sends, clock(props, false))
			end
			if at ~= state.at or msg.phase == "down" then
				state.at = at
				table.insert(sends, tell(props, at)[1])
			end
			return state, sends
		end
		return state
	end,

	leave = function(state: State, props: Props)
		return if state.playing then { clock(props, false) } else {}
	end,

	build = function(props: Props, state: State, app: any)
		local count = #props.buckets
		local height = props.height or 84
		local at = math.clamp(props.at or count, 1, math.max(1, count))
		local most = 0
		for _, bucket in props.buckets do
			local total = 0
			for _, value in bucket.values do
				total += math.max(0, value)
			end
			most = math.max(most, total)
		end
		local slot = if count > 0 then state.width / count else 0
		local bar = math.max(1, slot - (if slot > 4 then 1 else 0))
		-- Each piece is a level line as thick as it is tall, so all the bars are
		-- a few elements however many there are.
		local layers: { any }, lines: { any } = {}, {}
		if slot > 0 and most > 0 then
			for index, bucket in props.buckets do
				local foot = height
				for s, value in bucket.values do
					local tall = math.max(0, value) / most * (height - 8)
					if tall >= 0.5 then
						if #lines == MOST_LINES then
							table.insert(layers, ui.column { float = "fill", gap = "none", ui.paths { paths = lines } })
							lines = {}
						end
						local color = (props.series[s] and props.series[s].color) or COLORS[(s - 1) % #COLORS + 1]
						local x = (index - 1) * slot
						table.insert(lines, {
							points = { x, foot - tall / 2, x + bar, foot - tall / 2 },
							stroke = tall,
							color = if index > at then `{color}/30` else color,
						})
						foot -= tall
					end
				end
			end
			table.insert(layers, ui.column { float = "fill", gap = "none", ui.paths { paths = lines } })
		end
		local x = (at - 0.5) * slot
		local labels: { any } = {}
		for _, label in props.labels or {} do
			local middle = (label.index - 0.5) * slot
			table.insert(labels, ui.row {
				float = { left = math.clamp(middle - 40, -12, math.max(-12, state.width - 68)), top = 0 },
				width = 80,
				justify = "center",
				ui.text {
					label.text,
					class = if label.strong then "activity-timeline-label activity-timeline-strong" else "activity-timeline-label",
					wrap = false,
				},
			})
		end
		local bucket = props.buckets[at]
		return ui.row {
			class = "activity-timeline",
			align = "center",
			app and app.clock and count > 0 and props.play ~= false and ui.row {
				class = "activity-timeline-play",
				width = 30,
				height = 30,
				shrink = false,
				align = "center",
				justify = "center",
				msg = "play",
				tooltip = if state.playing then "Pause" else "Play",
				ui.icon { name = if state.playing then "pause" else "play", size = "small" },
			},
			ui.column {
				grow = true,
				width = 0,
				gap = "none",
				scroll = "x",
				scrollbar = false,
				measure = { measured = true },
				ui.column {
					height = height,
					gap = "none",
					cursor = "ew-resize",
					tooltip = bucket and bucket.tooltip,
					pointer = { scrub = true },
					range = { min = 0.5, max = count + 0.5, value = at },
					ui.column { float = "fill", gap = "none", table.unpack(layers) },
					slot > 0 and ui.row { class = "activity-timeline-line", float = { left = x - 0.5, top = 4 }, width = 1.5, height = height - 4 },
					slot > 0 and ui.row { class = "activity-timeline-knob", float = { left = x - 4, top = 0 }, width = 9, height = 9 },
				},
				#labels > 0 and ui.row { height = 20, style = { margin = { top = 4 } }, table.unpack(labels) },
			},
		}
	end,
}
