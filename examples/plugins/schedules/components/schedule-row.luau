-- A schedule in the list: when it runs next, what it is, and, opened, all of
-- it: its words, where it goes, what it did lately, and what can be done.

local icon_button = use "icon-button"
local schedule_parts = use "schedule-parts"

type Props = {
	job: any,
	zone: string?,
	days: { any },
	chat: string?,
	color: string?,
	lead: string?,
	open: boolean?,
	runs: { any }?,
	busy: boolean?,
	asking: boolean?,
}

local STATES: { [string]: string } = { paused = "Paused", expired = "Ended", disarmed = "Done", attention = "Needs attention" }

-- What a run came to, in a few words, and the color of its dot.
local function outcome(item: any, delivery: any, chat: string?): (string, string, string?)
	local kind, sent = delivery.kind, item.deliveries[1]
	local failed = item.run.state == "failed"
	-- A check that failed says why itself: it may have delivered nothing.
	local trouble = if failed then item.run.summary else nil
	if not sent then
		if failed then return "Could not check", "danger", trouble end
		return if delivery.when == "failure" then "Checked, no trouble" else "Nothing new", "muted-foreground", nil
	end
	local s = sent.state
	if s == "completed" then
		local where = if chat then `“{chat}”` else "a chat that is gone"
		-- Only a wake runs the chat's agent.
		return if kind == "notify" then "Told you" elseif kind == "wake_conversation" then `Woke {where}` else `Posted in {where}`, "success", if failed then trouble or "The check failed" else nil
	end
	if s == "pending" then return "Waits for the chat", "accent", sent.reason end
	if s == "claimed" or s == "accepted" or s == "authorized" or s == "started" then return "At work", "accent", nil end
	if s == "canceled" then return "Not sent", "muted-foreground", sent.reason end
	if s == "expired" then return "Not sent in time", "warning", sent.reason end
	if s == "unknown" then return "Lost track of it", "warning", sent.reason end
	return "Did not work", "danger", sent.reason or trouble
end

local function history(parts: any, props: Props): Element
	local rows: { any } = {}
	for _, item in props.runs or {} do
		local text, tone, why = outcome(item, props.job.plan.delivery, props.chat)
		table.insert(rows, ui.row {
			shrink = false, align = "center", style = { gap = 12, padding = { 5, 0 } },
			ui.row { width = 7, height = 7, shrink = false, style = { background = tone, radius = 99 } },
			ui.row { width = 168, shrink = false, item.run.due and parts.note(parts.stamp(item.run.due, props.days)) },
			ui.text { text, size = "small", weight = "medium", truncate = true },
			why and ui.text { why, size = "small", tone = "muted", truncate = true, tooltip = why },
		})
	end
	if props.runs and #rows == 0 then table.insert(rows, (parts.note "It has not run yet.")) end
	return ui.column {
		shrink = false, style = { gap = 2 },
		ui.text { "History", size = "small", tone = "muted", weight = "semibold" },
		table.unpack(rows),
	}
end

local function actions(props: Props): Element
	local j = props.job
	local function send(op: string): any
		return { scheduler = op, job_id = j.job_id, revision = j.revision }
	end
	if props.asking then
		return ui.row {
			shrink = false, align = "center",
			ui.text { "Delete this schedule?", size = "small", weight = "medium" }, ui.spacer(),
			ui.button { "Cancel", small = true, variant = "ghost", msg = { ask_delete = false } },
			ui.button { "Delete", small = true, variant = "danger", disabled = props.busy, msg = send "delete" },
		}
	end
	return ui.row {
		shrink = false, align = "center",
		j.state == "active" and ui.button { "Run now", small = true, variant = "outline", icon = "play", disabled = props.busy, msg = send "run_now" },
		j.state == "active" and ui.button { "Pause", small = true, variant = "outline", icon = "pause", disabled = props.busy, msg = send "pause" },
		j.state == "paused" and not j.spent and ui.button { "Resume", small = true, variant = "outline", icon = "play", disabled = props.busy, msg = send "resume" },
		ui.button { "Edit", small = true, variant = "outline", icon = "pencil", disabled = props.busy, msg = { edit = j.job_id } },
		ui.spacer(),
		icon_button { icon = "trash-2", size = "small", tooltip = "Delete", disabled = props.busy, msg = { ask_delete = j.job_id } },
	}
end

