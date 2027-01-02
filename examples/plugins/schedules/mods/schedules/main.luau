local loading = use "loading"
local schedule_draft = use "schedule-draft"
local schedule_form = use "schedule-form"
local schedule_hosts = use "schedule-hosts"
local schedule_parts = use "schedule-parts"
local schedule_request = use "schedule-request"
local schedule_row = use "schedule-row"
local schedule_week = use "schedule-week"
local segmented = use "segmented"

-- Only this guarded activity sends decisions to the native chat provider.
-- Approval always names an immutable daemon review and the identity on screen.
-- Run now, Pause, Resume, Delete and the form's Save are the user's own and apply at once;
-- the same asked by an agent comes as a review.
local function send(msg: any)
	return { { to = "provider:chat", msg = msg } }
end

-- Above this the week's days stand side by side.
local WIDE = 860

local function note(text: string, tone: any?): Element
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end

-- What a first schedule could be. Picking one fills in the form.
local IDEAS: { any } = {
	{ icon = "sun", title = "Plan the day", message = "Pick the three things that matter today.", time = "09:00" },
	{ icon = "coffee", title = "Take a break", message = "Step away from the screen for ten minutes.", time = "15:00" },
	{ icon = "moon", title = "Wrap up", message = "Write down where you stopped and what comes next.", time = "17:30" },
}

local function idea(item: any): Element
	return ui.row {
		key = `idea-{item.icon}`, class = "schedule-idea", shrink = false, align = "center",
		msg = { idea = { title = item.title, message = item.message, time = item.time } },
		ui.icon { name = item.icon, tone = "muted" },
		ui.column {
			grow = true, gap = "none",
			ui.text { item.title, weight = "medium", truncate = true },
			ui.text { item.message, size = "small", tone = "muted", truncate = true },
		},
		note(`Daily · {item.time}`),
	}
end

-- The page while it has no rows: what it is for and how to begin, in the middle.
-- Each line of `lines` is centred, so keep them short enough not to wrap.
local function welcome(title: string, lines: { string }, ...: any): Element
	local message: { Element } = {}
	for _, line in lines do
		table.insert(message, note(line))
	end
	return ui.column {
		grow = true, align = "center", justify = "center",
		ui.column {
			class = "schedule-welcome", shrink = false, align = "center",
			ui.row { class = "schedule-mark", align = "center", justify = "center", ui.icon { name = "calendar-clock", size = "title", tone = "accent" } },
			ui.text { title, size = "large", weight = "semibold" },
			ui.column { gap = "none", align = "center", shrink = false, table.unpack(message) },
			...,
		},
	}
end

local function first(): Element
	local ideas: { Element } = {}
	for _, item in IDEAS do
		table.insert(ideas, idea(item))
	end
	return welcome(
		"No schedules yet",
		{ "Start from one of these, or ask in a new chat:", "“Check every day at 9 for new items.”" },
		ui.column { class = "schedule-ideas", shrink = false, table.unpack(ideas) },
		ui.button { "New schedule", icon = "plus", variant = "primary", msg = "new" }
	)
end

local function off(starting: boolean): Element
	return welcome(
		"Schedules are off",
		{ "Schedules let you set reminders and have chats check things for you." },
		-- As tall as the button, so nothing moves when it is pressed.
		if starting then ui.row { height = 28, align = "center", loading { text = "Turning on schedules…" } } else ui.button { "Enable schedules", variant = "primary", msg = { scheduler = "enable" } }
	)
end

-- Each schedule's color, also of those that wait to be approved. It keeps the
-- one it has as others come and go.
local function colors(data: any, before: any): { [string]: string }
	local ids: { string } = {}
	for _, job in data.jobs or {} do table.insert(ids, job.job_id) end
	for _, r in data.reviews or {} do
		if not r.job_id then table.insert(ids, r.review_id) end
	end
	local parts: any = schedule_parts {}
	return parts.colors(ids, before or {})
end

