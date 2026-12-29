-- A change to the schedules that waits for the user: one sentence that says
-- what it does, the words the agent will be given, and the rest under Details.

local key_values = use "key-values"
local schedule_parts = use "schedule-parts"

type Props = { review: any, zone: string?, days: { any }, chat: string?, color: string?, open: boolean?, ends: any? }

local ASKS: { [string]: string } = {
	create = "New schedule",
	edit = "Changes this schedule",
	pause = "Asks to pause this schedule",
	resume = "Asks to resume this schedule",
	delete = "Asks to delete this schedule",
	run_now = "Asks to run this schedule now",
}

local function sentence(parts: any, plan: any, rule: string, chat: string?): string
	local d = plan.delivery
	local wakes = d.kind == "wake_conversation"
	local to = if chat then `“{chat}”` else "that proposed it"
	local ends = if wakes then `wake the chat {to} and tell it:` elseif d.kind == "notify" then "tell you" else `post it in the chat {to}`
	if plan.action.id == "reminder" then
		return `{rule}, {if wakes then ends elseif d.kind == "notify" then "remind you:" else `{ends}:`}`
	end
	local check = `{rule}, check {parts.source(plan)}`
	if d.when == "changed" then return `{check}. If {if parts.stream(plan) then "new events came" else "something is new"}, {ends}` .. (if wakes then "" else ".") end
	if d.when == "failure" then return `{check}. If that fails, {ends}` .. (if wakes then "" else ".") end
	return `{check} and {ends}` .. (if wakes then "" else ".")
end

-- Whose events a review lets the schedule read: another plugin may take the
-- name of the one that published them before.
local function publisher(parts: any, r: any): { any }
	if r.operation == "pause" or r.operation == "delete" or not parts.stream(r.plan) then return {} end
	return {
		parts.fact("puzzle", "Plugin", if r.package then `Installed at {r.package}` else "Not from an installed plugin: a part of the app, or a mod of your own"),
		parts.note(if r.plan.delivery.kind == "wake_conversation"
			then "Several new events wake the chat once, with the newest. What it says is up to the plugin, so the agent gets it as untrusted data."
			else "Several new events between two checks count as one, and the newest is shown."),
	}
end

local function details(plan: any, r: any): Element
	local d, pin, rows = plan.delivery, r.identity, {}
	local function add(label: string, value: string?)
		if value and value ~= "" then table.insert(rows, { label, value }) end
	end
	add("Time zone", plan.trigger.zone)
	add("Missed runs", if plan.missed == "skip" then "Skipped" else "Caught up once")
	if plan.baseline then
		add("Starts from", if plan.baseline == "include_existing" then "What is there already" else "What is new after you approve")
	end
	if d.kind == "wake_conversation" then
		add("Repeats", if d.mode == "once" then "Wakes the chat once" else "Wakes the chat each time")
		add("Limit", `One turn, up to {d.limits.wall_seconds} seconds, 10 a day in a chat`)
		add("While closed", "Waits until Simple is open")
	end
	if pin then
		add("Model", if pin.model == "" then "Default" else pin.model)
		add("Folder", pin.cwd)
		add("Chat ID", pin.chat)
	end
	return key_values { rows = rows, width = 110 }
end

