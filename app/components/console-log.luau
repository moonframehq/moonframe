-- A log: one monospace line an event, with its time, where it is from, how it
-- went and what it says. Only the lines on screen are drawn, so it may be
-- long. `follow` puts the newest at the bottom, as a terminal's tail does.

local console_format = use "console-format"
local console_lines = use "console-lines"
local format: any = console_format {}
local lines: any = console_lines {}
local mono, cell = lines.mono, lines.cell

type Line = {
	id: any,
	-- Unix seconds.
	at: number,
	state: string?,
	source: string?,
	title: string,
	text: string?,
	times: number?,
}

type Props = {
	-- The newest first.
	lines: { Line },
	id: string?,
	event: string?,
	to: string?,
	selected: any,
	follow: boolean?,
	bottom: any,
	at_end: any,
	narrow: boolean?,
	names: { [string]: string }?,
	zone: number?,
	today: number?,
	empty: string?,
	reveal: number?,
}

-- The lines with a rule where a day begins, in the order they are drawn.
local function rows(props: Props): { any }
	local drawn: { any } = {}
	local list = props.lines or {}
	local last = #list
	local day = props.today
	for step = 1, last do
		local one = list[if props.follow then last - step + 1 else step]
		local of_it = format.day(one.at, props.zone)
		-- The first needs none where it is of today.
		if of_it ~= day and not (step == 1 and props.today == nil) then
			table.insert(drawn, { day = of_it })
		end
		day = of_it
		table.insert(drawn, one)
	end
	return drawn
end

local function line(props: Props, one: any): any
	local on = props.selected ~= nil and props.selected == one.id
	local word, tone = format.mark(one.state)
	local bad = format.bad(one.state)
	local quiet = if on then nil else "muted"
	return ui.row {
		height = lines.HIGH,
		shrink = false,
		align = "center",
		msg = props.event and { [props.event] = one.id },
		to = props.to,
		tooltip = if props.narrow then `{one.title}\n{one.text or ""}` else nil,
		style = {
			gap = 8,
			-- Room for the scrollbar at the right.
			padding = { 0, 14, 0, 8 },
			background = if on then "accent" else nil,
			color = if on then "accent-foreground" else nil,
		},
		cell(38, format.clock(one.at, props.zone), quiet),
		not props.narrow and cell(74, (props.names or {})[one.source or ""] or one.source or "", quiet),
		cell(32, word, if on then nil else tone, "bold"),
		if props.narrow
			then ui.row { grow = true, mono(one.title, if bad or on then nil else "muted", if bad then "bold" else nil) }
			else cell(150, one.title, nil, if bad then "bold" else nil),
		not props.narrow and ui.row { grow = true, mono(one.text or "", if bad or on then nil else "muted") },
		if (one.times or 1) > 1 then ui.row { hug = true, shrink = false, mono(`×{one.times}`, quiet) } else false,
	}
end

return component {
	title = "Console Log",
	category = "Lists",
	icon = "rows-4",
	description = "A dense monospace log of events from several places: time, source, state, title and text, repeats counted, a rule at each day.",
	when = "CI runs, alerts, jobs: anything that happens and is read later. For what the user's own services report, in Simple, `console-window` has one that fills itself. Put `console-problems` beside it for what is wrong now. For a friendly list of who did what use `activity-feed`.",
	props = {
		["lines"] = "the newest first: { id, at = unix seconds, state = fail|fire|ok|run|info, source, title, text, times }",
		["event"] = "a click sends { [event] = id }",
		["to"] = "the mod to send it to",
		["selected"] = "the id of the line the cursor is on",
		["follow"] = "the newest at the bottom, staying there as lines come in",
		["bottom"] = "with `follow`, goes back to the bottom each time this changes",
		["at_end"] = "sent with at_end = true|false as it reaches or leaves the bottom",
		["reveal"] = "with `selected`, a number that changes each time the cursor moves: scrolls to it",
		["narrow"] = "only time, state and title, for a side panel",
		["names"] = "source id → the name shown for it",
		["zone"] = "`app.clock.zone`, to write times as the user's clock does",
		["today"] = "`app.clock.day`: days before it get a rule",
		["empty"] = "what an empty log says",
		["id"] = "names it among the mod's lists; default \"console-log\"",
	},
	example = {
		today = 20635,
		lines = {
			{ id = 3, at = 1782937080, source = "github", state = "run", title = "shop main", text = "CI started · Round totals up" },
			{ id = 2, at = 1782936720, source = "github", state = "fail", title = "shop #214", text = "CI failed in 4m 02s · test-linux, clippy" },
			{ id = 1, at = 1782934500, source = "grafana", state = "fire", title = "Disk used", text = "build-1 95% · build-2 91%", times = 6 },
			{ id = 0, at = 1782880000, source = "github", state = "ok", title = "shop main", text = "CI passed in 11m 40s", times = 4 },
		},
	},
	usage = [[local console_log = use "console-log"

console_log { lines = state.lines, follow = true, event = "open",
	zone = app.clock.zone, today = app.clock.day }]],

	build = function(props: Props)
		local drawn = rows(props)
		if #drawn == 0 then
			return ui.row { grow = true, style = { padding = 8 }, mono(props.empty or "Nothing yet.", "muted") }
		end
		local at: number? = nil
		if props.reveal then
			for index, one in drawn do
				at = if not one.day and one.id == props.selected then index else at
			end
		end
		return ui.list {
			id = props.id or "console-log",
			grow = true,
			count = #drawn,
			row_height = lines.HIGH,
			follow = props.follow,
			scroll_end = if props.follow then props.bottom else nil,
			scroll_to = if at then { row = at, seq = props.reveal } else nil,
			at_end = props.at_end,
			to = props.to,
			row = function(index: number): any
				local one = drawn[index]
				if one.day then
					return lines.rule(mono(format.date(one.day), "muted"))
				end
				return line(props, one)
			end,
		}
	end,
}
