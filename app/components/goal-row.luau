-- One goal on a page of them: its name and how it goes, the figure that
-- says how far it is, the work put in lately, and who is on it.

type Props = {
	title: string,
	detail: string?,
	status: string?,
	tone: string?,
	value: string,
	of: string?,
	progress: number?,
	measure: string?,
	note: string?,
	effort: { number }?,
	effort_note: string?,
	who: string?,
	ask: string?,
	msg: any,
	ask_msg: any,
	to: string?,
	narrow: boolean?,
}

local TONES = { success = true, warning = true, danger = true, accent = true, muted = true }
local METER, BARS, BAR = 260, 34, 22

return component {
	title = "Goal Row",
	category = "Lists",
	icon = "target",
	description = "A goal in a list: its name and state, a large figure with a bar toward its target and what it measures, bars of recent work, and who is on it.",
	when = "A page of goals, targets or key results, stacked under `section` headings, where each has one figure that says how far it is. For a project with members and a due date use `project-card`; for one figure in a dashboard use `stat-tile` or `kpi-cell`; for a quota use `usage-bar`.",
	props = {
		["title"] = "the goal",
		["detail"] = 'a muted line under it ("0 of 3 finish lines")',
		["status"] = 'how it goes ("Slipping", "On track")',
		["tone"] = "the status's colour: success, warning, danger, accent or muted (default plain)",
		["value"] = 'the figure now, as text ("85%")',
		["of"] = 'its target, as text ("of 100%", "aim 0")',
		["progress"] = "0 to 1: a bar under the figure; none when a bar would mean nothing",
		["measure"] = "what the figure counts",
		["note"] = 'a muted line under that ("Further away than last time")',
		["effort"] = "work by period, oldest first, as small bars; the last, still running, is fainter",
		["effort_note"] = 'a line under the bars ("52 hours, 9% of all")',
		["who"] = 'who is on it ("Nobody working")',
		["ask"] = 'what waits on the user ("3 for you")',
		["msg"] = "message a click on the row sends",
		["ask_msg"] = "message a click on `ask` sends (default `msg`)",
		["to"] = "mod to send them to, if not the drawing one",
		["narrow"] = "stack its parts, for less than about 720 pixels",
	},
	styles = {
		[".goal-row"] = { padding = { 18, 0 }, gap = 28, border = "bottom", border_color = "border" },
		[".goal-row-title"] = { weight = "semibold" },
		[".goal-row-quiet"] = { color = "muted-foreground", size = "small" },
		[".goal-row-value"] = { size = "title", weight = "semibold" },
		[".goal-row-track"] = { background = "muted-foreground/30", radius = 999 },
		[".goal-row-fill"] = { background = "foreground", radius = 999 },
		[".goal-row-bar"] = { background = "muted-foreground" },
		[".goal-row-now"] = { opacity = 0.5 },
		[".goal-row-bars"] = { border = "bottom", border_color = "muted-foreground/40", gap = 2 },
		[".goal-row-ask"] = { color = "accent", size = "small" },
		[".goal-row-ask:hover"] = { opacity = 0.75 },
	},
	example = {
		title = "Prove it is the best",
		detail = "0 of 4 finish lines",
		status = "Slipping",
		tone = "warning",
		value = "85%",
		of = "of 100%",
		progress = 0.85,
		measure = "Reads answered at 80 a second",
		note = "100% built, not out yet",
		effort = { 20, 48, 44 },
		effort_note = "162 hours, 29% of all",
		who = "1 working now",
		ask = "2 for you",
	},

	build = function(props: Props)
		local bars: { any } = {}
		local most = 0
		for _, value in props.effort or {} do
			most = math.max(most, value)
		end
		for index, value in props.effort or {} do
			table.insert(bars, ui.row {
				class = if index == #(props.effort :: { number }) then "goal-row-bar goal-row-now" else "goal-row-bar",
				width = BAR,
				height = if most > 0 then math.max(1, value / most * BARS) else 1,
			})
		end
		local tone = if props.tone and TONES[props.tone] then props.tone else "normal"
		local stack: (any) -> any = if props.narrow then ui.column else ui.row
		local side = if props.narrow then nil else 190
		return stack {
			class = "goal-row",
			align = "start",
			msg = props.msg,
			to = props.to,
			ui.column {
				width = side,
				shrink = false,
				gap = "small",
				ui.text { props.title, class = "goal-row-title" },
				props.detail and ui.text { props.detail, class = "goal-row-quiet" },
				props.status and ui.text { props.status, tone = tone :: any },
			},
			ui.column {
				grow = not props.narrow,
				width = if props.narrow then nil else 0,
				-- Stacked, each bar is as long as the next.
				self_align = if props.narrow then "stretch" else nil,
				gap = "small",
				ui.row {
					align = "end",
					gap = "small",
					ui.text { props.value, class = "goal-row-value" },
					props.of and ui.row { style = { padding = { bottom = 3 } }, ui.text { props.of, class = "goal-row-quiet" } },
				},
				props.progress and ui.row {
					class = "goal-row-track",
					max_width = METER,
					height = 4,
					-- A share of the track, which narrows with its column.
					ui.row { class = "goal-row-fill", area = { left = 0, top = 0, width = math.clamp(props.progress, 0, 1), height = 1 } },
				},
				props.measure and ui.text { props.measure },
				props.note and ui.text { props.note, class = "goal-row-quiet" },
			},
			#bars > 0 and ui.column {
				width = 150,
				shrink = false,
				gap = "small",
				ui.row { class = "goal-row-bars", height = BARS + 1, align = "end", justify = "end", table.unpack(bars) },
				props.effort_note and ui.text { props.effort_note, class = "goal-row-quiet" },
			},
			(props.who or props.ask) and ui.column {
				width = if props.narrow then nil else 110,
				shrink = false,
				align = if props.narrow then "start" else "end",
				gap = "small",
				props.who and ui.text { props.who, class = "goal-row-quiet" },
				props.ask and ui.row {
					class = "goal-row-ask",
					msg = props.ask_msg or props.msg,
					to = props.to,
					ui.text { props.ask },
				},
			},
		}
	end,
}
