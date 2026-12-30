-- The form for a schedule, new or being edited: what it is called, whom it
-- tells, what, and when. `schedule-draft` holds what is in it.

local chips = use "chips"
local date_picker = use "date-picker"
local dropdown = use "dropdown"
local schedule_draft = use "schedule-draft"
local schedule_parts = use "schedule-parts"
local segmented = use "segmented"
local time_picker = use "time-picker"

type Props = {
	draft: any,
	chats: { [string]: string },
	zone: string?,
	days: { any },
	saving: boolean?,
	error: string?,
}

local TERMS = { "1d", "7d", "30d" }
local TIMES = { { hour = 9, minute = 0 }, { hour = 13, minute = 0 }, { hour = 17, minute = 0 } }

local function field(name: string, ...: any): Element
	return ui.column {
		key = `field-{(string.gsub(name, " ", "-"))}`, shrink = false, style = { gap = 6 },
		ui.text { name, size = "small", weight = "medium" }, ...,
	}
end

local function pick(draft: any, name: string, props: any, disabled: boolean?): Element
	props.disabled = props.disabled or disabled == true
	props.open = not props.disabled and draft.menu == name
	props.toggle = { draft_menu = name }
	props.dismiss = { draft_menu = false }
	props.event = `draft_{name}`
	return dropdown(props)
end

local function time(draft: any): Element
	return time_picker {
		hour = tonumber(string.sub(draft.time, 1, 2)), minute = tonumber(string.sub(draft.time, 4, 5)),
		step = 5, event = "draft_time", presets = TIMES,
	}
end

local function when(parts: any, drafts: any, props: Props): Element
	local draft = props.draft
	local saving = props.saving == true
	local body: { any } = {}
	if draft.runs == "days" then
		local options = {}
		for index, id in drafts.days do table.insert(options, { id = id, label = drafts.short[index] }) end
		local every = #draft.days == 7
		body = {
			ui.row {
				shrink = false, align = "center", wrap = true, style = { gap = 8 },
				chips { chips = options, selected = draft.days, event = "draft_day" },
				ui.button {
					if every then "Weekdays only" else "Every day", small = true, variant = "ghost",
					disabled = saving, msg = { draft_days = if every then "weekdays" else "all" },
				},
			},
			time(draft),
			draft.zone ~= props.zone and ui.row {
				shrink = false, align = "center", style = { gap = 8 },
				parts.note(`In {(string.gsub(draft.zone, "_", " "))} time.`),
				props.zone and ui.button { "Use my time zone", small = true, variant = "outline", disabled = saving, msg = { set = "zone", value = props.zone } },
			},
		}
	elseif draft.runs == "once" then
		local today = props.days[1] and props.days[1].id
		body = {
			ui.row {
				shrink = false,
				date_picker {
					toggle = { draft_menu = "date" }, open = not saving and draft.menu == "date", dismiss = { draft_menu = false },
					value = drafts.label(draft.date), selected = draft.date, event = "draft_date",
					title = drafts.month_title(draft.month), weeks = drafts.weeks(draft.month, today),
					previous = { draft_month = -1 }, next = { draft_month = 1 },
				},
			},
			time(draft),
		}
	elseif draft.runs == "every" then
		local units = { { id = "minutes", label = "minutes" }, { id = "hours", label = "hours" }, { id = "days", label = "days" } }
		if draft.unit == "seconds" then table.insert(units, { id = "seconds", label = "seconds" }) end
		local current = drafts.every_number(draft) or draft.every
		local function nudge(icon: string, next_value: number)
			local live = not saving and next_value >= 1 and next_value ~= current
			return ui.row {
				class = "schedule-every-button", align = "center",
				msg = if live then { set = "every", value = next_value } else nil,
				ui.icon { name = icon :: any, size = "small" },
			}
		end
		local classes = { "schedule-every" }
		if saving then table.insert(classes, "schedule-every-disabled") end
		body = {
			ui.row {
				shrink = false, align = "center", style = { gap = 8 },
				ui.row {
					class = classes, align = "center", hug = true,
					nudge("minus", current - 1),
					ui.input {
						class = "schedule-every-input", id = "every",
						value = draft.every_text or tostring(draft.every),
						change = { set = "every" }, disabled = saving, mono = true, width = 64,
					},
					nudge("plus", current + 1),
				},
				pick(draft, "unit", { options = units, selected = draft.unit, width = 140 }, saving),
			},
		}
	else
		body = { (parts.note "It waits in the list until you choose Run now.") }
	end
	return ui.column {
		key = "field-when", shrink = false, style = { gap = 10 },
		ui.text { "When", size = "small", weight = "medium" },
		ui.row {
			shrink = false,
			segmented {
				event = "draft_runs", selected = draft.runs,
				options = { { id = "days", label = "On days" }, { id = "every", label = "Every…" }, { id = "once", label = "Once" }, { id = "manual", label = "By hand" } },
			},
		},
		table.unpack(body),
	}
