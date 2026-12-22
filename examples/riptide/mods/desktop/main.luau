-- Automation and the desktop, drawn on the Automation page (mounted by the
-- automation mod): the alternative speed schedule, Quiet mode, watch
-- folders, a program run on torrents, which notifications post, the Dock's
-- progress and keeping the computer awake.
--
-- It also passes on what the provider (crates/moonframe-torrent,
-- desktop.rs) sends it: `{ notify = ... }` to `app:notify`, `{ dock = ... }`
-- to `app:dock` and `{ awake = bool }` to `app:awake`. A click on a
-- notification opens its torrent. Whatever changes settings or torrents
-- goes straight from the control clicked to the provider, never from
-- `update`.

local checkbox = use "checkbox"
local dialog = use "dialog"
local dropdown = use "dropdown"
local form_grid = use "form-grid"
local segmented = use "segmented"
local settings_row = use "settings-row"
local switch = use "switch"

local PROVIDER = "provider:torrent"

local DAYS = {
	{ id = "0", label = "Every day" },
	{ id = "1", label = "Weekdays" },
	{ id = "2", label = "Weekends" },
	{ id = "3", label = "Monday" },
	{ id = "4", label = "Tuesday" },
	{ id = "5", label = "Wednesday" },
	{ id = "6", label = "Thursday" },
	{ id = "7", label = "Friday" },
	{ id = "8", label = "Saturday" },
	{ id = "9", label = "Sunday" },
}

local NOTIFY = {
	{ "completed", "A download completes" },
	{ "guard", "The VPN guard holds or releases torrents" },
	{ "tracker", "A tracker starts failing" },
	{ "rule", "A rule stops a torrent" },
}

local PROGRAMS = {
	{ key = "autorun_on_torrent_added_program", flag = "autorun_on_torrent_added_enabled", label = "When a torrent is added" },
	{ key = "autorun_program", flag = "autorun_enabled", label = "When a torrent completes" },
}

type State = {
	-- What is being typed, by field, until saved.
	draft: { [string]: any },
	days_open: boolean,
	confirming: boolean,
}

local function blank(): State
	return { draft = {}, days_open = false, confirming = false }
end

local function two(n: number): string
	return string.format("%02d", n)
end

-- "7:30" as hour and minute, or nil.
local function clock(text: string): (number?, number?)
	local h, m = string.match(text, "^%s*(%d%d?):(%d%d)%s*$")
	local hour, minute = tonumber(h), tonumber(m)
	if hour and minute and hour < 24 and minute < 60 then
		return hour, minute
	end
	return nil, nil
end

-- A command line without the blanks around it.
local function trimmed(line: string): string
	return string.match(line, "^%s*(.-)%s*$") or ""
end

-- The draft's value for `key`, else what the engine says.
local function field(state: State, engine: any, key: string): string
	local typed = state.draft[key]
	if typed ~= nil then
		return typed
	end
	local value = engine and engine[key]
	return if value == nil then "" else tostring(value)
end

-- The engine preferences to save: what was typed, checked enough to send.
local function engine_changes(state: State, engine: any): (any, string?)
	local out: { [string]: any } = {}
	for _, edge in { "from", "to" } do
		local text = state.draft[edge]
		if text ~= nil then
			local hour, minute = clock(text)
			if hour == nil then
				return nil, "Times are hours and minutes, like 08:00"
			end
			out[`schedule_{edge}_hour`] = hour
			out[`schedule_{edge}_min`] = minute
		end
	end
	for _, key in { "alt_dl_limit", "alt_up_limit", "scheduler_days" } do
		if state.draft[key] ~= nil then
			out[key] = state.draft[key]
		end
	end
	for _, spec in PROGRAMS do
		if state.draft[spec.key] ~= nil then
			out[spec.key] = state.draft[spec.key]
		end
	end
	return out, nil
end

-- The command lines typed that were never confirmed, arguments and all:
-- they decide what runs as much as the program does.
local function unconfirmed(changes: any, settings: any): { string }
	local out = {}
	local known = {}
	for _, line in (settings and settings.confirmed) or {} do
		known[line] = true
	end
	for _, spec in PROGRAMS do
		local line = changes and changes[spec.key] and trimmed(changes[spec.key]) or ""
		if line ~= "" and not known[line] then
			table.insert(out, line)
		end
	end
	return out
