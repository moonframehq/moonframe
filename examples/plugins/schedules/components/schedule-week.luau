-- The seven days from today with what runs on each: columns side by side, or
-- one under the other where the window is narrow. What waits for approval
-- shows by its outline, so its place is seen before it is approved.

local schedule_parts = use "schedule-parts"

type Props = { days: { any }, jobs: { any }, colors: { [string]: string }?, selected: string?, narrow: boolean? }

local function chip(parts: any, ink: string, job: any, run: any, selected: boolean): Element
	local at = if run.often then parts.rule(job.plan) else parts.hour(run)
	return ui.column {
		-- Also what a screen reader says of it.
		class = "schedule-chip", shrink = false, tooltip = `{job.title}, {at}` .. (if job.waits then ", waits for your approval" else ""),
		msg = if job.waits then { details = job.job_id } else { open = job.job_id },
		style = if job.waits
			then { background = ink .. "10", border = "all", border_color = ink .. "99" }
			else { background = ink .. (if selected then "4d" else "22") },
		ui.text { at, size = 11, weight = "semibold", truncate = true, style = { color = ink } },
		ui.text { job.title, size = 12, weight = "medium", truncate = true },
	}
end

-- Runs that repeat through the day come first, then by the clock.
local function minutes(run: any): number
	if run.often then return -1 end
	local h, m = string.match(run.time, "(%d+):(%d+)")
	return (tonumber(h) or 0) % 12 * 60 + (tonumber(m) or 0) + (if run.half == "PM" then 720 else 0)
end

return component {
	title = "Schedule Week",
	category = "Simple",
	icon = "calendar-days",
	description = "The next seven days, with every run of every schedule on its day.",
	when = "Simple's Schedules page only. A click on a run sends `{ open = job_id }`. For meetings with a length use `week-calendar`.",
	props = {
		["days"] = "the seven days from today: { id, label, short, number }",
		["jobs"] = "the jobs, each with its `week`: { day, time, half } or { day, often = true }. One with `waits` is not approved yet",
		["colors"] = "each job's color, by its id",
		["selected"] = "the id of the job that is open",
		["narrow"] = "the days one under the other",
	},
	styles = {
		[".schedule-day"] = { background = "secondary/45", radius = 12, padding = 8, gap = 6 },
		[".schedule-today"] = { background = "accent/9" },
		[".schedule-chip"] = { radius = 8, padding = { 6, 8 }, gap = 1 },
		[".schedule-chip:hover"] = { opacity = 0.8 },
	},
	example = {
		days = { { id = "a", short = "Sun", number = "27" }, { id = "b", short = "Mon", number = "28" } },
		jobs = { { job_id = "x", title = "Take a break", plan = {}, week = { { day = "b", time = "3:00", half = "PM" } } } },
	},

	build = function(props: Props)
		local parts: any = schedule_parts {}
		local on: { [string]: { any } } = {}
		for _, job in props.jobs do
			for _, run in job.week or {} do
				on[run.day] = on[run.day] or {}
				table.insert(on[run.day], { job = job, run = run, at = minutes(run) })
			end
		end
		local columns: { any } = {}
		for index, day in props.days do
			local runs = on[day.id] or {}
			table.sort(runs, function(a: any, b: any)
				if a.at ~= b.at then return a.at < b.at end
				return a.job.job_id < b.job.job_id
			end)
			local chips: { any } = {}
			for _, one in runs do
				table.insert(chips, chip(parts, (props.colors or {})[one.job.job_id] or "#4685eb", one.job, one.run, one.job.job_id == props.selected))
			end
			if props.narrow and #chips == 0 then continue end
			table.insert(columns, ui.column {
				key = `day-{day.id}`, grow = not props.narrow, shrink = props.narrow ~= true,
				class = if index == 1 then { "schedule-day", "schedule-today" } else "schedule-day",
				ui.row {
					align = "center", shrink = false,
					ui.text { if index == 1 then "Today" else day.short, size = "small", tone = "muted" }, ui.spacer(),
					ui.text { day.number, weight = "semibold", tone = if index == 1 then "accent" else nil },
				},
				table.unpack(chips),
			})
		end
		if #columns == 0 then return parts.note "Nothing runs in the next seven days." end
		if props.narrow then return ui.column { shrink = false, style = { gap = 8 }, table.unpack(columns) } end
		return ui.row { class = "schedule-week", shrink = false, align = "stretch", style = { gap = 8 }, table.unpack(columns) }
	end,
}
