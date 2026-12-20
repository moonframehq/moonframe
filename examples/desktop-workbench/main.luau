-- Listening Room. Only opaque Cabinet, shelf and operation IDs return to the host.
local transport = use "player-transport"

type Document = { status: string?, state: string?, edit: number, gone: boolean, code: string? }
type State = {
	epoch: string?, ready: boolean, problem: string?, note: Document, text: string,
	request: number, note_request: number, loaded: boolean, retry: boolean,
	files: {any}, unavailable: boolean?, total: number, selected: string?, shelf: {any}, pinned: string?, receiver: string?,
	ticket: number, detached: boolean, title: string?, sound: any, silent: boolean, error: string?, online: boolean,
}

-- The desktop-session editor protocol keeps late answers behind local edits.
local reasons: { [string]: string } = {
	busy = "Another window has this session open.",
	conflict = "The file changed on disk. Your text is still here.",
	denied = "Access to this note was denied.",
	disabled = "Nothing was saved.",
	invalid = "The saved session is damaged. It was left as it is.",
	missing = "The file is gone. Your session still remembers where it was open.",
	offline = "The document owner is offline.",
	unavailable = "The file can’t be reached right now. Try again.",
	unsupported = "This was saved by a newer version. It was left as it is.",
}

local function provider(state: State, msg: any): { any }
	state.request += 1
	msg.request = `s{state.request}`
	return { { to = "provider:desktop_session", msg = msg } }
end

local function learn(doc: Document, reply: any)
	if type(reply.status) == "string" then doc.status = reply.status end
	if type(reply.state) == "string" then doc.state = reply.state end
	if type(reply.edit) == "string" then doc.edit = tonumber(reply.edit) or doc.edit end
	doc.gone = reply.gone == true
end

local function restored(state: State, reply: any): { any }
	state.ready = true
	learn(state.note, reply.documents.note or {})
	local sends = provider(state, { action = "checkpoint", views = {
		editor = { component = "note.editor", document = "note" },
	} })
	if state.note.state then
		for _, send in provider(state, { action = "open", document = "note" }) do table.insert(sends, send) end
	end
	return sends
end

local function replace_text(state: State, value: string): { any }
	local edit = state.note.edit
	state.text, state.note.edit, state.note.code = value, edit + 1, nil
	state.note_request, state.retry = state.request + 1, false
	return provider(state, { action = "edit", document = "note", edit = string.format("%d", edit), text = value })
end

local function answer(state: State, reply: any): { any }?
	if reply.action == "restore" then
		if reply.ok then return restored(state, reply) end
		state.problem = reply.code
		return nil
	end
	if reply.action == "checkpoint" then
		if not reply.ok then state.problem = reply.code end
		return nil
	end
	local doc = state.note
	do
		-- Ignore a late save, open or conflict choice exactly like a late edit.
		-- None may reset the optimistic revision or replace newer local text.
		local sent = if type(reply.request) == "string" then tonumber(string.match(reply.request, "^s(%d+)$") or "") else nil
		if not sent or sent < state.note_request then return nil end
		state.note_request = sent
		if reply.action == "edit" then state.retry = not reply.ok end
		if not state.retry and type(reply.text) == "string" then
			state.text, state.loaded = reply.text, true
		end
	end
	learn(doc, reply)
	doc.code = if reply.ok then nil else reply.code
	return nil
end

local function badge(doc: Document): Child
	if doc.state == "conflict" then return ui.badge { "Changed on disk", tone = "warning" } end
	if doc.state == "dirty" then return ui.badge { "Edited", tone = "accent" } end
	if doc.state == "clean" then return ui.badge { "Saved", tone = "success" } end
	return ui.badge { "Unavailable", tone = "muted" }
end

