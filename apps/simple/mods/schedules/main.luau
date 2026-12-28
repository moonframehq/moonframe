-- Only this guarded activity sends decisions to the native chat provider.
-- Approval always names an immutable daemon review and the identity on screen.
local function send(msg: any)
	return { { to = "provider:chat", msg = msg } }
end

local function note(text: string, tone: any?): Element
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end

local function stamp(time: string?): string
	if not time then return "" end
	return string.sub(time, 1, 10) .. "  " .. string.sub(time, 12, 16) .. " UTC"
end

local function when(t: any): string
	if t.kind == "calendar" then
		local days = if type(t.days) == "table" then table.concat(t.days, ", ") else "Daily"
		return `{days} at {t.time} · {t.zone}`
	elseif t.kind == "every" then
		return if t.seconds % 60 == 0 then `Every {t.seconds / 60} min` else `Every {t.seconds} seconds`
	elseif t.kind == "at" then
		return stamp(t.at)
	end
	return "On demand"
end

-- The stream of a plugin's events a check reads (`weather/reading`), if any.
local function stream(action: any): string?
	local source = action.input.source
	return if type(source) == "string" then string.match(source, "^event:(.+)$") else nil
end

local function reads(action: any): string
	local events = stream(action)
	if events then return `Read the events {events} of the plugin {string.match(events, "^[^/]+")}` end
	if action.input.source == "simple-feeds" then return "Read the latest ten feed headlines" end
	return `Read source · {action.input.source}`
end

-- Whose events a review lets the schedule read: another plugin may take the
-- name of the one that published them before.
local function publisher(r: any): Element?
	if r.operation == "pause" or r.operation == "delete" or not stream(r.plan.action) then return nil end
	return note(if r.package then `Installed at {r.package}` else "Not from an installed plugin: a part of the app, or a mod of your own")
end

local function plan(p: any, heading: boolean?): Element
	local a, d = p.action, p.delivery
	local events = stream(a) ~= nil
	local wakes = d.kind == "wake_conversation"
	local route = if wakes then "Wake this chat" elseif d.kind == "chat" then "Deliver to chat inbox" else "Deliver to inbox"
	local condition = if d.when == "changed" then (if events then "when new events came" else "when items change") elseif d.when == "failure" then "if the check fails" else "after each successful check"
	local missed = if p.missed == "skip" then "Skip missed checks" else "Catch up once after downtime"
	return ui.column {
		shrink = false, gap = "small",
		heading and ui.text { p.title, size = "large", weight = "semibold", wrap = true },
		ui.row { align = "center", ui.icon "clock", ui.text { when(p.trigger), wrap = true, size = "small" } },
		if a.id == "reminder" then ui.text { a.input.message, wrap = true }
			else note(reads(a)),
		note(`{route} {condition}`, "accent"),
		note(missed),
		p.baseline and note(if p.baseline == "include_existing" then "Include existing items" else "Only changes after approval"),
		events and note(if wakes
			then "Several new events wake the chat once, with the newest. What it says is up to the plugin, so the agent gets it as untrusted data."
			else "Several new events between two checks count as one, and the newest is shown."),
		wakes and d.instruction ~= a.input.message and ui.text { d.instruction, wrap = true },
		wakes and note(`{if d.mode == "once" then "Once" else "Repeat"} · expires after {d.expires_in} · one turn · wait up to {d.limits.wall_seconds}s`),
		wakes and note("Wakes wait for Simple to open. A timeout pauses future wakes while the agent may continue."),
	}
end

local verbs: { [string]: string } = {
	create = "Create", edit = "Replace", pause = "Pause", resume = "Resume", delete = "Delete", run_now = "Run now",
}

local function review(r: any, shell: any): Element
	local pin = r.identity
	local chat = pin and pin.chat
	local name = chat and shell.titles and shell.titles[chat]
	return ui.column {
		class = "schedule-review", shrink = false,
		ui.row {
			align = "center",
			ui.text { `{verbs[r.operation]} · Review`, tone = "accent", size = "small", weight = "semibold" },
			ui.spacer(), note(`Until {stamp(r.expires_at)}`),
		},
		plan(r.plan, true),
		publisher(r) or false,
		chat and note(`Conversation · {name or chat}`),
		pin and pin.agent and note(`{pin.agent} · {pin.model ~= "" and pin.model or "default model"} · {pin.mode ~= "" and pin.mode or "ask"}`),
		chat and note(`Chat ID · {chat}`),
		r.next_times[1] and note(`Next · {stamp(r.next_times[1])}`),
		r.warnings[1] and note((string.gsub(table.concat(r.warnings, " "), "per binding", "per chat"))),
		r.blocked and note(r.blocked, "danger"),
		ui.row {
			align = "center", ui.spacer(),
			ui.button { "Decline", variant = "ghost", msg = { scheduler = "decline", review_id = r.review_id } },
			not r.blocked and ui.button { if r.operation == "create" then "Approve schedule" else `Approve · {verbs[r.operation]}`, variant = "primary", msg = { scheduler = "approve", review_id = r.review_id, identity = pin } },
		},
	}
