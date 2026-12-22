-- A note and a recording that come back after a restart. The host keeps the
-- session and the file. This view knows entry IDs, layout and the note's text,
-- never a path. Restoring shows the recording paused and starts nothing.

local transport = use "player-transport"
local notice = use "notice"

type Document = { status: string?, state: string?, edit: number, gone: boolean, code: string? }
type State = {
	epoch: string?,
	-- Saved views arrived. Nothing is checkpointed before that.
	ready: boolean,
	problem: string?,
	note: Document,
	text: string,
	song: Document,
	position: number,
	request: number,
	-- No earlier answer can describe the text now in the editor.
	note_request: number,
	loaded: boolean,
	retry: boolean,
	checkpoint_frame: number,
}

-- The field's text and the player's place belong to this load of the window.
local RATE = 48000

local reasons: { [string]: string } = {
	busy = "Another window has this session open.",
	conflict = "The file changed on disk. Your text is still here.",
	denied = "Player needs your permission to open this recording again.",
	disabled = "Nothing was saved.",
	invalid = "The saved session is damaged. It was left as it is.",
	missing = "The file is gone. Your session still remembers where it was open.",
	offline = "The app that has this recording isn’t running.",
	unavailable = "The file can’t be reached right now. Try again.",
	unsupported = "This was saved by a newer version. It was left as it is.",
}

local function provider(state: State, msg: any): { any }
	state.request += 1
	msg.request = `s{state.request}`
	return { { to = "provider:desktop_session", msg = msg } }
end

local function checkpoint(state: State): { any }
	if not state.ready then return {} end
	state.checkpoint_frame = state.position
	return provider(state, { action = "checkpoint", views = {
		editor = { component = "note.editor", document = "note" },
		player = { component = "player.transport", document = "song", state = { position = state.position } },
	} })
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
	learn(state.song, reply.documents.song or {})
	local player = reply.views.player
	if player and player.state and type(player.state.position) == "number" then
		state.position = player.state.position
	end
	local sends = checkpoint(state)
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
	local doc = if reply.document == "song" then state.song else state.note
	if doc == state.note then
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
			align = "center", gap = "small",
			ui.text { "Session notes", weight = "semibold" }, badge(note), ui.spacer(), table.unpack(choices),
		},
		if why then ui.text { why, tone = "warning", size = "small" } else nil,
		if note.state and state.loaded then ui.input {
			id = "note", value = state.text, change = { typed = true }, submit = { note = "save" },
			multiline = true, rows = 10, placeholder = "Write something…",
		} else nil,
	}
end

local function player(state: State, sound: any): Child
	local song = state.song
	if song.status ~= "ready" and song.status ~= "changed" then
		return ui.row {
			align = "center", gap = "small",
			style = { padding = 12, radius = 10, border = true, border_color = "border" },
			ui.icon { "headphones", tone = "muted" },
			ui.column { grow = true,
				ui.text { "Recording", weight = "semibold" },
				ui.text { reasons[song.status or "offline"] or reasons.offline, size = "small", tone = "muted" } },
			ui.button { if song.status == "denied" then "Allow…" else "Try Again", small = true, variant = "outline", msg = { authorize = "song" } },
		}
	end
	local duration = if sound then sound.duration or 0 else 0
	return transport {
		version = 1, title = "Recording",
		state = if sound and sound.playing then "playing" else "paused",
		position = math.min(state.position, duration), duration = duration, sample_rate = RATE,
		commands = { pause = true, resume = true, seek = true },
		pause_msg = { sound = "pause" }, resume_msg = { sound = "play" }, seek_msg = { seek = true },
		seek_back_msg = { step = -5 }, seek_forward_msg = { step = 5 },
	}
end

return mod<<State>> {
	about = { version = "0.1", description = "A note and a recording that survive a restart, with conflicts and permissions." },
	window = { size = { width = 680, height = 480 } },
	subscribe = { "provider/desktop_session", "provider/session_player" },

	init = function(): State
		local function blank(): Document return { edit = 1, gone = false } end
		return { ready = false, note = blank(), song = blank(), text = "", position = 0, request = 0, note_request = 0, loaded = false, retry = false, checkpoint_frame = 0 }
	end,

	update = function(state: State, msg: any): ...any
		if type(msg) ~= "table" then return end
		if msg.topic == "provider/desktop_session" then
			local host = msg.value
			if type(host) ~= "table" or not host.epoch or host.epoch == state.epoch then return end
			state.epoch, state.ready, state.problem = host.epoch, false, host.problem
			state.loaded, state.note_request = false, state.request + 1
			return state, provider(state, { action = "restore" })
		elseif msg.topic == "provider/session_player" then
			local sound = msg.value
			if type(sound) ~= "table" or not sound.position then return end
			state.position = sound.position
			-- Use the existing playback events. No timer or writes while idle.
			if sound.playing and math.abs(state.position - state.checkpoint_frame) < RATE then return state end
			return state, checkpoint(state)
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
		elseif msg.sound then
			return state, { { to = "provider:session_player", msg = { [msg.sound] = state.position } } }
		elseif msg.seek or msg.step then
			local frame = if msg.step then state.position + msg.step * RATE else tonumber(msg.value) or state.position
			state.position = math.max(0, math.floor(frame + 0.5))
			local sends: { any } = { { to = "provider:session_player", msg = { seek = state.position } } }
			return state, sends
		end
	end,

	view = function(state: State, app)
		if not state.ready then
			return ui.column {
				grow = true, align = "center", justify = "center", gap = "small",
				ui.icon { "history", size = 28, tone = "muted" },
				ui.text { if state.problem then reasons[state.problem] or "This session can’t be opened." else "No session host", weight = "semibold" },
				ui.text { "Open the desktop_session example to keep a session.", tone = "muted" },
			}
		end
		return ui.column {
			grow = true, gap = "normal", style = { padding = 16 },
			if state.problem then notice { reasons[state.problem] or state.problem, tone = "warning" } else nil,
			editor(state),
			ui.column { height = 128, player(state, app.session_player) },
		}
	end,
}