local function editor(state: State): Child
	local note = state.note
	local choices: { any } = {}
	if note.state and not state.loaded then
		if note.code then
			table.insert(choices, ui.button { "Try Again", small = true, msg = { note = "open" } })
		end
	elseif state.retry then
		table.insert(choices, ui.button { "Replace Draft", small = true, msg = { retry = true } })
	elseif note.state == "conflict" then
		table.insert(choices, ui.button { "Keep Mine", small = true, msg = { note = "keep_mine" } })
		if not note.gone then
			table.insert(choices, ui.button { "Use File’s Version", small = true, variant = "outline", msg = { note = "take_theirs" } })
		end
		table.insert(choices, ui.button { "Save a Copy", small = true, variant = "outline", msg = { note = "save_as" } })
	elseif note.state then
		table.insert(choices, ui.button { "Check File", small = true, variant = "ghost", msg = { note = "refresh" } })
		table.insert(choices, ui.button { "Save", small = true, disabled = note.state ~= "dirty", msg = { note = "save" } })
	else
		table.insert(choices, ui.button { "Try Again", small = true, variant = "outline", msg = { authorize = "note" } })
	end
	local why: string? = nil
	if state.retry then
		why = "Your edit was refused. Replace Draft will overwrite the current draft with your text."
	elseif note.state and not state.loaded then
		why = if note.code then reasons[note.code] or "Couldn’t load the note." else "Opening note…"
	elseif note.state == "conflict" then
		why = if note.gone then reasons.missing else reasons.conflict
	elseif not note.state then
		why = reasons[note.status or "offline"]
	elseif note.code then
		why = reasons[note.code] or "That didn’t work. Your text is still here."
	end
	return ui.column {
		grow = true, gap = "small",
		ui.row {
			align = "center", shrink = false, gap = "small",
			ui.text { "Listening notes", weight = "semibold" }, badge(note), ui.spacer(), table.unpack(choices),
		},
		if why then ui.text { why, tone = "warning", size = "small" } else nil,
		if note.state and state.loaded then ui.input {
			id = "note", value = state.text, change = { typed = true }, submit = { note = "save" },
			multiline = true, rows = 9, placeholder = "Write something…",
		} else nil,
	}
end

local failures: { [string]: string } = {
	busy = "Stop the current track or make space on the shelf.",
	denied = "Access was withdrawn. Select the file again.",
	stale = "This file changed or moved. Remove the old reference and select it again.",
	invalid = "Player could not decode this WAV.",
	unsupported = "Select a regular WAV file.",
	too_large = "This recording exceeds the preview limit.",
	device_failed = "Audio output failed. Check the output device.",
	unavailable = "Player is unavailable. Check the connection and try again.",
}

local function selected(state: State): (any, number)
	for index, row in state.files do
		if row.key == state.selected then return row, index end
	end
	return nil, 0
end

local function shelf_index(state: State): number
	for i, item in state.shelf do
		if item.id == state.pinned then return i end
	end
	return 0
end

local function send(msg: any): {any}
	return { { to = "provider:workbench", msg = msg } }
end

local function active(t: any): boolean
	return t.state == "playing" or t.state == "paused" or t.state == "opening"
end