-- A card of rows with a line between them, under a heading.
local function group(title: string, detail: string?, rows: { any }): Element
	local lines: { any } = {}
	for index, row in rows do
		if index > 1 then table.insert(lines, ui.divider()) end
		table.insert(lines, row)
	end
	return ui.column {
		key = `group-{(string.gsub(title, " ", "-"))}`, shrink = false, style = { gap = 8 },
		ui.row { shrink = false, style = { gap = 8 }, ui.text { title, size = "small", tone = "muted", weight = "semibold" }, detail and note(detail) },
		ui.column { class = "schedule-card", shrink = false, table.unpack(lines) },
	}
end

local function row(state: any, inks: { [string]: string }, job: any, lead: string?): Element
	local data = state.data
	local open = state.open == job.job_id
	local detail = data.detail
	return schedule_row {
		job = job, lead = lead, color = inks[job.job_id], open = open, zone = data.zone, days = data.days or {},
		chat = job.chat and (state.shell.titles or {})[job.chat],
		runs = if open and detail and detail.job.job_id == job.job_id then data.runs or {} else nil,
		busy = state.busy == true,
		asking = state.asking == job.job_id,
	}
end

-- What runs next, by day, then what does not run by itself.
local function agenda(state: any, inks: { [string]: string }): { Element }
	local days = state.data.days or {}
	local today, tomorrow = days[1] and days[1].id, days[2] and days[2].id
	local first, second, later, ending, manual, paused, attention, over = {}, {}, {}, {}, {}, {}, {}, {}
	local jobs = table.clone(state.data.jobs or {})
	table.sort(jobs, function(a: any, b: any)
		local x, y = a.next_at or "~", b.next_at or "~"
		if x ~= y then return x < y end
		return a.title < b.title
	end)
	for _, job in jobs do
		local on = job.next and job.next.day
		if job.state == "paused" then
			table.insert(paused, row(state, inks, job))
		elseif job.state == "attention" then
			table.insert(attention, row(state, inks, job))
		elseif job.state ~= "active" then
			table.insert(over, row(state, inks, job))
		elseif not on then
			-- One that runs by itself, but not again before it ends.
			table.insert(if job.plan.trigger.kind == "manual" then manual else ending, row(state, inks, job))
		elseif on <= (today or "") then
			table.insert(first, row(state, inks, job, "time"))
		elseif on == tomorrow then
			table.insert(second, row(state, inks, job, "time"))
		else
			table.insert(later, row(state, inks, job, "date"))
		end
	end
	local out: { Element } = {}
	local function add(title: string, detail: string?, rows: { any })
		if #rows > 0 then table.insert(out, group(title, detail, rows)) end
	end
	add("Needs attention", nil, attention)
	add("Today", days[1] and days[1].label, first)
	add("Tomorrow", days[2] and days[2].label, second)
	add("Later", nil, later)
	add("Ending", "no more runs before the end", ending)
	add("When you run it", nil, manual)
	add("Paused", nil, paused)
	add("Finished", nil, over)
	return out
end

local function week(state: any, inks: { [string]: string }, narrow: boolean): { Element }
	local data = state.data
	local jobs = table.clone(data.jobs or {})
	for _, r in data.reviews or {} do
		if r.week then table.insert(jobs, { job_id = r.review_id, title = r.plan.title, plan = r.plan, week = r.week, waits = true }) end
	end
	local out: { Element } = { schedule_week { days = data.days or {}, jobs = jobs, colors = inks, selected = state.open, narrow = narrow } }
	for _, job in data.jobs or {} do
		if job.job_id == state.open then
			table.insert(out, ui.column { key = "picked", class = "schedule-card", shrink = false, row(state, inks, job) })
		end
	end
	return out
end

local function hold_card(state: any, hold: any): Element
	local name = (state.shell.titles or {})[hold.chat] or "A chat"
	return ui.column {
		key = `hold-{hold.delivery_id}`, class = "schedule-card schedule-hold", shrink = false,
		ui.text { `“{name}” is on hold`, weight = "medium", wrap = true },
		note "Simple lost track of a scheduled turn there. Look at the chat first: letting it go on runs what waits for it.",
		ui.row {
			shrink = false,
			if state.confirm == hold.delivery_id
				then ui.button { "I looked at it, go on", small = true, variant = "primary", msg = { scheduler = "release", delivery_id = hold.delivery_id, binding_id = hold.binding_id } }
				else ui.button { "Go on…", small = true, variant = "outline", msg = { confirm = hold.delivery_id } },
		},
	}
