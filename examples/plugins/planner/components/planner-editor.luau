-- A single draft for a task, event, note or daily habit. The provider is
-- touched only on Save or to browse a different month in the date picker.
local date_picker = use "date-picker"
local segmented = use "segmented"

type Props = { draft: any, planner: any }

local function schedule(d: any, planner: any): Element
	local month = planner.month
	local quick = planner.quick_dates
	local timed = d.kind ~= "note" and d.date ~= ""
	return ui.column {
		gap = "normal",
		ui.row {
			align = "center",
			wrap = true,
			ui.text { "Date", class = "plan-label" },
			date_picker {
				title = month.title,
				weeks = month.weeks,
				previous = { month = -1 },
				next = { month = 1 },
				selected = d.date,
				value = if d.date ~= "" then d.date else nil,
				placeholder = "No date",
				event = "date",
				open = d.picking,
				toggle = "pick",
				dismiss = "dismiss",
			},
			ui.button { "Today", small = true, variant = "outline", msg = { date = quick.today } },
			ui.button { "Tomorrow", small = true, variant = "outline", msg = { date = quick.tomorrow } },
			ui.button { if d.kind == "note" then "No date" else "Inbox", small = true, variant = "ghost", msg = { date = "" } },
		},
		timed and ui.row {
			align = "center",
			wrap = true,
			ui.text { "Time", class = "plan-label" },
			ui.input { id = "plan-time", value = d.time, width = 94, placeholder = "HH:MM", change = { field = "time" } },
			ui.text { "Duration", class = "plan-label" },
			ui.input { id = "plan-duration", value = d.duration, width = 70, change = { field = "duration" } },
			ui.text { "minutes", class = "plan-muted" },
			ui.button { "All day", small = true, variant = "ghost", msg = { field = "time", value = "" } },
		},
		timed and ui.row {
			align = "center",
			wrap = true,
			ui.text { "Repeat", class = "plan-label" },
			segmented {
				selected = d.recurrence, event = "recurrence",
				options = {
					{ id = "none", label = "Never" },
					{ id = "daily", label = "Daily" },
					{ id = "weekly", label = "Weekly" },
					{ id = "monthly", label = "Monthly" },
				},
			},
		},
		timed and d.recurrence ~= "none" and ui.text { "Check it off to move it to the next date.", class = "plan-muted" },
	}
end

return component {
	title = "Planner Editor",
	category = "Planner",
	icon = "square-pen",
	description = "Edit a planner item, its schedule and notes.",
	example = { draft = { title = "", kind = "habit", goal = "3", body = "" }, planner = {} },
	styles = {
		[".plan-label"] = { size = "small", weight = "medium", color = "muted-foreground" },
		[".plan-form"] = { gap = 16, padding = { 8, 0 } },
		[".plan-problem"] = { color = "danger", size = "small" },
	},
	build = function(props: Props)
		local d = props.draft
		return ui.column {
			grow = true,
			ui.row {
				align = "center",
				ui.text { `{if d.id then "Edit" else "New"} {d.kind}`, size = "title", weight = "bold" },
				ui.spacer(),
				ui.button { "Cancel", variant = "ghost", msg = "cancel" },
				ui.button { "Save", variant = "primary", msg = "save" },
			},
			ui.column {
				class = "plan-form",
				grow = true,
				scroll = true,
				ui.input {
					id = "plan-title", value = d.title, placeholder = "Title",
					change = { field = "title" }, submit = { save = true },
				},
				d.problem and ui.text { d.problem, class = "plan-problem" },
				if d.kind == "habit" then ui.row {
					align = "center",
					ui.text { "Daily goal", class = "plan-label" },
					ui.input { id = "plan-goal", value = d.goal, width = 80, change = { field = "goal" } },
				} else schedule(d, props.planner),
				d.kind == "task" and not d.done and ui.row {
					align = "center",
					ui.text { "Status", class = "plan-label" },
					segmented {
						selected = d.status, event = "status",
						options = {
							{ id = "open", label = "Open" },
							{ id = "important", label = "Important" },
							{ id = "progress", label = "In progress" },
						},
					},
				},
				ui.input {
					id = "plan-body", value = d.body, multiline = true, prose = true,
					rows = if d.kind == "note" then 10 else 4, max_rows = 24,
					placeholder = if d.kind == "note" then "Write a note…" else "Details…",
					change = { field = "body" },
				},
				d.id and ui.row {
					align = "center",
					d.confirm and ui.text { "Delete permanently?", class = "plan-problem" },
					ui.button {
						if d.confirm then "Confirm delete" else "Delete…",
						variant = if d.confirm then "danger" else "outline",
						small = true, msg = "delete",
					},
					d.confirm and ui.button { "Keep", small = true, variant = "ghost", msg = "keep" },
				},
			},
		}
	end,
}