end

local function chat(parts: any, props: Props): Element
	local draft = props.draft
	local options: { any } = {}
	for id, title in props.chats do table.insert(options, { id = id, label = title }) end
	table.sort(options, function(a: any, b: any)
		if a.label ~= b.label then return a.label < b.label end
		return a.id < b.id
	end)
	return field(
		"Chat",
		ui.row {
			shrink = false,
			pick(draft, "chat", {
				icon = "message-circle", options = options, selected = draft.chat, disabled = #options == 0,
				placeholder = if #options == 0 then "No open chat" else "Choose a chat", width = 320, max_height = 280,
			}, props.saving),
		},
		draft.kind == "wake_conversation" and parts.note "Its agent gets one turn each time, at most 10 a day, while Simple is open."
	)
end

local function lasts(parts: any, draft: any, saving: boolean?): Element
	local options: { any } = {}
	if not table.find(TERMS, draft.lasts) then table.insert(options, { id = draft.lasts, label = parts.term(draft.lasts) }) end
	for _, term in TERMS do table.insert(options, { id = term, label = parts.term(term) }) end
	return field(
		"Stops after",
		ui.row { shrink = false, pick(draft, "lasts", { options = options, selected = draft.lasts, width = 160 }, saving) },
		parts.note "Counted from when you save it."
	)
end

-- What will happen, in the words the list uses.
local function preview(parts: any, drafts: any, props: Props): string
	local draft = props.draft
	local trigger = drafts.trigger(draft)
	local rule: string
	if trigger.kind == "at" then
		rule = `Once, on {drafts.label(draft.date)} at {parts.clock(draft.time)}`
	elseif trigger.kind == "calendar" and #draft.days == 0 then
		return "Choose at least one day."
	elseif trigger.kind == "every" and (trigger.seconds < 60 or trigger.seconds > 2592000) then
		return if draft.every_text and string.match(draft.every_text, "%S") and not drafts.every_number(draft)
			then "Enter a whole number."
			else "Choose from every minute to every 30 days."
	else
		rule = parts.rule({ trigger = trigger }, props.zone)
	end
	local where = draft.chat and props.chats[draft.chat]
	where = if where then `“{where}”` else "a chat"
	local does = if draft.kind == "notify" then "tells you" elseif draft.kind == "chat" then `posts in {where}` else `asks {where}`
	local stops = if draft.kind == "wake_conversation" and draft.runs ~= "once" and draft.mode == "once" then " Stops after asking once." else ""
	if not draft.source then return `{rule}, {if draft.kind == "notify" then "reminds you" else does}.{stops}` end
	local only = if draft.only == "changed" then " if something is new" elseif draft.only == "failure" then " if that fails" else ""
	return `{rule}, checks {parts.source { action = { input = { source = draft.source } } }} and {does}{only}.{stops}`
end