end

-- Drop from the draft what the provider saved, and only that: a switch
-- saved at once keeps what is still being typed.
local function forget_saved(state: State, keys: { string })
	for _, key in keys do
		if string.match(key, "^schedule_from_") then
			state.draft.from = nil
		elseif string.match(key, "^schedule_to_") then
			state.draft.to = nil
		else
			state.draft[key] = nil
		end
	end
	state.confirming = false
end

local function heading(text: string, icon: string): any
	return ui.row {
		align = "center", shrink = false,
		ui.icon { icon :: any, tone = "muted" },
		ui.text { text, weight = "semibold" },
	}
end

local function input(state: State, engine: any, key: string, placeholder: string, width: number?): any
	return ui.input {
		id = "desktop-" .. key, value = field(state, engine, key), change = { edit = key },
		placeholder = placeholder, width = width, grow = width == nil,
	}
end

local function schedule(state: State, engine: any): { any }
	local days = tostring(field(state, engine, "scheduler_days"))
	local label = "Every day"
	for _, option in DAYS do
		if option.id == days then
			label = option.label
		end
	end
	local from = state.draft.from or `{two(engine.schedule_from_hour or 8)}:{two(engine.schedule_from_min or 0)}`
	local to = state.draft.to or `{two(engine.schedule_to_hour or 20)}:{two(engine.schedule_to_min or 0)}`
	return {
		heading("Alternative speeds on a schedule", "calendar-clock"),
		switch {
			on = engine.scheduler_enabled == true, label = "Use the alternative limits on a schedule",
			msg = { engine_automation = { scheduler_enabled = not engine.scheduler_enabled } }, to = PROVIDER,
		},
		form_grid { label_width = 130, rows = {
			{ label = "From", control = ui.row {
				ui.input { id = "desktop-from", value = from, change = { edit = "from" }, placeholder = "08:00", width = 80 },
				ui.text { "to", tone = "muted" },
				ui.input { id = "desktop-to", value = to, change = { edit = "to" }, placeholder = "20:00", width = 80 },
			} },
			{ label = "Days", control = dropdown {
				open = state.days_open, value = label, options = DAYS, selected = days,
				toggle = "days", dismiss = "days-close", event = "days", width = 180,
			} },
			{ label = "Download (KiB/s)", control = input(state, engine, "alt_dl_limit", "0 for unlimited", 120) },
			{ label = "Upload (KiB/s)", control = input(state, engine, "alt_up_limit", "0 for unlimited", 120) },
		} },
	}
end

local function programs(state: State, engine: any): { any }
	local rows: { any } = {
		heading("Run a program", "terminal"),
		ui.text {
			"Its full path, then arguments. %N name, %L category, %G tags, %F content path, %R root path, %D save path, %C files, %Z size, %T tracker, %I and %J info hashes, %K torrent ID. Each stays one argument, never read by a shell.",
			tone = "muted", wrap = true, size = "small",
		},
	}
	for _, spec in PROGRAMS do
		table.insert(rows, checkbox {
			label = spec.label, checked = engine[spec.flag] == true,
			msg = { engine_automation = { [spec.flag] = not engine[spec.flag] } }, to = PROVIDER,
		})
		table.insert(rows, input(state, engine, spec.key, "/usr/local/bin/notify-media %N %F"))
	end
	return rows
end

local function notifications(settings: any): { any }
	local rows: { any } = { heading("Notifications", "bell") }
	for _, spec in NOTIFY do
		local on = (settings.notify or {})[spec[1]] ~= false
		table.insert(rows, switch {
			on = on, label = spec[2], small = true,
			msg = { desktop = { notify = { [spec[1]] = not on } } }, to = PROVIDER,
		})
	end
	return rows
end