end

type InboxItem = {
	delivery_id: string?,
	job_id: string?,
	title: string?,
	text: string?,
	time: string?,
	at: any?,
	chat: string?,
	cwd: string?,
}

type JobIndex = {
	by_id: { [string]: any },
	by_title: { [string]: any },
}

local function nonempty(value: string?): string?
	return if type(value) == "string" and value ~= "" then value else nil
end

local function index_jobs(jobs: { any }?): JobIndex
	local by_id: { [string]: any }, by_title: { [string]: any } = {}, {}
	if not jobs then
		return { by_id = by_id, by_title = by_title }
	end
	local seen: { [string]: number } = {}
	for _, job in jobs do
		by_id[job.job_id] = job
		local title = nonempty(job.title)
		if title then
			local count = (seen[title] or 0) + 1
			seen[title] = count
			by_title[title] = if count == 1 then job else nil
		end
	end
	return { by_id = by_id, by_title = by_title }
end

local function resolve_result_job(index: JobIndex, item: InboxItem): (any, boolean)
	local job_id = nonempty(item.job_id)
	if job_id then
		local job = index.by_id[job_id]
		return job, job == nil
	end
	if nonempty(item.chat) then
		return nil, false
	end
	local title = nonempty(item.title)
	return if title then index.by_title[title] else nil, false
end

local function result_detail(parts: any, item: InboxItem, job: any, deleted: boolean, name: string?): Element
	local rows: { any } = {}
	if type(item.text) == "string" and item.text ~= "" then
		table.insert(rows, (parts.quote(item.text)))
	end
	local facts: { any } = {}
	if nonempty(item.chat) then
		table.insert(facts, (parts.fact("message-circle", "Posted in", name or "A chat that is gone")))
	else
		local kind = job and job.plan and job.plan.action and job.plan.action.id
		local how = if kind and kind ~= "reminder"
			then "Delivered here — does not wake a chat"
			else "Reminder here — does not wake a chat"
		table.insert(facts, (parts.fact("bell", "What it did", how)))
	end
	table.insert(rows, ui.column { shrink = false, style = { gap = 9 }, table.unpack(facts) })
	local buttons: { any } = {}
	if nonempty(item.chat) and nonempty(item.cwd) then
		table.insert(buttons, ui.button {
			"Open chat", small = true, variant = "outline", icon = "message-circle", to = "shell",
			msg = { open = { chat = item.chat, cwd = item.cwd, title = name or "Chat" } },
		})
	end
	if job then
		table.insert(buttons, ui.button { "Show schedule", small = true, variant = "outline", icon = "calendar-clock", msg = { show_job = job.job_id } })
		table.insert(buttons, ui.button { "Edit", small = true, variant = "outline", icon = "pencil", msg = { edit = job.job_id } })
	elseif deleted then
		table.insert(rows, note "This schedule was deleted.")
	end
	if #buttons > 0 then
		table.insert(rows, ui.row { shrink = false, align = "center", table.unpack(buttons) })
	end
	return ui.column { class = "schedule-result-detail", shrink = false, table.unpack(rows) }
end

local function result_id(item: InboxItem, used: { [string]: boolean }): string
	local stamp = nonempty(item.time)
	local tag = nonempty(item.title) or nonempty(item.chat)
	local fallback: string = if stamp and tag then `{stamp}-{tag}` else stamp or tag or "item"
	local raw: string = nonempty(item.delivery_id) or fallback
	local clean = string.gsub(raw, "[^%w%-_]", "_")
	local base = if clean ~= "" then string.sub(clean, 1, 48) else "item"
	local id = base
	if used[id] then
		local n = 2
		while used[`{base}-{n}`] do
			n += 1
		end
		id = `{base}-{n}`
	end
	used[id] = true
	return id
end