return component {
	title = "Schedule Form",
	category = "Simple",
	icon = "calendar-clock",
	description = "The form for a schedule, new or being edited: its name, whom it tells and what, and when it runs.",
	when = "Simple's Schedules page only. Its controls send what `schedule-draft` hears, and its buttons `\"cancel\"` and `\"save\"`.",
	props = {
		["draft"] = "what is in it, from `schedule-draft`",
		["chats"] = "the open chats: titles by id",
		["zone"] = "the user's time zone",
		["days"] = "the seven days from today",
		["saving"] = "it waits for the scheduler's answer",
		["error"] = "why it could not be saved",
	},
	styles = {
		[".schedule-form"] = { background = "card", border = "all", border_color = "border", radius = 14, padding = 20, gap = 18 },
		[".schedule-preview"] = { background = "secondary/60", radius = 9, padding = { 9, 12 }, gap = 10 },
		[".schedule-every"] = { gap = 0, radius = 6, border = "all", border_color = "border", background = "background" },
		[".schedule-every-button"] = { padding = { 4, 6 }, color = "muted-foreground", radius = 5 },
		[".schedule-every-button:hover"] = { background = "list-hover", color = "foreground" },
		[".schedule-every-input"] = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 6 } },
		[".schedule-every-disabled"] = { opacity = 0.45 },
	},
	example = {
		days = { { id = "2026-12-27" }, { id = "2026-12-28" } },
		zone = "UTC",
		chats = { ["1-1"] = "Release notes" },
		draft = {
			kind = "wake_conversation", title = "Morning check", text = "Look for new issues and sum them up.", chat = "1-1", lasts = "30d",
			runs = "days", days = { "mon", "tue", "wed", "thu", "fri" }, time = "09:00", zone = "UTC",
			every = 1, unit = "hours", date = "2026-12-28", month = "2026-12",
		},
	},

	build = function(props: Props)
		local parts: any = schedule_parts {}
		local drafts: any = schedule_draft {}
		local draft = props.draft
		local wakes = draft.kind == "wake_conversation"
		local kinds = { { id = "notify", label = "Remind me", icon = "bell" }, { id = "wake_conversation", label = "Ask a chat", icon = "sparkles" } }
		-- Only an agent makes one of these; it can be kept.
		if draft.was == "chat" then table.insert(kinds, { id = "chat", label = "Post in a chat", icon = "message-circle" }) end
		local why = drafts.missing(draft, props.chats, props.days[1] and props.days[1].id)
		local off = draft.state and draft.state ~= "active"
		local saving = props.saving == true
		local save = if saving then "Saving…" elseif off then "Save and turn on" else "Save"
		return ui.column {
			class = "schedule-form", shrink = false,
			field("Name", ui.input { id = "schedule-title", focus = draft.job_id == nil, disabled = saving, change = { set = "title" }, value = draft.title, placeholder = "Plan the day" }),
			field("What it does", ui.row { shrink = false, segmented { event = "draft_kind", selected = draft.kind, options = kinds } }),
			draft.kind ~= "notify" and chat(parts, props),
			(wakes or not draft.source) and field(
				if wakes then "What to ask" else "Reminder",
				ui.input {
					id = "schedule-text", disabled = saving, change = { set = "text" }, value = draft.text, multiline = true, rows = 3, max_rows = 12,
					placeholder = if wakes then "Look for new issues and sum them up." else "Pick the three things that matter today.",
				}
			),
			wakes and draft.message and field(
				"Reminder sent with it",
				ui.input { id = "schedule-message", disabled = saving, change = { set = "message" }, value = draft.message, multiline = true, rows = 2, max_rows = 6 }
			),
			when(parts, drafts, props),
			wakes and draft.runs ~= "once" and lasts(parts, draft, saving),
			ui.row {
				class = "schedule-preview", shrink = false, align = "center",
				ui.icon { name = "calendar-clock", size = 15, tone = "muted" },
				ui.text { preview(parts, drafts, props), size = "small", wrap = true },
			},
			props.error and parts.note(props.error, "danger"),
			ui.row {
				shrink = false, align = "center",
				why and why ~= "" and parts.note(why),
				ui.spacer(),
				ui.button { "Cancel", variant = "ghost", msg = "cancel" },
				ui.button { save, variant = "primary", msg = "save", disabled = why ~= nil or saving },
			},
		}
	end,
}
