-- Adapted from examples/daybook/components/daybook-calendar.luau for Simple's guarded activity.
-- Calendar view: switch between 3-day hourly time-blocking, Week hourly grid,
-- and full Month view, with drag-to-reschedule and click-to-inspect.

local nav_buttons = use "nav-buttons"
local pill = use "pill"
local segmented = use "segmented"
local week_calendar = use "week-calendar"

type Props = {
	planner: any,
	mode: string?,
	over_day: string?,
	height: number?,
}

local WEEKDAYS = { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" }

return component {
	title = "Planner Calendar",
	category = "Planner",
	icon = "calendar-days",
	description = "Time-blocked 3-day, Week, and Month calendar with drag-to-reschedule.",
	styles = {
		[".cal-title"] = { size = "title", weight = "bold" },
		[".cal-sub"] = { color = "muted-foreground" },
		[".cal-today-btn"] = { radius = 14, padding = { 5, 12 }, background = "list-hover", color = "muted-foreground" },
		[".cal-today-btn:hover"] = { background = "accent/12", color = "foreground" },
		[".cal-allday"] = { background = "muted", radius = 10, padding = { 6, 10 }, gap = 6 },
		[".cal-allday-label"] = { size = "small", color = "muted-foreground", weight = "medium" },
		[".cal-frame"] = { border = "none", radius = 12 },
	},
	example = { planner = { items = {}, day_details = {}, month = { title = "October 2026", weeks = {} }, today = "2026-10-31" } },

	build = function(props: Props)
		local planner = props.planner
		local mode = props.mode or "3days"
		local details: { any } = planner.day_details or {}

		local span = if mode == "week" then 7 else 3
		local visible_days: { any } = {}
		local visible_set: { [string]: boolean } = {}
		for i = 1, math.min(span, #details) do
			local d = details[i]
			visible_set[d.id] = true
			table.insert(visible_days, {
				id = d.id,
				label = if d.today then `Today {d.day}` else `{d.weekday} {d.day}`,
				today = d.today,
			})
		end

		local title = planner.month and planner.month.title or "Calendar"
		local subtitle = planner.subtitle or ""
		if mode ~= "month" and #details >= 1 then
			local first = details[1]
			local last = details[math.min(span, #details)]
			title = `{first.short_date} – {last.day}`
			subtitle = string.sub(first.id or "", 1, 4)
		end

		if mode == "month" then
			for _, week in planner.month.weeks do
				for _, day in week do
					visible_set[day.id] = true
				end
			end
		end

		local events: { any } = {}
		local untimed: { any } = {}
		local from_hour = 7
		local to_hour = 21
		for _, item in planner.items or {} do
			if not item.habit and item.date and visible_set[item.date] then
				local first_tag = item.tags and item.tags[1]
				if item.start_hour ~= nil then
					local start_h: number = item.start_hour
					local end_h: number = item.end_hour or math.min(24, start_h + 1)
					if mode ~= "month" then
						from_hour = math.min(from_hour, math.max(0, math.floor(start_h)))
						to_hour = math.max(to_hour, math.min(24, math.ceil(end_h)))
					end
					table.insert(events, {
						id = item.id,
						day = item.date,
						start = start_h,
						finish = end_h,
						title = item.title,
						caption = first_tag,
						time = item.time,
						mark = if item.kind == "event" then "calendar" elseif item.state == "done" then "circle-check" else "circle",
						tooltip = `{item.title}{if item.time then ` · {item.time}` else ""}`,
					})
				else
					-- Untimed tasks show in Month chips and in the All-day strip.
					if mode == "month" then
						table.insert(events, {
							id = item.id,
							day = item.date,
							-- Keep timed appointments first in the compact month.
							start = 24,
							finish = 24,
							title = item.title,
							mark = if item.kind == "note" then "file-text" elseif item.state == "done" then "circle-check" else "circle",
						})
					elseif item.state ~= "done" then
						table.insert(untimed, item)
					end
				end
			end
		end

		local back_msg: any = if mode == "month" then { month = -1 } elseif mode == "week" then { shift = -7 } else { shift = -3 }
		local next_msg: any = if mode == "month" then { month = 1 } elseif mode == "week" then { shift = 7 } else { shift = 3 }

		local header = ui.row {
			align = "start",
			ui.column {
				gap = "none",
				ui.text { title, class = "cal-title" },
				ui.text { subtitle, class = "cal-sub" },
			},
			ui.spacer(),
			ui.row {
				align = "center",
				gap = "small",
				segmented {
					selected = mode,
					event = "calendar_mode",
					small = true,
					options = {
						{ id = "3days", label = "3 days" },
						{ id = "week", label = "Week" },
						{ id = "month", label = "Month" },
					},
				},
				ui.row {
					class = "cal-today-btn",
					msg = { select = planner.today },
					to = "provider:planner",
					ui.text { "Today", size = "small", weight = "medium" },
				},
				nav_buttons { back = back_msg, forward = next_msg, to = "provider:planner", small = true },
			},
		}

		local allday_bar: Element? = nil
		if mode ~= "month" and #untimed > 0 then
			local chips: { Element } = { ui.text { "All day:", class = "cal-allday-label" } }
			for _, item in untimed do
				table.insert(chips, pill {
					label = `{item.title} · {item.when or ""}`,
					tone = "neutral",
					msg = { inspect = item.id },
				})
			end
			allday_bar = ui.row { class = "cal-allday", align = "center", scroll = "x", table.unpack(chips) }
		end

		local cal_view: Element
		if mode == "month" then
			-- Simple initially opens at chat height. Give every week room
			-- for its dates and chips, with scrolling on shorter windows.
			local weeks = planner.month.weeks
			local room = math.max(0, (props.height or 480) - 220)
			local most = if room >= #weeks * 110 then 2 else 1
			local height = math.max(room, #weeks * (60 + most * 26)) + 44
			cal_view = week_calendar {
				view = "month",
				height = height,
				header = false,
				weekdays = WEEKDAYS,
				weeks = weeks,
				events = events,
				event = "inspect",
				pick_day = "agenda",
				move = "cal_move",
				over = props.over_day,
				more = most,
			}
		else
			cal_view = week_calendar {
				view = "week",
				header = false,
				days = visible_days,
				events = events,
				hours = { from = from_hour, to = to_hour },
				hour_height = 68,
				column_width = if mode == "3days" then 166 else 144,
				gutter = 54,
				event = "inspect",
				pick_day = "agenda",
				move = "cal_move",
				over = props.over_day,
			}
		end

		return ui.column {
			grow = true,
			gap = "normal",
			header,
			allday_bar,
			ui.column { grow = true, class = "cal-frame", scroll = mode == "month", cal_view },
		}
	end,
}