local function results(state: any): Element?
	local data = state.data
	if not data.inbox or #data.inbox == 0 then return nil end
	local parts: any = schedule_parts {}
	local index = index_jobs(data.jobs)
	local used: { [string]: boolean } = {}
	local rows: { any } = {}
	for i, item: InboxItem in data.inbox do
		if i > 1 then table.insert(rows, ui.divider()) end
		local id = result_id(item, used)
		local open = state.result == id
		local job, deleted = resolve_result_job(index, item)
		local name = item.chat and (state.shell.titles or {})[item.chat]
		table.insert(rows, ui.column {
			key = `result-{id}`, shrink = false, style = { gap = 0 },
			ui.row {
				class = "schedule-result", shrink = false, align = "center",
				msg = { result = id },
				ui.column {
					grow = true, style = { gap = 2 },
					ui.text { nonempty(item.title) or (job and job.title) or name or "A chat", weight = "medium", truncate = true },
					not open and ui.text { item.text or "", size = "small", tone = "muted", truncate = true },
				},
				item.at and ui.text { parts.stamp(item.at, data.days or {}), size = "small", tone = "muted" },
				ui.icon { name = if open then "chevron-up" else "chevron-down", size = 14, tone = "muted" },
			},
			open and result_detail(parts, item, job, deleted, name),
		})
	end
	return ui.column {
		key = "results", shrink = false, style = { gap = 8 },
		ui.row {
			shrink = false, align = "center",
			ui.text { "Results", size = "small", tone = "muted", weight = "semibold" }, ui.spacer(),
			data.unread and ui.button { "Mark read", small = true, variant = "ghost", msg = { scheduler = "read" } },
		},
		ui.column { class = "schedule-card", shrink = false, table.unpack(rows) },
	}
end

local function summary(data: any): string?
	local active, waiting = 0, #(data.reviews or {})
	for _, job in data.jobs or {} do
		if job.state == "active" then active += 1 end
	end
	if active == 0 and waiting == 0 then return nil end
	return if waiting > 0 then `{active} active, {waiting} waiting for you` else `{active} active`
end

