-- What is wrong now, one line a problem, which goes as it clears. As a strip
-- over or under a log, or two lines each down a side.

local console_format = use "console-format"
local console_lines = use "console-lines"
local format: any = console_format {}
local lines: any = console_lines {}
local mono, cell = lines.mono, lines.cell

type Problem = {
	id: any,
	state: string,
	title: string,
	text: string?,
	-- Unix seconds.
	since: number?,
	snoozed: any,
}

type Props = {
	problems: { Problem },
	now: number?,
	event: string?,
	to: string?,
	selected: any,
	look: string?,
	most: number?,
	numbered: boolean?,
}

local function age(one: Problem, now: number?): string
	return if one.since and now then format.span(now - one.since) else ""
end

-- A problem the user put off: still wrong, and quiet about it.
local function tone(one: Problem, on: boolean): string?
	return if on then nil elseif one.snoozed then "muted" else "danger"
end

local function strip_line(props: Props, one: Problem, index: number): any
	local on = props.selected ~= nil and props.selected == one.id
	local word = format.mark(one.state)
	local quiet = if on or not one.snoozed then nil else "muted"
	return ui.row {
		key = `problem-{index}`,
		height = lines.HIGH,
		shrink = false,
		align = "center",
		msg = props.event and { [props.event] = one.id },
		to = props.to,
		style = {
			gap = 8,
			padding = { 0, 8 },
			background = if on then "accent" else nil,
			color = if on then "accent-foreground" else nil,
		},
		props.numbered and cell(10, if index <= 9 then tostring(index) else "", if on then nil else "muted"),
		cell(32, word, tone(one, on), "bold"),
		cell(150, one.title, quiet, "bold"),
		ui.row { grow = true, mono(one.text or "", quiet) },
		if one.snoozed then ui.row { hug = true, shrink = false, mono("snoozed", "muted") } else false,
		cell(56, age(one, props.now), if on then nil else "muted", nil, true),
	}
end

local function pair(props: Props, one: Problem, index: number): any
	local on = props.selected ~= nil and props.selected == one.id
	local word = format.mark(one.state)
	local quiet = if on then nil else "muted"
	return ui.column {
		key = `problem-{index}`,
		shrink = false,
		gap = "none",
		msg = props.event and { [props.event] = one.id },
		to = props.to,
		style = {
			padding = { 4, 8 },
			background = if on then "accent" else nil,
			color = if on then "accent-foreground" else nil,
		},
		ui.row {
			height = lines.HIGH,
			align = "center",
			style = { gap = 8 },
			cell(32, word, tone(one, on), "bold"),
			ui.row { grow = true, mono(one.title, if one.snoozed then quiet else nil, "bold") },
			cell(56, age(one, props.now), quiet, nil, true),
		},
		ui.row { height = lines.HIGH, align = "center", style = { gap = 8 }, cell(32, ""), ui.row { grow = true, mono(one.text or "", quiet) } },
	}
end

return component {
	title = "Console Problems",
	category = "Lists",
	icon = "triangle-alert",
	description = "What is wrong now, one line a problem with its state, title, detail and age, as a red strip or as pairs of lines.",
	when = "Beside `console-log`, with the problems Simple's `events` provider tells or your own: each leaves the list as it clears. For one of them in full use `console-problem`.",
	props = {
		["problems"] = "list of { id, state = fail|fire, title, text, since = unix seconds, snoozed }",
		["now"] = "unix seconds, for how long each has lasted",
		["event"] = "a click sends { [event] = id }",
		["to"] = "the mod to send it to",
		["selected"] = "the id of the one the cursor is on",
		["look"] = "`strip` (default), a line each on a tint, or `pairs`, two lines each for a narrow side",
		["most"] = "shows this many and counts the rest; default 6 in a strip",
		["numbered"] = "writes 1 to 9 before them, for keys that open them",
	},
	example = {
		now = 1782937080,
		problems = {
			{ id = "a", state = "fail", title = "shop #214", text = "CI failed in 4m 02s · test-linux, clippy", since = 1782936720 },
			{ id = "b", state = "fire", title = "Disk used", text = "build-1 95% · build-2 91%", since = 1782920640 },
			{ id = "c", state = "fire", title = "Low battery", text = "tablet 1%", since = 1782933060, snoozed = true },
		},
	},

	build = function(props: Props)
		local list = props.problems or {}
		if #list == 0 then
			return ui.column { shrink = false }
		end
		local pairs_look = props.look == "pairs"
		local most = props.most or (if pairs_look then 50 else 6)
		local drawn: { any } = {}
		for index, one in list do
			if index <= most then
				table.insert(drawn, if pairs_look then pair(props, one, index) else strip_line(props, one, index))
			end
		end
		if #list > most then
			table.insert(drawn, ui.row { height = lines.HIGH, shrink = false, align = "center", style = { padding = { 0, 8 } }, mono(`and {#list - most} more`, "muted") })
		end
		if pairs_look then
			return ui.column { shrink = false, gap = "none", table.unpack(drawn) }
		end
		return ui.column {
			shrink = false,
			gap = "none",
			style = { background = "danger/10", border = "top", border_color = "danger/50", padding = { 6, 0 } },
			table.unpack(drawn),
		}
	end,
}
