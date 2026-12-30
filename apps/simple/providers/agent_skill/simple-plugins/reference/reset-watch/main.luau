-- Compare fresh Usage reports at the chosen interval. No polling or credentials.
type State = { minutes: number, checked: number?, seen: { [string]: number } }

local function codex(usage: any): any
	if not usage or usage.error or usage.busy then return nil end
	for _, service in usage.providers or {} do
		if service.id == "codex" and not service.stale and not service.error then return service end
	end
	return nil
end

local function reset(window: any): string
	return `{window.title} · {ui.date(window.resets_at, { time = true })}`
end

return mod<<State>> {
	title = "Codex resets",
	region = "right",
	tab = { title = "Codex resets", icon = "clock" },
	subscribe = { "provider/usage" },
	guarded = true,

	init = function(previous: State?)
		return previous or { minutes = 60, seen = {} }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then return state end
		if msg.minutes == 30 or msg.minutes == 60 or msg.minutes == 120 then
			state.minutes = msg.minutes
			return state
		end
		if msg.topic ~= "provider/usage" then return state end
		local usage = msg.value
		local service = codex(usage)
		if not service or not usage.updated then return state end
		local now = usage.updated
		if state.checked and now < state.checked + state.minutes * 60 then return state end
		local sends = {}
		for _, window in service.windows or {} do
			local at = window.resets_at
			if not at or at <= now then continue end
			state.checked = now
			local key = `{usage.host or "local"}:{window.kind}:{window.title}`
			if state.seen[key] == at then continue end
			state.seen[key] = at
			table.insert(sends, {
				to = "topic:simple/inbox",
				msg = { id = `reset-watch:{key}:{at}`, title = "Upcoming Codex reset", body = reset(window) },
			})
		end
		return state, sends
	end,

	view = function(state, app)
		local usage = app.usage
		local service = codex(usage)
		local rows: { Element } = {}
		for _, window in (service and service.windows) or {} do
			if window.resets_at and usage and usage.updated and window.resets_at > usage.updated then
				table.insert(rows, ui.text { reset(window), wrap = true })
			end
		end
		local choices: { Element } = {}
		for _, minutes in { 30, 60, 120 } do
			table.insert(choices, ui.button {
				if minutes == 60 then "Hourly" else `{minutes} min`,
				small = true, disabled = minutes == state.minutes, msg = { minutes = minutes },
			})
		end
		return ui.column {
			padding = "normal", gap = "normal",
			ui.text { "Upcoming resets", weight = "medium" },
			if #rows > 0 then ui.column { table.unpack(rows) }
			else ui.text { if usage and usage.busy then "Checking usage…" else "No fresh reset times. Check your Codex sign-in and Usage.", tone = "muted", wrap = true },
			ui.divider(),
			ui.text { "Check for changes", weight = "medium" },
			ui.row { gap = "small", table.unpack(choices) },
			ui.text { "New times go to Agent Inbox on the next fresh report after this interval.", tone = "muted", wrap = true },
		}
	end,
}