local function desktop_rows(state: State, settings: any, quiet: any): { any }
	return {
		heading("Quiet mode", "volume-x"),
		ui.text { "Caps upload from the status bar so calls and games keep the network. The limits come back when it ends.", tone = "muted", wrap = true },
		form_grid { label_width = 130, rows = {
			{ label = "Upload cap (KiB/s)", control = ui.row {
				ui.input { id = "desktop-quiet-cap", value = state.draft.quiet_cap or tostring(quiet.cap or 50), change = { edit = "quiet_cap" }, width = 100 },
				ui.button { "Set", small = true, variant = "outline", disabled = state.draft.quiet_cap == nil, msg = { desktop = { quiet_cap = state.draft.quiet_cap } }, to = PROVIDER },
			} },
			{ label = "Ends after", control = segmented {
				small = true, selected = tostring(quiet.minutes or 60), to = PROVIDER,
				options = {
					{ id = "30", label = "30 min", msg = { desktop = { quiet_minutes = 30 } } },
					{ id = "60", label = "1 hour", msg = { desktop = { quiet_minutes = 60 } } },
					{ id = "120", label = "2 hours", msg = { desktop = { quiet_minutes = 120 } } },
					{ id = "0", label = "When switched off", msg = { desktop = { quiet_minutes = 0 } } },
				},
			} },
		} },
		heading("This computer", "monitor"),
		settings_row {
			title = "Keep awake", description = "The computer does not sleep while torrents transfer; the display still may.", border = false,
			segmented {
				small = true, selected = settings.awake or "off", to = PROVIDER,
				options = {
					{ id = "off", label = "Off", msg = { desktop = { awake = "off" } } },
					{ id = "downloading", label = "Downloading", msg = { desktop = { awake = "downloading" } } },
					{ id = "seeding", label = "Or seeding", msg = { desktop = { awake = "seeding" } } },
				},
			},
		},
		switch {
			on = settings.dock ~= false, label = "Show download progress on the Dock icon", small = true,
			msg = { desktop = { dock = settings.dock == false } }, to = PROVIDER,
		},
	}
end

local function watch_rows(state: State, settings: any): { any }
	local rows: { any } = {
		heading("Watch folders", "folder-input"),
		ui.text { "Each .torrent put in one is added, then renamed to .added (or .invalid), never deleted.", tone = "muted", wrap = true },
	}
	for _, folder in settings.watch or {} do
		local detail = if folder.category ~= "" then folder.category else "No category"
		if not folder.start then
			detail ..= " · added stopped"
		end
		table.insert(rows, ui.row {
			align = "center", shrink = false,
			ui.icon { "folder", tone = "muted" },
			ui.column { grow = true, gap = "small",
				ui.text { tostring(folder.path), truncate = true, tooltip = tostring(folder.path) },
				ui.text { detail, tone = "muted", size = "small" },
			},
			ui.button { "Remove", small = true, variant = "ghost", msg = { watch = { remove = folder.path } }, to = PROVIDER },
		})
	end
	local draft = state.draft
	table.insert(rows, form_grid { label_width = 130, rows = {
		{ label = "Folder", control = ui.input { id = "desktop-watch-path", value = draft.watch_path or "", change = { edit = "watch_path" }, placeholder = "/Users/me/Torrents/Inbox", grow = true } },
		{ label = "Save to", control = ui.input { id = "desktop-watch-save", value = draft.watch_save or "", change = { edit = "watch_save" }, placeholder = "The category's folder", grow = true } },
		{ label = "Category", control = ui.input { id = "desktop-watch-category", value = draft.watch_category or "", change = { edit = "watch_category" }, placeholder = "None", grow = true } },
	} })
	table.insert(rows, ui.row {
		align = "center",
		checkbox { label = "Start them", checked = draft.watch_stopped ~= true, msg = "watch-start" },
		ui.spacer(),
		ui.button {
			"Add folder", small = true, variant = "outline", icon = "plus", disabled = (draft.watch_path or "") == "",
			msg = { watch = { path = draft.watch_path, save_path = draft.watch_save or "", category = draft.watch_category or "", start = draft.watch_stopped ~= true } },
			to = PROVIDER,
		},
	})
	return rows
end

