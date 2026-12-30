-- Daybook's day strip and task rows, also used for unscheduled items and notes.
local day_strip = use "day-strip"
local nav_buttons = use "nav-buttons"
local task_row = use "task-row"
local task_check = use "task-check"

type Props = { planner: any, page: string, quick: string, query: string }

local function entry(item: any, page: string, today: string): Element
	local note = item.kind == "note"
	local labels: { any } = {}
	if item.recurrence then
		table.insert(labels, { label = item.recurrence, tone = "neutral" })
	end
	if item.kind == "event" then
		table.insert(labels, { label = if item.time then `{item.duration or 60} min` else "All day", icon = "calendar" })
	end
	if item.overdue then
		table.insert(labels, { label = "Overdue", tone = "danger" })
	end
	local row = task_row {
		title = item.title,
		state = item.state,
		time = item.time,
		date = if page == "notes" or item.overdue then item.when else nil,
		due = item.due,
		tags = labels,
		leading = if note then ui.icon "file-text" else task_check {
			state = item.state,
			msg = { toggle = item.id },
			tooltip = if item.done then "Reopen" elseif item.recurrence then "Complete and advance" else "Complete",
		},
		msg = { inspect = item.id },
	}
	if page == "inbox" and not item.done then
		return ui.row {
			align = "center",
			ui.column { grow = true, row },
			ui.button { "Today", icon = "calendar", variant = "outline", small = true, msg = { schedule = item.id, date = today } },
		}
	end
	if note and item.body and item.body ~= "" then
		-- A note can exceed the byte limit for a text node. Only the row
		-- gets a preview. Full-text search and editing use the original.
		local cut = utf8.offset(item.body, 513)
		local preview = if cut then string.sub(item.body, 1, cut - 1) .. "…" else item.body
		return ui.column {
			gap = "none", msg = { inspect = item.id }, row,
			ui.text { preview, truncate = true, class = "plan-preview" },
		}
	end
	return row
end

-- Freeze the complete row, including its actions, so the list can reuse
-- the checked tree on each keystroke in the quick entry field.
local function freeze(row: unknown)
	if type(row) ~= "table" or table.isfrozen(row) then
		return
	end
	for _, child in row do
		freeze(child)
	end
	table.freeze(row)
end

local function ordered(a: any, b: any): boolean
	if a.done ~= b.done then
		return b.done == true
	end
	if a.date ~= b.date then
		return (a.date or "") < (b.date or "")
	end
	return (a.start_hour or 24) < (b.start_hour or 24)
end

local function matches(item: any, page: string, planner: any): boolean
	if item.habit then
		return false
	elseif page == "notes" then
		return item.kind == "note"
	elseif page == "inbox" then
		return item.kind ~= "note" and not item.date
	end
	return item.date == planner.selected or (planner.selected == planner.today and item.overdue == true)
end

return component {
	title = "Planner Agenda",
	category = "Planner",
	icon = "calendar-days",
	description = "Scheduled tasks, events and notes for a day, the inbox or the notebook.",
	example = { page = "agenda", planner = { items = {}, title = "Today", days = {}, subtitle = "Monday" }, quick = "", query = "" },
	styles = {
		[".plan-preview"] = { color = "muted-foreground", padding = { 0, 38, 6, 38 }, size = "small" },
		[".plan-capture"] = { padding = { 4, 8 }, background = "muted", radius = 10 },
		[".plan-plain"] = { border = "none", background = "background/0", shadow = "none" },
	},
	build = function(props: Props)
		local p, page = props.planner, props.page
		local day = page == "agenda"
		local notes = page == "notes"
		local items: { any } = ui.memo(`planner-items-{page}`, { p, props.query }, function()
			local items: { any } = {}
			local query = string.lower(props.query)
			for _, item in p.items do
				if not matches(item, page, p) then
					continue
				end
				if notes and query ~= "" and not string.find(string.lower(item.title .. " " .. (item.body or "")), query, 1, true) then
					continue
				end
				table.insert(items, item)
			end
			if not notes then
				table.sort(items, ordered)
			end
			return items
		end)
		return ui.column {
			grow = true,
			gap = "normal",
			ui.row {
				align = "center",
				ui.column {
					gap = "none",
					ui.text { if day then p.title elseif notes then "Notes" else "Inbox", size = "title", weight = "bold" },
					ui.text { if day then p.subtitle elseif notes then "All your planner notes" else "Tasks and events without a date", class = "plan-muted" },
				},
				ui.spacer(),
				day and ui.button { "Today", small = true, variant = "ghost", msg = { select = "today" } },
				day and nav_buttons { back = { shift = -1 }, forward = { shift = 1 }, small = true },
			},
			day and day_strip { days = p.days, selected = p.selected },
			ui.row {
				class = "plan-capture", align = "center",
				ui.icon { name = if notes then "search" else "plus", size = "small" },
				ui.input {
					id = `plan-{page}`, grow = true, class = "plan-plain",
					value = if notes then props.query else props.quick,
					placeholder = if notes then "Find a note…" else "Add a task and press Enter…",
					change = if notes then { search = true } else { quick = true },
					submit = if notes then nil else { capture = true },
				},
			},
			if #items == 0 then ui.text {
				if day then "Nothing scheduled." elseif not notes then "Your inbox is empty." elseif props.query ~= "" then "No matching notes." else "Create your first note above.",
				class = "plan-muted",
			} else ui.list {
				id = `plan-rows-{page}`, grow = true, count = #items,
				row_height = if notes then 82 else 60,
				row = function(i)
					local item = items[i]
					return ui.memo(`planner-row-{page}-{item.id}`, { item, p.today }, function()
						local row = entry(item, page, p.today)
						freeze(row)
						return row
					end)
				end,
			},
		}
	end,
}