local function detail(parts: any, props: Props): Element
	local j = props.job
	local plan = j.plan
	local d = plan.delivery
	local rows: { any } = {}
	for _, text in parts.said(plan) do
		table.insert(rows, (parts.quote(text)))
	end
	local facts: { any } = { parts.fact("clock", "When", parts.rule(plan, props.zone, j.next)) }
	if j.next then table.insert(facts, (parts.fact("arrow-right", "Next run", parts.stamp(j.next, props.days)))) end
	if plan.action.id ~= "reminder" then
		table.insert(facts, (parts.fact("newspaper", "Checks", parts.source(plan) .. (if d.when == "changed" then ", for something new" elseif d.when == "failure" then ", in case that fails" else ""))))
	end
	local open = j.chat and j.cwd and ui.button { "Open", small = true, variant = "ghost", to = "shell", msg = { open = { chat = j.chat, cwd = j.cwd, title = props.chat or "Chat" } } }
	table.insert(facts, if d.kind == "notify"
		then parts.fact("bell", "Tells", "You")
		else parts.fact("message-circle", if d.kind == "wake_conversation" then "Wakes" else "Posts in", props.chat or "A chat that is gone", open))
	if j.ends then table.insert(facts, (parts.fact("calendar", "Ends", parts.stamp(j.ends, props.days)))) end
	table.insert(rows, ui.column { shrink = false, style = { gap = 9 }, table.unpack(facts) })
	table.insert(rows, actions(props))
	table.insert(rows, ui.divider())
	table.insert(rows, history(parts, props))
	return ui.column { class = "schedule-detail", shrink = false, table.unpack(rows) }
end

return component {
	title = "Schedule Row",
	category = "Simple",
	icon = "calendar-clock",
	description = "A schedule: when it runs next and what it does, opening onto its words, its history, and Run now, Pause, Edit and Delete.",
	when = "Simple's Schedules page only. It hears `{ open = job_id }`, `{ edit = job_id }`, `{ ask_delete = job_id | false }` and `{ scheduler = \"run_now\" | \"pause\" | \"resume\" | \"delete\", job_id, revision }`.",
	props = {
		["job"] = "the job, with its `plan`, `next`, `last` and `ends`, and whether it is `spent`: no run is left",
		["zone"] = "the user's time zone",
		["days"] = "the seven days from today",
		["chat"] = "the title of the chat it goes to",
		["color"] = "its own, as in the week",
		["lead"] = "what stands before it: \"time\", \"date\", or nothing",
		["open"] = "all of it shows",
		["runs"] = "its last runs, once they are known",
		["busy"] = "a click on it waits for its answer",
		["asking"] = "Delete was clicked, and asks first",
	},
	styles = {
		[".schedule-row"] = { padding = { 11, 14 }, gap = 14 },
		[".schedule-row:hover"] = { background = "list-hover" },
		[".schedule-detail"] = { padding = { 6, 16, 16, 16 }, gap = 16 },
	},
	example = {
		days = { { id = "2026-12-27" }, { id = "2026-12-28" } },
		zone = "UTC",
		lead = "time",
		job = {
			job_id = "a", revision = 1, title = "Take a break", state = "active", week = {},
			next = { day = "2026-12-28", date = "Dec 28", weekday = "Mon", time = "3:00", half = "PM" },
			plan = {
				trigger = { kind = "calendar", days = { "mon", "tue", "wed", "thu", "fri" }, time = "15:00", zone = "UTC" },
				action = { id = "reminder", input = { message = "Step away from the screen for ten minutes." } },
				delivery = { kind = "notify", when = "success" },
			},
		},
	},

	build = function(props: Props)
		local parts: any = schedule_parts {}
		local j = props.job
		local n = j.next
		local active = j.state == "active"
		local about = parts.rule(j.plan, props.zone, n)
		if j.plan.delivery.kind == "wake_conversation" and props.chat then about ..= `  ·  wakes {props.chat}` end
		local lead: any
		if props.lead == "time" and n then
			lead = ui.row { width = 76, shrink = false, align = "center", style = { gap = 4 }, ui.text { n.time, size = "large", weight = "semibold" }, parts.note(n.half) }
		elseif props.lead == "date" and n then
			lead = ui.column { width = 76, shrink = false, style = { gap = 1 }, ui.text { n.date, weight = "semibold" }, parts.note(parts.hour(n)) }
		end
		local state = STATES[j.state] or j.state
		if active and j.last then
			state = if parts.day(j.last, props.days) == "Today" then "Last run today" else `Last run {j.last.date}`
		elseif active then
			state = ""
		end
		return ui.column {
			key = `schedule-{j.job_id}`, shrink = false, style = { gap = 0 },
			ui.row {
				class = "schedule-row", shrink = false, align = "center",
				msg = { open = j.job_id },
				lead,
				parts.tile(j.plan, props.color, 32, not active),
				ui.column {
					grow = true, style = { gap = 1 },
					ui.text { j.title, weight = "medium", truncate = true },
					ui.text { about, size = "small", tone = "muted", truncate = true },
				},
				state ~= "" and ui.text { state, size = "small", tone = if j.state == "attention" then "warning" else "muted" },
				ui.icon { name = if props.open then "chevron-up" else "chevron-down", size = 14, tone = "muted" },
			},
			props.open and detail(parts, props),
		}
	end,
}