local function action(state: State, msg: any): {any}?
	local row, index = selected(state)
	if msg.cycle and #state.shelf > 0 then
		state.pinned = state.shelf[shelf_index(state) % #state.shelf + 1].id
	elseif msg.pin then
		state.pinned = msg.pin
	elseif msg.select then
		state.selected = msg.select
	elseif msg.move and #state.files > 0 then
		state.selected = state.files[math.clamp(index + msg.move, 1, #state.files)].key
	elseif msg.action == "stage" or msg.action == "play" then
		if not row or not row.wav then
			state.error = "unsupported"
			return nil
		end
		return send({ action = msg.action, key = msg.key or row.key })
	elseif msg.action == "listen" or msg.action == "remove" or msg.action == "cite" then
		local id = msg.id or state.pinned
		if id and (msg.action ~= "cite" or (state.loaded and not state.retry)) then
			return send({ action = msg.action, id = id })
		end
	elseif msg.control then
		local t = state.sound
		if not active(t) or (msg.op and msg.op ~= t.op) then return nil end
		local command = msg.control
		if command == "toggle" then command = if t.state == "playing" then "pause" else "resume" end
		if command == "seek" then
			if msg.phase == "move" or not t.duration then return nil end
			local frame = if msg.step then t.position + msg.step * t.rate else msg.value
			if type(frame) ~= "number" then return nil end
			local target = math.clamp(math.floor(frame + 0.5), 0, t.duration)
			if msg.step then
				return send({ action = "step", op = t.op, frame = target, seek_epoch = msg.seek_epoch or t.seek_epoch })
			end
			return send({ action = command, op = t.op, frame = target })
		end
		return send({ action = command, op = t.op })
	end
	return nil
end

-- The list, draft and transport keep their full height throughout review.
local function layout_info(layout: any): Child
	if not layout or layout.summary or layout.title == "" then return ui.spacer() end
	return ui.column {
		grow = true, gap = "none", style = { padding = { 0, 12 } },
		ui.text { `Cabinet   /   {layout.title}`, weight = "semibold", size = "small", style = { color = "#ffca58" } },
		ui.text { layout.detail, size = "small", style = { color = "#b9e3db" } },
	}
end

local function cabinet(state: State, layout: any): Child
	local rows: {Child} = {}
	for _, file in state.files do
		local picked = file.key == state.selected
		table.insert(rows, ui.row {
			key = file.key, class = "recording", height = if layout then layout.height else 40, shrink = false, align = "center", cursor = "pointer", msg = { select = file.key },
			style = { gap = 10, padding = { 0, 10 }, radius = 7, background = if picked then "accent/15" else nil },
			ui.icon { if file.wav then "audio-lines" else "file", tone = if file.wav then "accent" else "muted" },
			ui.text { file.name, truncate = true, weight = if picked then "semibold" else "normal" },
			ui.spacer(), ui.text { file.size, tone = "muted", size = "small" },
		})
	end
	local row = selected(state)
	local playable = row and row.wav
	return ui.column {
		grow = true, style = { padding = 14, gap = 8, radius = 12, background = "background" },
		ui.row { align = "center", gap = "small",
			ui.icon { "folder-open", tone = "accent" }, ui.text { "Cabinet", weight = "semibold", size = 16 },
			if layout and layout.summary then ui.badge { layout.title, tone = "accent" } else nil,
			ui.spacer(), ui.text { `Recordings  /  {state.total}`, tone = "muted", size = "small" },
		},
		ui.column { key = "cabinet-list", grow = true, scroll = "y", scroll_to = if row then row.key else nil, gap = "none", table.unpack(rows) },
		ui.text {
			if state.unavailable then "Can’t read Recordings. Check the folder and its permissions."
			elseif state.total > #rows then "Showing the first 128 entries"
			elseif row and not playable then "Only regular WAV files can be previewed."
			elseif not row then "Select a recording to stage or play."
			else "Play adds a reference to the shelf.", tone = "muted", size = "small",
		},
		ui.row { align = "center", gap = "small",
			ui.button { "Stage", icon = "plus", variant = "outline", disabled = not playable,
				msg = { action = "stage", key = state.selected }, tooltip = "Add to shared shelf" },
			ui.button { if state.receiver then "Play with " .. state.receiver else "No player", icon = "play",
				disabled = not playable or not state.receiver or active(state.sound), msg = { action = "play", key = state.selected } },
		},
	}
end

local function player(state: State): Child
	local t = state.sound
	return ui.column {
		height = 168, shrink = false, style = { padding = 12, gap = 7, radius = 12, background = "background" },
		ui.row { align = "center", gap = "small",
			ui.icon { "headphones", tone = "accent" }, ui.text { "Player", weight = "semibold", size = 16 },
			ui.spacer(), ui.badge { if state.silent then "Silent sink" else "System output" },
		},
		if t.state == "opening" then ui.button { "Cancel preview", msg = { control = "stop", op = t.op } }
		elseif t.op then transport {
			version = 1, state = t.state, title = state.title, position = t.position, duration = t.duration,
			sample_rate = t.rate, code = t.problem, commands = { pause = true, resume = true, seek = true, stop = true },
			pause_msg = { control = "pause", op = t.op }, resume_msg = { control = "resume", op = t.op },
			seek_msg = { control = "seek", op = t.op }, stop_msg = { control = "stop", op = t.op },
			seek_back_msg = { control = "seek", step = -5, op = t.op, seek_epoch = t.seek_epoch }, seek_forward_msg = { control = "seek", step = 5, op = t.op, seek_epoch = t.seek_epoch },
		} else ui.column { grow = true, align = "center", justify = "center", gap = "small",
			ui.icon { "audio-waveform", size = 32, tone = "muted" },
			ui.text { "Play a WAV from Cabinet or the shelf.", tone = "muted" },
		},
	}
end

local function shelf(state: State): Child
	local rows: {Child} = {}
	for _, item in state.shelf do
		table.insert(rows, ui.row {
			key = item.id, align = "center", height = 38, shrink = false, gap = "small",
			style = { padding = { 0, 8 }, radius = 6, background = if state.pinned == item.id then "accent/10" else nil },
			ui.icon { "music", tone = "accent" }, ui.row { cursor = "pointer", msg = { pin = item.id }, ui.text { item.name, truncate = true } }, ui.spacer(),
			ui.button { "Play", small = true, disabled = active(state.sound), msg = { action = "listen", id = item.id } },
			ui.button { "Add to note", small = true, variant = "outline", disabled = not state.loaded or state.retry,
				msg = { action = "cite", id = item.id }, tooltip = "Append this recording’s name to your note" },
			ui.button { "Remove", small = true, variant = "ghost", msg = { action = "remove", id = item.id } },
		})
	end
	return ui.column {
		height = 126, shrink = false, style = { padding = { 10, 14 }, radius = 12, background = "background", gap = 6 },
		ui.row { align = "center", gap = "small",
			ui.icon { "layers", tone = "accent" }, ui.text { "Shared shelf", weight = "semibold", size = 16 },
			ui.badge { tostring(#rows) }, ui.spacer(),
			ui.text { "References only   ·   this session", size = "small", tone = "muted" },
		},
		if #rows == 0 then ui.text { "Stage a recording in Cabinet to use it in Player or Notes.", tone = "muted" }
		else ui.column { grow = true, scroll = "y", scroll_to = state.pinned, gap = "none", table.unpack(rows) },
	}
end

local function monitor(state: State): Child
	if state.detached then
		return ui.row { align = "center", gap = "small",
			ui.icon { "external-link", tone = "accent" },
			ui.text { "Controls in a separate window", size = "small", tone = "muted" },
			ui.spacer(), ui.button { "Reattach", small = true, variant = "outline",
				msg = { action = "desktop.detach" }, tooltip = "Return controls to Notes  ·  Shift + D with Command or Control" },
		}
	end
	local t = state.sound
	if t.state ~= "playing" and t.state ~= "paused" then
		return ui.text { "Playback controls appear here while you listen.", size = "small", tone = "muted" }
	end
	local seconds = math.floor(t.position / math.max(1, t.rate))
	return ui.column {
		style = { radius = 9, padding = 10, background = "accent/8", gap = 6 },
		ui.row { align = "center", gap = "small", ui.icon { "audio-lines", tone = "accent" },
			ui.text { state.title or "Preview", weight = "semibold", truncate = true }, ui.spacer(),
			ui.text { string.format("%d:%02d", math.floor(seconds / 60), seconds % 60), size = "small" },
		},
		ui.row { gap = "small",
			ui.button { "−5s", variant = "outline", small = true, msg = { control = "seek", step = -5, op = t.op, seek_epoch = t.seek_epoch } },
			ui.button { if t.state == "playing" then "Pause" else "Resume", small = true, msg = { control = "toggle", op = t.op } },
			ui.button { "+5s", variant = "outline", small = true, msg = { control = "seek", step = 5, op = t.op, seek_epoch = t.seek_epoch } },
			ui.spacer(), ui.button { "Detach", icon = "external-link", small = true, variant = "ghost",
				msg = { action = "desktop.detach" }, tooltip = "Open controls in a separate window  ·  Shift + D with Command or Control" },
		},
	}
end

return mod<<State>> {
	about = { version = "0.1", description = "A listening notebook with live Cabinet recordings and one isolated Player." },
	window = { size = { width = 1040, height = 760 } },
	subscribe = { "provider/desktop_session", "provider/workbench" },
	keys = {
		["secondary-shift-d"] = { action = "desktop.detach" },
		["secondary-up"] = { move = -1 }, ["secondary-down"] = { move = 1 },
		["secondary-enter"] = { action = "play" }, ["secondary-d"] = { action = "stage" },
		["secondary-s"] = { note = "save" }, ["secondary-shift-p"] = { control = "toggle" },
		["secondary-shift-left"] = { control = "seek", step = -5 }, ["secondary-shift-right"] = { control = "seek", step = 5 },
		["secondary-j"] = { cycle = true }, ["secondary-shift-enter"] = { action = "listen" },
		["secondary-shift-i"] = { action = "cite" }, ["secondary-shift-backspace"] = { action = "remove" },
		["secondary-."] = { control = "stop" },
	},
	init = function(previous: State?, _, restored: boolean): State
		local state: State = {
			ready = false, note = { edit = 1, gone = false }, text = "", request = 0, note_request = 0,
			loaded = false, retry = false, files = {}, total = 0, shelf = {}, ticket = 0, detached = false, sound = {}, silent = false, online = false,
		}
		-- A hot reload keeps the running player and its window close callback.
		if previous and not restored then
			state.ticket, state.detached = previous.ticket, previous.detached
			state.sound, state.title, state.silent = previous.sound, previous.title, previous.silent
		end
		return state
	end,
	update = function(state: State, msg: any): ...any
		if type(msg) ~= "table" then return end
		if msg.action == "desktop.detach" then
			if state.detached then
				return state, { { to = "app:window", msg = { close = "controls" } } }
			end
			local t = state.sound
			if t.state ~= "playing" and t.state ~= "paused" then return end
			state.ticket += 1
			state.detached = true
			return state, {
				{ to = "app:window", msg = { open = "controls", send = { start = state.ticket, op = t.op, title = state.title },
					closed = { closed = state.ticket, op = t.op } } },
				{ to = "provider:workbench", msg = { action = "mount", version = 1, op = t.op, ticket = state.ticket } },
			}
		elseif msg.closed and msg.closed == state.ticket and state.detached then
			state.detached = false
			return state, {
				{ to = "controls", msg = { ended = msg.closed, op = msg.op } },
				{ to = "provider:workbench", msg = { action = "unmount", op = msg.op, ticket = msg.closed } },
			}
		elseif msg.topic == "provider/workbench" then
			return state, send({ action = "sync" })
		elseif msg.topic == "provider/desktop_session" then
			local host = msg.value
			if type(host) ~= "table" or not host.epoch or host.epoch == state.epoch then return end
			state.epoch, state.ready, state.problem = host.epoch, false, host.problem
			state.loaded, state.note_request = false, state.request + 1
			return state, provider(state, { action = "restore" })
		elseif type(msg.desktop_session) == "table" then
			return state, answer(state, msg.desktop_session)
		elseif msg.typed and state.loaded then
			if state.retry then
				state.text = msg.value
				return state
			end
			return state, replace_text(state, msg.value)
		elseif msg.retry and state.loaded and state.retry then
			return state, replace_text(state, state.text)
		elseif type(msg.note) == "string" and not state.retry and (state.loaded or msg.note == "open") then
			return state, provider(state, { action = msg.note, document = "note" })
		elseif type(msg.authorize) == "string" then
			return state, provider(state, { action = "authorize", document = msg.authorize })
		elseif msg.citation and state.loaded and not state.retry then
			return state, replace_text(state, state.text .. "\n♪ " .. msg.citation .. "\n")
		elseif msg.cabinet then
			state.files, state.total = msg.cabinet.files, msg.cabinet.total
			state.unavailable = msg.cabinet.unavailable
			if not selected(state) then state.selected = nil end
		elseif msg.shelf then
			state.shelf, state.receiver, state.silent, state.online = msg.shelf, msg.receiver, msg.silent, true
			if shelf_index(state) == 0 then state.pinned = if msg.shelf[1] then msg.shelf[1].id else nil end
		elseif msg.title then
			state.title = msg.title
		elseif msg.op and msg.state then
			if msg.state ~= "opening" and state.sound.op ~= msg.op then return end
			state.sound = msg
			if msg.problem then state.error = msg.problem end
			if state.detached and not active(msg) then
				return state, { { to = "app:window", msg = { close = "controls" } } }
			end
		elseif msg.problem then
			state.error = msg.problem
		else
			state.error = nil
			return state, action(state, msg)
		end
	end,
	view = function(state: State, app: any)
		local layout = app.room_layout
		return ui.column {
			grow = true, style = { background = "#073947", padding = 16, gap = 12 },
			ui.row { align = "center", gap = "small", height = 40, shrink = false,
				ui.icon { "audio-waveform", size = 24, style = { color = "#ffca58" } },
				ui.text { "Listening Room", style = { color = "#fffefa" }, size = 21, weight = "semibold" },
				layout_info(layout),
				if layout then ui.column {
					width = if layout.mac then 300 else 390, height = 32, shrink = false,
					ui.view { name = "room_layout", id = "room_layout", props = tostring(layout.serial) },
				} else nil,
				if not layout or layout.summary or layout.title == "" then ui.text {
					if state.online then "Local session" else "Waiting for workbench host", style = { color = "#b9e3db" }, size = "small",
				} else nil,
			},
			if state.error then ui.text { failures[state.error] or state.error, style = { color = "#ffca58" } } else nil,
			ui.row { grow = true, style = { gap = 12 },
				ui.column { width = 430, style = { gap = 12 }, cabinet(state, layout), player(state) },
				ui.column { grow = true, style = { padding = 16, radius = 12, gap = 12, background = "background" },
					ui.row { align = "center", gap = "small", ui.icon { "notebook-pen", tone = "accent" },
						ui.text { "Notes", size = 16, weight = "semibold" } },
					if state.problem then ui.text { reasons[state.problem] or state.problem, tone = "warning" } else nil,
					if state.ready then editor(state) else ui.text { "Waiting for session…", tone = "muted" },
					monitor(state),
				},
			},
			shelf(state),
		}
	end,
}