return mod<<State>> {
	title = "Desktop",
	subscribe = { "app/notification" },

	init = function()
		return blank()
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			if msg == "days" then
				state.days_open = not state.days_open
			elseif msg == "days-close" then
				state.days_open = false
			elseif msg == "watch-start" then
				state.draft.watch_stopped = not state.draft.watch_stopped
			elseif msg == "confirm-open" then
				state.confirming = true
			elseif msg == "confirm-close" then
				state.confirming = false
			elseif msg == "discard" then
				return blank()
			end
			return state
		end
		-- From the provider: passed on to the system as they are.
		if type(msg.saved) == "table" then
			forget_saved(state, msg.saved.engine or {})
		elseif msg.saved == "watch" then
			for _, key in { "watch_path", "watch_save", "watch_category", "watch_stopped" } do
				state.draft[key] = nil
			end
		elseif msg.saved == "quiet_cap" then
			state.draft.quiet_cap = nil
		elseif msg.notify then
			return state, { { to = "app:notify", msg = msg.notify } }
		elseif msg.dock then
			return state, { { to = "app:dock", msg = msg.dock } }
		elseif msg.awake ~= nil then
			local hold = if msg.awake then { hold = true, display = false, reason = "Riptide is transferring torrents" } else { hold = false }
			return state, { { to = "app:awake", msg = hold } }
		elseif msg.topic == "app/notification" then
			local value = msg.value or {}
			local server, hash = nil, nil
			if type(value.id) == "string" then
				server, hash = string.match(value.id, "^torrent:(%x+):(%x+)$")
			end
			if value.clicked and server and hash then
				-- The torrent's own server first: it may tick in the background.
				return state, {
					{ to = "shell", msg = { activity = "torrents" } },
					{ to = PROVIDER, msg = { focus_server = server, focus = hash } },
				}
			end
		elseif msg.edit then
			state.draft[msg.edit] = msg.value or ""
		elseif msg.days then
			state.draft.scheduler_days = tonumber(msg.days)
			state.days_open = false
		end
		return state
	end,

	view = function(state, app)
		local data = app.torrent
		local desktop = data and data.desktop
		local settings = desktop and desktop.settings
		local engine = desktop and desktop.engine
		if not settings then
			return ui.column {}
		end
		local rows: { [any]: any } = { gap = "normal", shrink = false }
		table.insert(rows, ui.divider())
		table.insert(rows, ui.text { "Schedule and desktop", weight = "bold", size = "large" })
		if engine and engine.error then
			table.insert(rows, ui.text { `Could not read the engine's settings: {engine.error}`, tone = "danger", wrap = true })
		elseif engine then
			for _, row in schedule(state, engine) do
				table.insert(rows, row)
			end
			for _, row in programs(state, engine) do
				table.insert(rows, row)
			end
			local changes, problem = engine_changes(state, engine)
			local pending = unconfirmed(changes, settings)
			local save: any = if #pending > 0 then "confirm-open" else { engine_automation = changes }
			table.insert(rows, ui.row {
				ui.button { "Save schedule and programs", variant = "primary", small = true, disabled = next(state.draft) == nil or problem ~= nil, msg = save, to = if #pending > 0 then nil else PROVIDER },
				ui.button { "Discard", variant = "ghost", small = true, msg = "discard" },
				problem and ui.text { problem, tone = "danger" } or nil,
			})
			local confirmed = table.clone(changes or {})
			confirmed.confirm = true
			table.insert(rows, dialog {
				open = state.confirming and #pending > 0,
				dismiss = "confirm-close",
				title = "Run this command?",
				icon = "terminal",
				width = 460,
				ui.text { "Riptide will run this command, with your permissions, each time the event happens. Changing its arguments asks again.", wrap = true },
				ui.text { table.concat(pending, "\n"), wrap = true, weight = "semibold" },
				ui.text { "Only confirm a command you trust.", tone = "muted" },
				actions = {
					ui.button { "Cancel", variant = "ghost", msg = "confirm-close" },
					ui.button { "Run it", variant = "primary", msg = { engine_automation = confirmed }, to = PROVIDER },
				},
			})
		end
		for _, row in desktop_rows(state, settings, desktop.quiet or {}) do
			table.insert(rows, row)
		end
		for _, row in notifications(settings) do
			table.insert(rows, row)
		end
		for _, row in watch_rows(state, settings) do
			table.insert(rows, row)
		end
		return ui.column(rows)
	end,
}