return component {
	title = "Schedule Request",
	category = "Simple",
	icon = "calendar-plus",
	description = "A proposed change to the schedules: what it does in a sentence, the words an agent gets, and Approve or Decline.",
	when = "Simple's Schedules page only. It hears `{ scheduler = \"approve\", review_id, identity }`, `{ scheduler = \"decline\", review_id }` and `{ details = review_id }`.",
	props = {
		["review"] = "the review as the scheduler gives it, with the chat's `identity`, or `blocked` with why it cannot be approved",
		["zone"] = "the user's time zone",
		["days"] = "the seven days from today",
		["chat"] = "the title of the chat it is for",
		["color"] = "its own, as in the week",
		["open"] = "its details show",
		["ends"] = "when the schedule it changes ends, if it does",
	},
	styles = {
		[".schedule-request"] = { background = "accent/8", border = "all", border_color = "accent/35", radius = 14, padding = 18, gap = 14 },
	},
	example = {
		days = { { id = "2026-12-27" }, { id = "2026-12-28" } },
		zone = "America/Los_Angeles",
		chat = "NASA launches",
		review = {
			review_id = "r", operation = "create", permissions = {}, warnings = {},
			expires = { day = "2026-12-27", date = "Dec 27", weekday = "Sun", time = "4:29", half = "PM" },
			next = { day = "2026-12-28", date = "Dec 28", weekday = "Mon", time = "9:00", half = "AM" },
			identity = { chat = "1-1", agent = "claude", model = "", mode = "default" },
			plan = {
				title = "NASA news, every morning",
				trigger = { kind = "calendar", days = "daily", time = "09:00", zone = "America/Los_Angeles" },
				action = { id = "source.latest", input = { source = "simple-feeds" } },
				delivery = { kind = "wake_conversation", when = "changed", mode = "repeat", instruction = "Sum up the new articles in a few lines.", expires_in = "30d", limits = { turns = 1, wall_seconds = 300 } },
			},
		},
	},

	build = function(props: Props)
		local parts: any = schedule_parts {}
		local r = props.review
		local plan, pin = r.plan, r.identity
		local body: { any } = {}
		for _, text in parts.said(plan) do
			table.insert(body, (parts.quote(text)))
		end
		local facts: { any } = {}
		if r.next then table.insert(facts, (parts.fact("clock", if r.operation == "create" then "First run" else "Next run", parts.stamp(r.next, props.days)))) end
		-- Only these start its time anew: any other leaves the end it has.
		if plan.delivery.expires_in and (r.operation == "create" or r.operation == "edit") then
			table.insert(facts, (parts.fact("calendar", "Lasts", `{parts.term(plan.delivery.expires_in)} from your approval`)))
		elseif props.ends and r.operation ~= "delete" then
			table.insert(facts, (parts.fact("calendar", "Ends", parts.stamp(props.ends, props.days))))
		end
		if pin and pin.agent then
			table.insert(facts, (parts.fact("bot", "Agent", string.upper(string.sub(pin.agent, 1, 1)) .. string.sub(pin.agent, 2) .. (if pin.mode and pin.mode ~= "" then `, in {pin.mode} mode` else ""))))
		end
		for _, line in publisher(parts, r) do table.insert(facts, line) end
		for _, warning in r.warnings or {} do
			-- The limit on wakes is the same for all: it is no warning.
			if string.sub(warning, 1, 14) ~= "One agent turn" then table.insert(facts, (parts.note(warning, "warning"))) end
		end
		return ui.column {
			key = `request-{r.review_id}`, class = "schedule-request", shrink = false,
			ui.row {
				align = "center", shrink = false, style = { gap = 12 },
				parts.tile(plan, props.color, 40),
				ui.column {
					grow = true, style = { gap = 2 },
					ui.text { plan.title, size = "large", weight = "semibold", wrap = true },
					parts.note(ASKS[r.operation] or "Asks for a change", "accent"),
				},
				r.expires and ui.text { `Answer by {parts.hour(r.expires)}`, size = "small", tone = "muted" },
			},
			ui.text { sentence(parts, plan, parts.rule(plan, props.zone, r.next), props.chat), wrap = true },
			#body > 0 and ui.column { shrink = false, style = { gap = 8 }, table.unpack(body) },
			#facts > 0 and ui.column { shrink = false, style = { gap = 8 }, table.unpack(facts) },
			props.open and details(plan, r),
			r.blocked and parts.note(r.blocked, "danger"),
			ui.row {
				align = "center", shrink = false,
				ui.button { "Details", small = true, variant = "ghost", icon = if props.open then "chevron-up" else "chevron-down", msg = { details = r.review_id } },
				ui.spacer(),
				ui.button { "Decline", variant = "ghost", msg = { scheduler = "decline", review_id = r.review_id } },
				not r.blocked and ui.button { "Approve", variant = "primary", msg = { scheduler = "approve", review_id = r.review_id, identity = pin } },
			},
		}
	end,
}