return mod {
	title = "Schedules",
	region = "activity",
	tab = { title = "Schedules", icon = "calendar-clock" },
	guarded = true,
	subscribe = { "simple/chats", "provider/clock", "provider/feeds" },
	styles = {
		[".schedule-page"] = { padding = { 22, 28 }, gap = 18 },
		[".schedule-card"] = { background = "card", border = "all", border_color = "border", radius = 14, gap = 0, clip = true },
		[".schedule-hold"] = { padding = 16, gap = 10, border_color = "warning/50" },
		[".schedule-welcome"] = { width = 440, gap = 14, padding = { 24, 0 } },
		[".schedule-mark"] = { width = 56, height = 56, radius = 16, background = "accent/12" },
		[".schedule-ideas"] = { width = 440, gap = 6 },
		[".schedule-idea"] = { padding = { 10, 12 }, gap = 12, radius = 10, border = true, border_color = "border" },
		[".schedule-idea:hover"] = { background = "list-hover" },
		[".schedule-result"] = { padding = { 11, 14 }, gap = 12 },
		[".schedule-result:hover"] = { background = "list-hover" },
		[".schedule-result-detail"] = { padding = { 4, 14, 14, 14 }, gap = 12 },
	},

	init = function()
		return { data = {}, shell = {}, saves = 0 }, {
			{ to = "provider:chat", msg = { scheduler = "refresh" } },
			{ to = "provider:chat", msg = { scheduler = "elsewhere", op = "list" } },
		}
	end,

	update = function(state: any, msg: any, props: any?)
		local drafts: any = schedule_draft {}
		if msg == "new" then
			state.draft, state.failed, state.reveal = drafts.fresh(state.data, state.shell.current), nil, nil
		elseif msg == "cancel" then
			local failed = state.failed
			state.draft, state.saving, state.failed = nil, nil, nil
			if failed then return state, send { scheduler = "dismiss" } end
		elseif msg == "save" then
			if not state.draft or state.saving then return end
			state.saves = (state.saves or 0) + 1
			state.saving, state.failed, state.draft.menu = state.saves, nil, nil
			return state, send(drafts.message(state.draft, state.saving))
		elseif type(msg) ~= "table" then
			return
		elseif msg.workflow_draft and not state.saving then
			local item = msg.workflow_draft
			state.draft, state.failed, state.reveal = drafts.fresh(state.data, item.chat or state.shell.current), nil, nil
			state.draft.kind, state.draft.title, state.draft.text = "wake_conversation", item.title, item.text
			state.draft.awaiting_zone = not state.data.enabled
		elseif msg.topic == "simple/chats" then
			state.shell = msg.value or {}
		elseif msg.topic == "provider/clock" then
			local first = state.data.days and state.data.days[1]
			if first and type(msg.value) == "table" and msg.value.today ~= first.id then
				return state, send { scheduler = "refresh" }
			end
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
		elseif msg.elsewhere then
			state.elsewhere = msg.elsewhere
			for _, host in (msg.elsewhere and msg.elsewhere.hosts) or {} do
				if host.state == "review" or host.state == "installing" then
					state.reveal = nil
					break
				end
			end
		elseif msg.hosts then
			-- What only this page shows of the other computers.
			state.hosts_shown = msg.hosts
		elseif msg.schedules then
			local was = state.data.enabled
			local before = state.data.inbox and state.data.inbox[1]
			state.data = msg.schedules
			if state.data.enabled and state.draft and state.draft.awaiting_zone then
				local initial = drafts.fresh(state.data, state.draft.chat)
				state.draft.zone, state.draft.date, state.draft.month = initial.zone, initial.date, initial.month
				state.draft.awaiting_zone = nil
			end
			state.busy = false
			-- An answer to something sent before the click says neither.
			if state.data.enabled or state.data.error then state.starting = false end
			state.inks = colors(state.data, state.inks)
			if state.open and state.data.jobs then
				local there = false
				for _, job in state.data.jobs do there = there or job.job_id == state.open end
				if not there then
					state.open, state.reveal = nil, nil
				elseif not state.data.detail and state.wanted ~= state.open then
					-- Open since before a restart: its history is asked for again,
					-- once, as a scheduler that is down answers without it.
					state.wanted = state.open
					return state, send { scheduler = "select", job_id = state.open }
				end
			end
			local saved = state.data.saved
			if saved and state.saving and saved.token == state.saving then
				state.saving = nil
				if saved.ok then
					state.draft = nil
				elseif state.draft then
					state.failed = state.data.error
					-- Saving again is meant for what is there now.
					for _, job in state.data.jobs or {} do
						if job.job_id == state.draft.job_id then state.draft.revision = job.revision end
					end
				end
			end
			if not was and state.data.enabled and state.items then
				return state, send { scheduler = "feeds", items = state.items }
			end
			local newest = state.data.inbox and state.data.inbox[1]
			-- The mod itself says so, not also its page while it is open.
			if not (props and props.shown) and was and newest and state.data.unread and (not before or before.time ~= newest.time) then
				return state, { { to = "app:notify", msg = { id = "simple-schedule", title = "Schedules", body = "A new result is ready in Simple." } } }
			end
		elseif msg.idea then
			state.draft, state.failed, state.reveal = drafts.fresh(state.data, state.shell.current), nil, nil
			state.draft.title, state.draft.text, state.draft.time = msg.idea.title, msg.idea.message, msg.idea.time
		elseif msg.edit then
			state.reveal = nil
			for _, job in state.data.jobs or {} do
				if job.job_id == msg.edit then
					state.draft, state.failed = drafts.of(job, state.data, state.shell.current), nil
				end
			end
		elseif state.draft and not state.saving and drafts.heard(state.draft, msg) then
			return state
		elseif msg.select then
			state.shows, state.reveal = msg.select, nil
		elseif msg.open then
			state.open = if state.open == msg.open then nil else msg.open
			state.asking, state.wanted, state.reveal = nil, state.open, nil
			return state, send { scheduler = "select", job_id = state.open or false }
		elseif msg.result then
			state.result = if state.result == msg.result then nil else msg.result
		elseif msg.show_job then
			state.open = msg.show_job
			state.asking, state.wanted = nil, state.open
			state.reveal_seq = (state.reveal_seq or 0) + 1
			state.reveal = { key = `schedule-{msg.show_job}`, seq = state.reveal_seq }
			return state, send { scheduler = "select", job_id = state.open }
		elseif msg.ask_delete ~= nil then
			state.asking = msg.ask_delete or nil
		elseif msg.details then
			state.details = if state.details == msg.details then nil else msg.details
		elseif msg.confirm then
			state.confirm = msg.confirm
		elseif msg.scheduler then
			-- Shown at once: the service takes a moment to start.
			if msg.scheduler == "enable" then
				state.starting = true
				state.data.error = nil
			elseif msg.job_id then
				state.busy, state.asking = true, nil
			end
			if msg.op == "remove" then state.hosts_shown = nil end
			return state, send(msg)
		end
		return state
	end,

	view = function(state: any, app: any)
		local data = state.data
		-- Read so that the clock runs, which tells of midnight.
		local _ = app.clock
		local draft = data.enabled and state.draft
		if draft then
			return ui.column {
				grow = true, scroll = true,
				ui.row { grow = true, shrink = false, justify = "center", align = "stretch", ui.column {
					class = "schedule-page", grow = true, max_width = 680,
					ui.text { if draft.job_id then "Edit schedule" else "New schedule", size = "title", weight = "semibold" },
					schedule_form {
						draft = draft, chats = state.shell.titles or {}, zone = data.zone, days = data.days or {},
						saving = state.saving ~= nil, error = state.failed,
					},
				} },
			}
		end
		local narrow = (app.window.width or WIDE) < WIDE
		local weekly = state.shows == "week"
		local rows: { Element } = {}
		local inks = state.inks or {}
		local ends: { [string]: any } = {}
		for _, job in data.jobs or {} do ends[job.job_id] = job.ends end
		for _, r in data.reviews or {} do
			local chat = r.identity and r.identity.chat
			table.insert(rows, schedule_request {
				review = r, zone = data.zone, days = data.days or {}, open = state.details == r.review_id, color = inks[r.job_id or r.review_id],
				chat = chat and (state.shell.titles or {})[chat],
				ends = r.job_id and ends[r.job_id],
			})
		end
		for _, hold in data.holds or {} do table.insert(rows, hold_card(state, hold)) end
		local has_jobs = #(data.jobs or {}) > 0
		if weekly and (has_jobs or #rows > 0) then
			-- The week stays in place as requests come and go under it.
			for index, item in week(state, inks, narrow) do table.insert(rows, index, item) end
		elseif has_jobs then
			for _, item in agenda(state, inks) do table.insert(rows, item) end
		end
		local inbox = results(state)
		if inbox then table.insert(rows, inbox) end
		-- One being looked at or installed on has the page.
		for _, host in (state.elsewhere or {}).hosts or {} do
			if host.state == "review" or host.state == "installing" then
				return ui.column { grow = true, scroll = true, padding = "large", gap = "normal", schedule_hosts { host = host } }
			end
		end
		local supported = app.window.platform ~= "windows"
		-- Not known yet whether it is on: neither page is right.
		local waiting = supported and data.enabled == nil and not data.error and not state.starting
		local empty = data.enabled and #rows == 0
		local count = data.enabled and summary(data)
		if data.enabled and state.elsewhere then
			table.insert(rows, schedule_hosts {
				hosts = state.elsewhere.hosts,
				dismissed = state.elsewhere.dismissed or empty,
				shown = state.hosts_shown,
			})
		end
		return ui.column {
			grow = true, scroll = true, scroll_to = state.reveal,
			ui.row { grow = true, shrink = false, justify = "center", align = "stretch", ui.column {
				class = "schedule-page", grow = true, max_width = if weekly then 1160 else 900,
				ui.row {
					shrink = false, align = "center",
					ui.column { style = { gap = 2 }, ui.text { "Schedules", size = "title", weight = "semibold" }, count and note(count) },
					ui.spacer(),
					data.error and ui.button { if data.refused then "Dismiss" else "Try again", small = true, variant = "ghost", msg = { scheduler = "dismiss" } },
					data.enabled and not empty and segmented { small = true, selected = if weekly then "week" else "agenda", options = { { id = "agenda", label = "Agenda" }, { id = "week", label = "Week" } } },
					data.enabled and not empty and ui.button { "New", small = true, icon = "plus", msg = "new" },
				},
				data.error and note(data.error, "danger"),
				not supported and note("Schedules require macOS or Linux."),
				waiting and loading { block = true, text = "Loading schedules…" },
				supported and not waiting and not data.enabled and off(state.starting == true),
				empty and first(),
				table.unpack(rows),
			} },
		}
	end,
}
