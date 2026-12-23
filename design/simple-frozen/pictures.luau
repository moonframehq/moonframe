-- The windows the mockups beside this file show, as a chat's agent might have
-- built them. `mockups.luau` shows their pictures: draw them first (README.md).
local checkbox = use "checkbox"
local line_chart = use "line-chart"
local metric = use "metric"
local month_grid = use "month-grid"
local progress = use "progress"
local tbl = use "table"

local function page(title: string, detail: string, ...: any): any
	return ui.column { width = 560, height = 520, style = { background = "background", padding = { 24, 28 }, gap = 18 },
		ui.column { gap = "none", shrink = false, ui.text { title, size = "title", weight = "semibold" }, ui.text { detail, tone = "muted" } }, ... }
end
local function ticks(rows: { { any } }): any
	local out: { any } = {}
	for index, row in rows do
		out[index] = checkbox { label = row[1], description = row[2], checked = row[3] == true, msg = "x" }
	end
	return ui.column { style = { gap = 14 }, shrink = false, table.unpack(out) }
end

local function list(): any
	return page("Half marathon", "Lisbon · 14 March", ticks {
		{ "Week 1: 3 easy runs", "18 km in all", true }, { "Week 2: add a long run", "22 km", true },
		{ "Week 3: hills on Wednesday", "25 km", true }, { "Week 4: rest week", "16 km" },
		{ "Week 5: tempo on Thursday", "28 km" }, { "Week 6: 16 km long run", "32 km" }, { "Week 7: race pace", "30 km" },
	})
end
local function plan(): any
	local function run(id: string, day: string, what: string, km: string, pace: string): any
		return { id = id, day = day, what = what, km = km, pace = pace }
	end
	return page("Half marathon", "Lisbon · 14 March · week 6 of 12",
		ui.row { shrink = false, metric { label = "This week", value = "32 km", note = "+4 km" }, ui.spacer(), metric { label = "Long run", value = "16 km", note = "Sunday" }, ui.spacer(), metric { label = "Pace", value = "5:24", note = "Goal 5:15" } },
		line_chart { width = 450, height = 130, max = 40, ticks = { "40", "20", "0" }, labels = { "1", "2", "3", "4", "5", "6" }, series = { { name = "Plan", points = { 18, 22, 25, 16, 28, 32 }, dashed = true, color = "#9a9aa2" }, { name = "Run", points = { 17, 23, 26, 15, 29, 31 } } } },
		tbl { columns = { { key = "day", title = "Day", width = 60 }, { key = "what", title = "Run" }, { key = "km", title = "km", width = 50, align = "right" }, { key = "pace", title = "Pace", width = 60, align = "right" } },
			rows = { run("t", "Tue", "Easy", "7", "5:50"), run("w", "Wed", "Hills", "6", "5:40"), run("f", "Fri", "Tempo", "8", "5:10"), run("s", "Sun", "Long run", "16", "5:55") } })
end
local function calendar(): any
	local weeks: { any } = {}
	for week = 0, 4 do
		local days: { any } = {}
		for day = 1, 7 do
			local n = week * 7 + day
			local shown = if n > 31 then n - 31 else n
			days[day] = { id = `d{n}`, day = tostring(shown), outside = n > 31, today = n == 11, count = if day == 2 or day == 3 or day == 5 or day == 7 then 1 else 0 }
		end
		weeks[week + 1] = days
	end
	return page("March", "Every run, by day", month_grid { weeks = weeks, selected = "d14" },
		ui.row { shrink = false, align = "center", style = { background = "secondary", radius = 10, padding = 14, gap = 10 }, ui.icon { name = "flag", tone = "accent" }, ui.column { gap = "none", ui.text { "Lisbon half marathon", weight = "medium" }, ui.text { "Sunday 14 March · 9:00", size = "small", tone = "muted" } } })
end
local function budget(): any
	local function cost(id: string, what: string, planned: string, spent: string): any
		return { id = id, what = what, planned = planned, spent = spent }
	end
	return page("Kitchen budget", "€9,240 of €14,000 spent",
		progress { value = 0.66, width = 500, height = 8, tone = "success" },
		tbl { columns = { { key = "what", title = "What" }, { key = "planned", title = "Planned", width = 90, align = "right" }, { key = "spent", title = "Spent", width = 90, align = "right" } },
			rows = { cost("a", "Cabinets", "€5,200", "€5,480"), cost("b", "Worktop", "€2,100", "€1,960"), cost("c", "Oven and hob", "€1,900", "€1,800"), cost("d", "Tiles", "€900", "€0"), cost("e", "Electrician", "€1,400", "€0"), cost("f", "Plumber", "€1,100", "€0"), cost("g", "Paint", "€300", "€0"), cost("h", "Lights", "€1,100", "€0") } })
end
local function packing(): any
	return page("Packing for Kyoto", "Leaving 4 April", ui.row { align = "start", style = { gap = 40 },
		ticks { { "Passport", nil, true }, { "Rail pass", nil, true }, { "Yen, some cash", nil }, { "Adapter, type A", nil, true }, { "Pocket wifi", nil }, { "Rain jacket", nil }, { "Walking shoes", nil, true } },
		ticks { { "Camera", nil, true }, { "Spare battery", nil }, { "Medicine", nil, true }, { "Sunscreen", nil }, { "Book for the plane", nil }, { "Travel pillow", nil } } })
end
local function today(): any
	local function part(icon: string, title: string, detail: string): any
		return ui.row { align = "center", shrink = false, style = { background = "secondary", radius = 12, padding = 14, gap = 12 }, ui.icon { name = icon, tone = "accent" }, ui.column { grow = true, gap = "none", ui.text { title, weight = "medium" }, ui.text { detail, size = "small", tone = "muted" } } }
	end
	return page("Today", "What matters now",
		ui.row { shrink = false, metric { label = "To do", value = "4", note = "2 due today" }, ui.spacer(), metric { label = "Run", value = "8 km", note = "Tempo" }, ui.spacer(), metric { label = "Kitchen", value = "66%", note = "of the budget" } },
		ui.column { style = { gap = 8 }, part("phone", "Call the electrician", "Before noon"), part("footprints", "Tempo run, 8 km", "5:10 a kilometre"), part("plane", "Book the Kyoto hotel", "Price goes up on Friday"), part("book-open", "Read chapter 4", "Book club on Tuesday") })
end

-- `today` once its agent changed it.
local function ticked(): any
	return page("Today", "2 of 5 done", progress { value = 0.4, width = 500, height = 8 }, ticks {
		{ "Call the electrician", "Before noon", true }, { "Tempo run, 8 km", "5:10 a kilometre", true }, { "Book the Kyoto hotel", "Price goes up on Friday" },
		{ "Read chapter 4", "Book club on Tuesday" }, { "Pay the cabinet maker", "€280 left" },
	})
end

local variants: { any } = {}
for _, made in { { "list", list }, { "plan", plan }, { "calendar", calendar }, { "budget", budget }, { "packing", packing }, { "today", today }, { "ticked", ticked } } :: { { any } } do
	table.insert(variants, { name = made[1], note = "A window", body = made[2]() })
end
return { ask = "windows for the frozen UI mockups", width = 560, height = 520, variants = variants }
