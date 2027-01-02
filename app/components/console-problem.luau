-- One problem in full: how long it has lasted, each thing it is about with
-- its number as a bar, facts of your own, what can be done, and its past.

local console_format = use "console-format"
local console_lines = use "console-lines"
local format: any = console_format {}
local lines: any = console_lines {}
local mono, cell = lines.mono, lines.cell

type Member = { name: string, value: number?, percent: boolean?, since: number? }
type Past = { at: number, state: string?, text: string? }
type Problem = {
	title: string,
	state: string,
	text: string?,
	since: number?,
	members: { Member }?,
	past: { Past }?,
}

type Props = {
	problem: Problem,
	now: number?,
	zone: number?,
	today: number?,
	facts: { { any } }?,
	actions: { { any } }?,
	to: string?,
}

local BAR = 200

local function row(...: any): any
	return ui.row { height = lines.HIGH, shrink = false, align = "center", style = { gap = 8, padding = { 0, 8 } }, ... }
end

local function fit(...: any): any
	return ui.row { hug = true, shrink = false, mono(...) }
end

local function gap(height: number): any
	return ui.row { height = height, shrink = false }
end

local function number(one: Member): string
	local value = one.value
	if not value then
		return ""
	end
	local text = if math.abs(value) >= 10 or value % 1 == 0 then string.format("%.0f", value) else string.format("%.1f", value)
	return if one.percent then `{text}%` else text
end

local function member(one: Member, now: number?): any
	local value = one.value or 0
	return row(
		cell(120, one.name),
		-- Only a percentage has an end to draw a bar to.
		one.percent and ui.row {
			width = BAR,
			height = 8,
			shrink = false,
			style = { background = "muted-foreground/20" },
			ui.row { width = math.floor(math.clamp(value, 0, 100) / 100 * BAR), height = 8, shrink = false, style = { background = "danger" } },
		},
		cell(44, number(one), nil, "bold", true),
		ui.row { grow = true, mono(if one.since and now then `for {format.span(now - one.since)}` else "", "muted") }
	)
end

return component {
	title = "Console Problem",
	category = "Lists",
	icon = "circle-alert",
	description = "One problem opened: its age, a bar for each machine or service it is about, facts, actions, and what happened before.",
	when = "The one the cursor is on in `console-problems`, opened in place of the log or beside it. Takes one of its entries as it is.",
	props = {
		["problem"] = "{ title, state, text, since, members = { { name, value, percent, since } }, past = { { at, state, text } } }",
		["now"] = "unix seconds, for how long it has lasted",
		["zone"] = "`app.clock.zone`, for its past's times",
		["today"] = "`app.clock.day`: older times say their date",
		["facts"] = "more lines of your own: { { \"Branch\", \"fix-totals\" } }",
		["actions"] = "{ { \"o\", \"open\", msg } }: a key, what it does, and what a click sends",
		["to"] = "the mod the clicks go to",
	},
	example = {
		now = 1782937080,
		today = 20635,
		facts = { { "Rule", "over 85% for 5 minutes" } },
		actions = { { "o", "open", "open" }, { "z", "snooze", "snooze" } },
		problem = {
			title = "Disk used",
			state = "fire",
			since = 1782920640,
			members = {
				{ name = "build-1", value = 95.2, percent = true, since = 1782920640 },
				{ name = "build-2", value = 91, percent = true, since = 1782930000 },
			},
			past = {
				{ at = 1782930000, state = "fire", text = "build-2 91%" },
				{ at = 1782920640, state = "fire", text = "build-1 95%" },
				{ at = 1782800000, state = "ok", text = "build-1" },
			},
		},
	},

	build = function(props: Props)
		local one = props.problem
		local said = if one.state == "fail" then "failing" else "firing"
		local age = if one.since and props.now then `{said} for {format.span(props.now - one.since)}` else said
		local drawn: { any } = {}
		for _, name in one.members or {} do
			table.insert(drawn, (member(name, props.now)))
		end
		if #drawn > 0 then
			table.insert(drawn, gap(8))
		elseif one.text and one.text ~= "" then
			table.insert(drawn, ui.row { shrink = false, style = { padding = { 0, 8, 8, 8 } }, ui.text { one.text, size = lines.SIZE, wrap = true, style = { font = "mono" } } })
		end
		for _, fact in props.facts or {} do
			table.insert(drawn, row(cell(120, fact[1], "muted"), ui.row { grow = true, mono(fact[2]) }))
		end
		if props.actions and #props.actions > 0 then
			local acts: { any } = {}
			for _, act in props.actions do
				table.insert(acts, ui.row {
					hug = true,
					shrink = false,
					msg = act[3],
					to = props.to,
					style = { gap = 5 },
					mono(act[1], nil, "bold"),
					mono(act[2], "accent"),
				})
			end
			table.insert(drawn, ui.row { height = 26, shrink = false, align = "center", style = { gap = 14, padding = { 0, 8 } }, table.unpack(acts) })
		end
		local past = one.past or {}
		if #past > 0 then
			table.insert(drawn, gap(8))
			table.insert(drawn, (lines.rule(mono("BEFORE", "muted", "bold"))))
			table.insert(drawn, gap(4))
		end
		for _, was in past do
			local word, tone = format.mark(was.state)
			local of_it = format.day(was.at, props.zone)
			table.insert(drawn, row(
				cell(74, if props.today and of_it ~= props.today then format.date(of_it) else "", "muted"),
				cell(38, format.clock(was.at, props.zone), "muted"),
				cell(32, word, tone, "bold"),
				ui.row { grow = true, mono(was.text or "", if format.bad(was.state) then nil else "muted") }
			))
		end
		return ui.column {
			grow = true,
			gap = "none",
			lines.rule(ui.row { shrink = true, hug = true, mono(one.title, nil, "bold") }, ui.spacer(), fit(age, "danger")),
			ui.column { grow = true, scroll = true, gap = "none", style = { padding = { 6, 0 } }, table.unpack(drawn) },
		}
	end,
}