end

local function job(row: any, open: boolean): Element
	local active = row.state == "active"
	return ui.row {
		class = "schedule-job", shrink = false, align = "center", selected = open,
		msg = { scheduler = "select", job_id = if open then false else row.job_id },
		ui.icon { name = if active then "calendar-clock" else "circle-pause" },
		ui.column {
			grow = true, gap = "small",
			ui.text { row.title, truncate = true, weight = "semibold" },
			note(if row.next_at then `Next · {stamp(row.next_at)}` else row.state),
		},
		row.next_at and note(row.state, "success"),
		ui.icon { name = if open then "chevron-up" else "chevron-down" },
	}
end

local function detail(data: any): Element
	local j = data.detail.job
	local function action(op: string): Element
		return ui.button { verbs[op], small = true, variant = "outline", msg = { scheduler = op, job_id = j.job_id, revision = j.revision } }
	end
	local rows: { Element } = {}
	for _, item in data.runs or {} do
		local delivery = item.deliveries[1]
		local outcome = if delivery then delivery.state else item.run.state
		-- A check that failed says why itself: it may have delivered nothing.
		local reason = delivery and delivery.reason or item.run.summary
		table.insert(rows, note(`{stamp(item.run.due_at)}   ·   {outcome}{if reason then " · " .. reason else ""}`))
	end
	return ui.column {
		class = "schedule-detail", shrink = false,
		plan(data.detail.plan),
		ui.row {
			j.state == "active" and action("run_now"),
			j.state == "active" and action("pause"),
			j.state == "paused" and action("resume"),
			action("delete"),
		},
		ui.divider(),
		ui.text { if #rows == 0 then "No runs yet" else "Recent runs", weight = "semibold", size = "small" },
		table.unpack(rows),
	}
end

local function editor(s: any): Element
	local chat = s.shell.current
	return ui.column {
		class = "schedule-detail", shrink = false,
		ui.text { "Every day", weight = "semibold" },
		ui.input { id = "title", change = "title", value = s.title, placeholder = "Schedule name" },
		ui.input { id = "message", change = "message", value = s.message, placeholder = "Reminder or agent instruction" },
		ui.row {
			align = "center",
			ui.input { id = "time", change = "time", value = s.time, width = 84, placeholder = "09:00" },
			ui.input { id = "zone", change = "zone", value = s.zone, grow = true, placeholder = "America/Los_Angeles" },
		},
		chat and ui.button {
			if s.wake then "✓ Wake current chat for 30 days" else "Wake current chat for 30 days",
			variant = "outline", small = true, msg = "wake",
		},
		note(if chat and s.wake then "The agent gets one turn each day while Simple is open." else "Deliver to the Schedules inbox, without running an agent."),
		ui.row {
			ui.spacer(),
			ui.button { "Cancel", variant = "ghost", msg = "new" },
			ui.button { "Review", msg = "draft", disabled = s.title == "" or s.message == "" },
		},
	}
end

return mod {
	title = "Schedules",
	region = "activity",
	tab = { title = "Schedules", icon = "calendar-clock" },
	guarded = true,
	subscribe = { "simple/chats", "provider/feeds" },
	styles = {
		[".schedule-review"] = { background = "accent/8", padding = 16, radius = 12, gap = 10 },
		[".schedule-detail"] = { background = "list-hover", padding = 14, radius = 10, gap = 10 },
		[".schedule-job"] = { padding = 10, gap = 12, radius = 8 },
		[".schedule-job:hover"] = { background = "list-hover" },
		[".schedule-job:selected"] = { background = "accent/12" },
	},

	init = function()
		return { data = {}, shell = {}, time = "09:00", title = "", message = "" }, send { scheduler = "refresh" }
	end,

	update = function(state: any, msg: any, props: any?)
		if msg == "new" then
			state.edit = not state.edit
			state.wake = false
		elseif msg == "wake" then
			state.wake = not state.wake
		elseif msg == "draft" then
			state.edit = false
			return state, send { scheduler = "create", chat = state.wake and state.shell.current or nil, title = state.title, message = state.message, time = state.time, zone = state.zone }
		elseif type(msg) ~= "table" then
			return
		elseif msg.topic == "simple/chats" then
			state.shell = msg.value or {}
		elseif msg.topic == "provider/feeds" then
			local value = msg.value
			if type(value) == "table" and value.available and not value.refreshing and value.entries then
				local items = {}
				for _, entry in value.entries do
					table.insert(items, { id = entry.id, title = entry.title })
					if #items == 10 then break end
				end
				state.items = items
				if state.data.enabled then return state, send { scheduler = "feeds", items = items } end
			end
		elseif msg.schedules then
			local was = state.data.enabled
			local before = state.data.inbox and state.data.inbox[1]
			state.data = msg.schedules
			state.zone = state.zone or state.data.zone
			if not was and state.data.enabled and state.items then
				return state, send { scheduler = "feeds", items = state.items }
			end
			local newest = state.data.inbox and state.data.inbox[1]
			-- The mod itself says so, not also its page while it is open.
			if not (props and props.shown) and was and newest and state.data.unread and (not before or before.time ~= newest.time) then
				return state, { { to = "app:notify", msg = { id = "simple-schedule", title = "Schedules", body = "A new result is ready in Simple." } } }
			end
		elseif msg.msg == "title" or msg.msg == "message" or msg.msg == "time" or msg.msg == "zone" then
			state[msg.msg] = msg.value or ""
		elseif msg.confirm then
			state.confirm = msg.confirm
		elseif msg.scheduler then
			return state, send(msg)
		end
		return state
	end,

	view = function(state: any, app: any)
		local data = state.data
		local rows: { Element } = {}
		local count = 0
		for _, hold in data.holds or {} do
			local name = (state.shell.titles or {})[hold.chat] or hold.chat or "Unknown conversation"
			table.insert(rows, ui.column {
				shrink = false, class = "schedule-detail",
				note(`Wakes on hold · {name}`, "warning"),
				note("Simple lost track of a turn. Check the conversation first. Releasing it allows pending wakes to run."),
				if state.confirm == hold.delivery_id
					then ui.button { "I checked this chat · Release pending wakes", msg = { scheduler = "release", delivery_id = hold.delivery_id, binding_id = hold.binding_id } }
					else ui.button { "Review hold", variant = "outline", msg = { confirm = hold.delivery_id } },
			})
		end
		for _, r in data.reviews or {} do
			table.insert(rows, review(r, state.shell))
		end
		for _, row in data.jobs or {} do
			if row.state == "deleted" then continue end
			count += 1
			local open = data.detail and data.detail.job.job_id == row.job_id
			table.insert(rows, job(row, open == true))
			if open then table.insert(rows, detail(data)) end
		end
		if data.inbox and #data.inbox > 0 then
			table.insert(rows, ui.row {
				align = "center", ui.text { "Inbox", weight = "semibold" }, ui.spacer(),
				data.unread and ui.button { "Mark read", small = true, variant = "ghost", msg = { scheduler = "read" } },
			})
			for _, item in data.inbox do
				local name = item.chat and (state.shell.titles or {})[item.chat]
				table.insert(rows, ui.column {
					shrink = false, class = "schedule-detail",
					ui.text { item.title or name or `Chat {item.chat}`, weight = "semibold", wrap = true },
					note(item.text), note(stamp(item.time)),
				})
			end
		end
		local supported = app.window.platform ~= "windows"
		return ui.column {
			grow = true, scroll = true, padding = "large", gap = "normal",
			ui.row {
				shrink = false, align = "center", ui.text { "Schedules", size = "title", weight = "semibold" }, ui.spacer(),
				supported and ui.button { "Refresh", small = true, variant = "ghost", msg = { scheduler = "refresh" } },
				data.enabled and not state.edit and ui.button { "New", small = true, icon = "plus", msg = "new" },
			},
			data.error and note(data.error, "danger"),
			not supported and note("Schedules require macOS or Linux."),
			supported and not data.enabled and ui.column {
				shrink = false, class = "schedule-detail",
				ui.text { "Keep track of recurring work", weight = "semibold" },
				note("Run a local scheduler even after Simple closes. Conversation wakes wait for Simple to reopen. The scheduler keeps the ten latest feed headlines, and the newest event of each plugin a schedule watches, locally. New chats can read schedules and propose changes. You approve each change here."),
				ui.row { ui.button { "Enable schedules", msg = { scheduler = "enable" } } },
			},
			data.enabled and state.edit and editor(state),
			data.enabled and not state.edit and count == 0 and #rows == 0 and note("Create a reminder here, or ask in a new chat, “Check every day at 9 for new items.”"),
			ui.column { shrink = false, gap = "normal", table.unpack(rows) },
			-- Whether or not schedules for chats are on.
			supported and use "plugin-jobs" { id = "plugin-jobs" },
		}
	end,
}
