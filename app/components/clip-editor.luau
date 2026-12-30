-- A video beside the chat that made it, with as little to change it as it
-- needs: one clip has a thin strip to trim; several, a title or music have a
-- timeline. The agent sets the cut in its props and the user changes it by
-- hand, both undone the same way; the `media` provider plays and saves it.
-- One plays at a time in the app: another that starts takes the picture, and
-- this one shows its poster.

local clip_controls = use "clip-controls"
local clip_cut: any = use "clip-cut"
local cut_model: any = clip_cut {}
local clip_notes = use "clip-notes"
local clip_stage = use "clip-stage"
local clip_strip = use "clip-strip"
local run_command = use "run-command"

type Shot = { id: string, path: string, from: number, to: number?, name: string? }
type Title = { id: string, text: string, at: number, length: number }
type Music = { id: string, path: string, volume: number?, at: number, from: number, length: number? }
type Cut = { shots: { Shot }, titles: { Title }, music: { Music }, off: { [string]: boolean }, locked: { [string]: boolean } }
type Mark = { x: number, y: number, width: number, height: number }
type Note = { at: number, path: string, source: number, text: string, mark: Mark? }
type Still = { path: string, at: number, file: string?, width: number?, height: number?, duration: number?, error: string? }
type Marker = { id: string, label: string, from: number, to: number? }
type Compare = { label: string?, path: string }

type Props = {
	id: string?,
	path: string?,
	title: string?,
	clips: { any }?,
	titles: { any }?,
	music: any,
	timeline: boolean?,
	review: boolean?,
	markers: { Marker }?,
	compare: Compare?,
	on_moment: any?,
	on_comment: any?,
	media: any,
	to: string?,
}

type State = {
	-- What the provider calls this editor: another chat's may have its id.
	me: string,
	cut: Cut,
	-- What the props said, so that only a new cut of the agent's replaces it.
	given: string,
	undo: { Cut },
	redo: { Cut },
	lengths: { [string]: number },
	next: number,
	-- Where it was left, in seconds of the cut, and last known fps.
	at: number,
	fps: number,
	poster: Still?,
	selected: { string },
	timeline: boolean?,
	-- The cut as an end of the strip was pressed.
	trim: Cut?,
	-- Editorial review state: speed, mute, loop range, active beat, compare still.
	rate: number,
	muted: boolean,
	looping: { from: number, to: number }?,
	loop_in: number?,
	loop_out: number?,
	marker: string?,
	menu: string?,
	comparing: boolean,
	compare_wants: { path: string, at: number }?,
	compare_still: Still?,
	-- The picture held to draw on, while there is one.
	held: Still?,
	-- Which file and second of it that is.
	wants: { path: string, at: number }?,
	holding: boolean,
	from: { number }?,
	mark: Mark?,
	words: string,
	notes: { Note },
	saving: boolean?,
	refused: string?,
	-- The files the provider opens only once the user picked them.
	ask: { string }?,
	width: number?,
	height: number?,
	-- What it needs installed: the command's overlay, how far it got, and
	-- which shell it is; or put off.
	installing: boolean?,
	ran: string?,
	tries: number,
	later: boolean?,
}

-- The timeline's rows and ruler, and the least a shot lasts.
local RULER, VIDEO_ROW, TITLE_ROW, MUSIC_ROW = 29, 46, 28, 42
local LEAST: number = cut_model.LEAST
local MOST_NOTES = 40
-- A drag shorter than this, in fractions of the picture, is a click.
local CLICK = 0.015
-- The timeline's rows, and what each is called in the provider's cut.
local TITLES: string, VIDEO: string, MUSIC: string = cut_model.TITLES, cut_model.VIDEO, cut_model.MUSIC
local file_name, smpte, frame_index = cut_model.file_name, cut_model.smpte, cut_model.frame_index
local copy, read, ends, lasts, total = cut_model.copy, cut_model.read, cut_model.ends, cut_model.lasts, cut_model.total
local under, place, apply, change, swap, document = cut_model.under, cut_model.place, cut_model.apply, cut_model.change, cut_model.swap, cut_model.document

-- What is asked of the provider --------------------------------------------------
local function ask(props: Props, msg: any): any
	return { to = props.to or "provider:media", msg = msg }
end
local function still(props: Props, path: string, at: number, width: number): any
	return ask(props, { still = { path = path, at = at, width = width } })
end
-- Opens the cut, or tells what changed; `how` says where to and if it plays.
local function play(props: Props, state: State, cut: Cut, how: any?): any
	local msg = { id = state.me, shots = {}, titles = cut.titles, music = cut.music, from = state.at,
		hidden = { video = cut.off[VIDEO], titles = cut.off[TITLES], music = cut.off[MUSIC] } } :: any
	for index, shot in cut.shots do
		msg.shots[index] = { path = shot.path, from = shot.from, to = shot.to }
	end
	for key, value in how or {} do
		msg[key] = value
	end
	return ask(props, { cut = msg })
end
-- The pictures and lengths of every file in the cut.
local function learn(props: Props, state: State): { any }
	local paths, seen, sends = {}, {}, {}
	for _, shot in state.cut.shots do
		if not seen[shot.path] then
			seen[shot.path] = true
			table.insert(paths, shot.path)
			table.insert(sends, still(props, shot.path, shot.from, 1280))
		end
	end
	if #paths == 0 then
		return {}
	end
	for _, piece in state.cut.music do
		if not seen[piece.path] then
			seen[piece.path] = true
			table.insert(paths, piece.path)
		end
	end
	table.insert(sends, 1, ask(props, { probe = paths }))
	return sends
end

-- The first file of the cut that only the user can open, if any.
local function asks(state: State): string?
	for _, path in state.ask or {} do
		for _, list in { state.cut.shots, state.cut.music } :: { { any } } do
			for _, clip in list do
				if clip.path == path then
					return path
				end
			end
		end
	end
	return nil
end

local function find_marker(markers: { Marker }?, id: string?): (Marker?, number)
	if not markers or not id then
		return nil, 0
	end
	for index, marker in markers do
		if marker.id == id then
			return marker, index
		end
	end
	return nil, 0
end

-- The marker covering `at` (or the explicitly selected one), for callbacks.
local function marker_for(props: Props, state: State, at: number): Marker?
	local markers = props.markers
	if not markers or #markers == 0 then
		return nil
	end
	local chosen = find_marker(markers, state.marker)
	if chosen and at >= chosen.from - 0.05 and (chosen.to == nil or at <= chosen.to + 0.05) then
		return chosen
	end
	local best: Marker? = nil
	for _, marker in markers do
		if marker.from <= at + 0.05 and (marker.to == nil or at <= marker.to + 0.05) then
			best = marker
		end
	end
	return best
end

-- Clones a callback template (`on_moment` / `on_comment`) and attaches the
-- current moment metadata, ready to send to `"parent"`.
local function parent_event(template: any, props: Props, state: State, at: number, extra: { [string]: any }?): any?
	if type(template) ~= "table" then
		return nil
	end
	local fps = if state.fps > 0 then state.fps else 30
	local shot, _, start = under(state, at)
	local marker = marker_for(props, state, at)
	local payload: { [string]: any } = table.clone(template)
	payload.at = at
	payload.frame = frame_index(at, fps)
	payload.fps = fps
	payload.timecode = smpte(at, fps)
	payload.shot = if shot
		then { id = shot.id, path = shot.path, name = shot.name, source = math.max(0, shot.from + at - start) }
		else nil
	payload.marker = if marker
		then { id = marker.id, label = marker.label, from = marker.from, to = marker.to }
		else nil
	for key, value in extra or {} do
		payload[key] = value
	end
	return { to = "parent", msg = payload }
end

local function compare_request(props: Props, state: State, at: number): any?
	if not state.comparing or type(props.compare) ~= "table" or type(props.compare.path) ~= "string" then
		return nil
	end
	state.compare_wants = { path = props.compare.path, at = at }
	return still(props, props.compare.path, at, 960)
end

-- What is drawn -------------------------------------------------------------------
local function problem(media: any, poster: Still?): string?
	if media == nil then
		return "This app can't play videos"
	elseif media.state == "failed" then
		return `The player didn't start: {media.error or "no reason given"}`
	elseif media.state == "building" then
		return "Getting the player ready. The first time takes a minute."
	end
	return poster and poster.error
end

-- The install command, typed in a shell. Homebrew installs FFmpeg, so
-- without it there are two, one after the other.
local function installer(install: any, state: State): Element
	local first = install.homebrew == true
	return run_command {
		id = `{if first then "homebrew" else "ffmpeg"}-{state.tries}`,
		open = state.installing == true, command = install.command, verb = "install", state = state.ran,
		title = if first then "First, install Homebrew" else "Install FFmpeg",
		why = if first
			then "Homebrew is the tool that installs FFmpeg. It asks for your Mac's password; nothing shows as you type it. FFmpeg comes next."
			else "The command is already typed for you. It takes a few minutes, and the video is ready when it's done.",
		step = if first then "Step 1 of 2" else nil,
		dismiss = "installed", shell = { shell = true, homebrew = first }, exit = { gone = true },
	}
end

local PROPS = {
	["id"] = "an id of its own in the window",
	["path"] = "the video file, an absolute path (.mp4, .mov, .mkv), for one played whole",
	["clips"] = "instead of `path`: the shots in order, { path, from?, to?, name? }, `from` and `to` in the file's seconds; a file may come several times",
	["titles"] = "words over the picture: { text, at, length? = 3 }, `at` in the cut's seconds",
	["music"] = "a sound file under it all: { path, volume? = 0.3, at?, from?, length? }, `at` in the cut's seconds, `from` in the file's; or a list of these",
	["title"] = "what it shows: its saved file's name, and said with the notes",
	["timeline"] = "true opens on the timeline even for one clip",
	["review"] = "true adds editorial review controls: frame stepping, SMPTE timecode, fps/frame readout, playback speed, loop, mute, Comment, and Compare",
	["markers"] = "named beats or scenes, { { id, label, from, to? } }: adds a marker selector with In/Out loop controls",
	["compare"] = "optional second cut to compare side by side: { label?, path } (renders as a synchronized still beside the active video)",
	["on_moment"] = "message template sent to the parent mod on pause, seek, frame step, or marker pick with `{ at, frame, fps, timecode, shot?, marker? }` merged",
	["on_comment"] = "message template sent to the parent mod when a frame note is added, with `{ at, frame, fps, timecode, shot?, marker?, note, mark?, still? }` merged",
	["media"] = "stands in for `app.media`, for a preview",
	["to"] = "where its requests go (default \"provider:media\"; \"parent\" sends them to the mod, as a demo does)",
}

return component {
	title = "Clip Editor",
	category = "Data",
	icon = "film",
	description = "A video to watch, trim, mark up and save. One clip has a thin strip to trim it; several clips, titles or music have a timeline. It fills the space it gets.",
	when = "Show or make a video: a recording of what an agent changed, a demo cut from several. Beside a chat, give it the whole window. For frames another process makes live use `video-viewer`; for sound use `audio-clip`. Needs the `media` provider (macOS), and the mod that draws it in that provider's `components`.",
	props = PROPS,
	styles = {
		[".clip-editor"] = { padding = { 16, 20 } },
		[".clip-editor-frame"] = { background = "#000000", radius = 10 },
		[".clip-editor-offer"] = { background = "muted", radius = 10 },
		[".clip-editor-start"] = { background = "#000000aa", color = "#ffffff", radius = 999 },
		[".clip-editor-ring"] = { border = "all", border_color = "warning", radius = 6 },
		[".clip-editor-timeline"] = { border = "all", border_color = "border", radius = 8 },
	},
	example = {
		id = "example",
		path = "/Users/you/clips/calculator.mp4",
		title = "The calculator",
		media = { ready = false, state = "waiting" },
		to = "parent",
	},
	usage = [[local clip_editor = use "clip-editor"

clip_editor { id = "demo", title = "The calculator",
	clips = { { path = "/Users/you/clips/calculator.mp4", from = 2, to = 11, name = "Drag a slider" } },
	titles = { { text = "Rent or buy?", at = 0, length = 3 } } }]],

	init = function(previous: any, props: Props)
		local kept: any = previous or {}
		local cut, given = read(props)
		local state: State = {
			me = kept.me or string.format("%s-%08x", props.id or "clip", math.random(0, 0x7fffffff)),
			cut = kept.cut or cut, given = kept.given or given, undo = kept.undo or {}, redo = kept.redo or {}, lengths = kept.lengths or {}, next = kept.next or 0,
			at = kept.at or 0, fps = kept.fps or 30,
			rate = kept.rate or 1, muted = kept.muted == true, looping = kept.looping, loop_in = kept.loop_in, loop_out = kept.loop_out, marker = kept.marker,
			comparing = kept.comparing == true,
			holding = false, selected = {}, timeline = kept.timeline, words = kept.words or "", notes = kept.notes or {},
			width = kept.width, height = kept.height, tries = kept.tries or 1, later = kept.later,
		}
		return state, learn(props, state)
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		-- The user's change: shown at once, played from there.
		local function changed(cut: Cut, how: any?): (State?, { any }?)
			if not change(state, cut) then
				return state, nil
			end
			return state, { play(props, state, state.cut, how) }
		end
		local function finish_moment(sends: { any }, at: number)
			local comp = compare_request(props, state, at)
			if comp then
				table.insert(sends, comp)
			end
			local ev = parent_event(props.on_moment, props, state, at, nil)
			if ev then
				table.insert(sends, ev)
			end
		end
		-- Holds the picture at `at`, or the one `note` is about, to draw on.
		local function hold(at: number, note: Note?): { any }
			local shot, _, start = under(state, at)
			if not shot then
				return {}
			end
			state.at, state.holding, state.mark, state.from, state.held = at, true, nil, nil, nil
			local wants = { path = shot.path, at = math.max(0, shot.from + at - start) }
			if note then
				wants = { path = note.path, at = note.source }
			end
			state.wants = wants
			return { ask(props, "pause"), still(props, wants.path, wants.at, 1920) }
		end
		if type(msg) == "table" and type(msg.fps) == "number" and msg.fps > 0 then
			state.fps = msg.fps
		end
		local active = if type(msg) == "table" and msg.active ~= nil
			then msg.active == true
			elseif props.media ~= nil then props.media.clip == state.me
			else true
		-- The button sends the name, Return a table with the name and the text.
		if msg == "add" or (type(msg) == "table" and msg.msg == "add") then
			local words = string.match(state.words, "^%s*(.-)%s*$") or ""
			local held = state.wants
			if words == "" or #state.notes >= MOST_NOTES or not held then
				return nil, nil
			end
			local mark = state.mark
			local still_file = state.held and state.held.file or nil
			table.insert(state.notes, { at = state.at, path = held.path, source = held.at, text = words, mark = mark })
			table.sort(state.notes, function(a: Note, b: Note)
				return a.at < b.at
			end)
			state.words, state.mark, state.holding = "", nil, false
			local ev = parent_event(props.on_comment, props, state, state.at, { note = words, mark = mark, still = still_file })
			return state, if ev then { ev } else nil
		elseif msg == "install" then
			-- What ran out is not typed again: a new shell has it typed.
			if state.ran == "failed" or state.ran == "done" then
				state.tries, state.ran = state.tries + 1, nil
			end
			state.installing = true
			return state, nil
		elseif msg == "later" then
			state.later = true
			return state, nil
		elseif msg == "installed" then
			state.installing = false
			-- They may have done it their own way.
			return state, if state.ran == "running" then nil else { ask(props, "again") }
		elseif msg == "choose" then
			local path = asks(state)
			return nil, path and { { to = "app:pick", msg = { kind = "open", prompt = "Open", reply = { chose = path } } } } or nil
		elseif msg == "watch" then
			state.holding, state.mark, state.words = false, nil, ""
			return state, nil
		elseif msg == "undo" or msg == "redo" then
			local from, into = state.undo, state.redo
			if msg == "redo" then
				from, into = into, from
			end
			local cut = table.remove(from)
			if not cut then
				return nil, nil
			end
			table.insert(into, state.cut)
			state.cut, state.at = cut, math.min(state.at, total(state, cut))
			return state, { play(props, state, cut) }
		elseif msg == "tracks" then
			state.timeline = true
			return state, nil
		elseif msg == "strip" then
			state.timeline = false
			return state, nil
		elseif msg == "delete" then
			local cut = copy(state.cut)
			for _, id in state.selected do
				apply(state, cut, { op = "remove", clip = id })
			end
			state.selected = {}
			return changed(cut)
		elseif msg == "save" then
			state.saving, state.refused = true, nil
			return state, { play(props, state, state.cut), ask(props, { save = { name = props.title or "", id = state.me } }) }
		elseif msg == "stop" then
			state.saving = nil
			return state, { ask(props, { save = false }) }
		elseif msg == "show" then
			return nil, { ask(props, "show") }
		elseif msg == "toggle-mute" or (type(msg) == "table" and msg.toggle_mute) then
			state.muted = not state.muted
			return state, if active then { ask(props, { volume = if state.muted then 0 else 1 }) } else nil
		elseif msg == "clear-loop" or (type(msg) == "table" and msg.clear_loop) then
			state.looping, state.loop_in, state.loop_out = nil, nil, nil
			return state, if active then { ask(props, { loop = false }) } else nil
		elseif msg == "close-menu" then
			state.menu = nil
			return state, nil
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif type(msg.still) == "table" then
			local got: Still = msg.still
			if got.duration then
				state.lengths[got.path] = got.duration
				for _, shot in state.cut.shots do
					if shot.path == got.path then
						shot.from = math.clamp(shot.from, 0, math.max(0, got.duration - LEAST))
						shot.to = if shot.to then math.clamp(shot.to, math.min(shot.from + LEAST, got.duration), got.duration) else nil
					end
				end
			end
			local first = state.cut.shots[1]
			local wants = state.wants
			local c_wants = state.compare_wants
			if state.holding and state.held == nil and wants and got.path == wants.path and math.abs(got.at - wants.at) < 0.001 then
				state.held = got
			elseif c_wants and got.path == c_wants.path then
				if state.comparing and math.abs(got.at - c_wants.at) < 0.001 then
					state.compare_still = got
				end
			elseif first and got.path == first.path then
				state.poster = got
			end
			return state, nil
		elseif msg.chose then
			local picked = msg.paths and msg.paths[1]
			if type(picked) ~= "string" then
				return nil, nil
			end
			swap(state, msg.chose, picked)
			state.ask = nil
			-- The cut that was refused for want of it, too.
			local sends = learn(props, state)
			table.insert(sends, play(props, state, state.cut, { play = false }))
			return state, sends
		elseif type(msg.media) == "table" and type(msg.media.ask) == "table" then
			state.ask, state.saving = msg.media.ask, nil
			return state, nil
		elseif type(msg.media) == "table" then
			state.saving, state.refused = nil, msg.media.error
			return state, nil
		elseif msg.shell then
			if msg.event == "started" then
				state.ran = "running"
			elseif msg.event == "finished" and state.ran == "running" then
				if msg.status ~= 0 then
					state.ran = "failed"
					return state, nil
				end
				-- After Homebrew comes FFmpeg, in a shell of its own that finds it.
				if msg.homebrew then
					state.tries, state.ran = state.tries + 1, nil
				else
					state.ran = "done"
				end
				return state, { ask(props, "again") }
			end
			return state, nil
		elseif msg.gone then
			state.installing, state.ran, state.tries = false, nil, state.tries + 1
			return state, nil
		elseif msg.measured then
			state.width, state.height = msg.width, msg.height
			local sends: { any } = {}
			if state.comparing and props.compare and type(props.compare.path) == "string" and props.compare.path ~= "" then
				if not state.compare_wants or state.compare_wants.path ~= props.compare.path then
					state.compare_still = nil
					local req = compare_request(props, state, state.at)
					if req then
						table.insert(sends, req)
					end
				end
			end
			if msg.given == nil or msg.given == state.given then
				return state, if #sends > 0 then sends else nil
			end
			-- The agent changed the cut: the user's can be undone back to.
			local cut, given = read(props)
			state.given, state.selected, state.trim = given, {}, nil
			if not change(state, cut) then
				return state, if #sends > 0 then sends else nil
			end
			for _, m in learn(props, state) do
				table.insert(sends, m)
			end
			table.insert(sends, play(props, state, state.cut, { play = false }))
			return state, sends
		elseif msg.alive then
			-- Its place, should another editor take the player.
			state.at = msg.at or state.at
			return state, { ask(props, "watching") }
		elseif msg.toggle ~= nil then
			state.holding, state.mark = false, nil
			if msg.toggle then
				local sends: { any } = { play(props, state, state.cut, { play = true }) }
				if math.abs(state.rate - 1) > 0.01 then
					table.insert(sends, ask(props, { rate = state.rate }))
				end
				if state.muted then
					table.insert(sends, ask(props, { volume = 0 }))
				end
				if state.looping then
					table.insert(sends, ask(props, { loop = state.looping }))
				end
				return state, sends
			end
			state.at = msg.at or state.at
			local sends: { any } = { ask(props, "pause") }
			finish_moment(sends, state.at)
			return state, sends
		elseif type(msg.step) == "number" then
			state.holding, state.mark = false, nil
			local length = total(state, state.cut)
			local fps = if state.fps > 0 then state.fps else 30
			local base = if type(msg.at) == "number" then msg.at else state.at
			local delta = if msg.step >= 0 then math.floor(msg.step + 0.5) else math.ceil(msg.step - 0.5)
			local next_frame = math.max(0, frame_index(base, fps) + delta)
			state.at = math.clamp(next_frame / fps, 0, length)
			local sends: { any } = if active
				then { ask(props, { step = delta }) }
				else { play(props, state, state.cut, { play = false, at = state.at }) }
			finish_moment(sends, state.at)
			return state, sends
		elseif type(msg.menu) == "string" then
			state.menu = if state.menu == msg.menu then nil else msg.menu
			return state, nil
		elseif type(msg.set_rate) == "number" then
			state.menu = nil
			state.rate = math.clamp(msg.set_rate, 0.25, 4)
			return state, if active then { ask(props, { rate = state.rate }) } else nil
		elseif msg.toggle_loop then
			if state.looping then
				state.looping = nil
				return state, if active then { ask(props, { loop = false }) } else nil
			end
			local marker = find_marker(props.markers, state.marker)
			local length = if type(msg.length) == "number" and msg.length > 0 then msg.length else total(state, state.cut)
			local from_at: number? = nil
			local to_at: number? = nil
			local cur_in, cur_out = state.loop_in, state.loop_out
			if marker and marker.to and marker.to > marker.from then
				from_at, to_at = marker.from, marker.to
			elseif cur_in and cur_out and cur_out > cur_in then
				from_at, to_at = cur_in, cur_out
			elseif length > 0 then
				from_at, to_at = 0, length
			end
			if from_at and to_at and to_at > from_at then
				state.looping = { from = from_at, to = to_at }
				return state, if active then { ask(props, { loop = state.looping }) } else nil
			end
			return state, nil
		elseif type(msg.mark_in) == "number" then
			local mark_in = math.max(0, msg.mark_in)
			state.loop_in = mark_in
			local cur_out = state.loop_out
			if cur_out and cur_out > mark_in then
				state.looping = { from = mark_in, to = cur_out }
				return state, if active then { ask(props, { loop = state.looping }) } else nil
			end
			return state, nil
		elseif type(msg.mark_out) == "number" then
			local mark_out = math.max(0, msg.mark_out)
			state.loop_out = mark_out
			local from_at = state.loop_in or 0
			if mark_out > from_at then
				state.loop_in = from_at
				state.looping = { from = from_at, to = mark_out }
				return state, if active then { ask(props, { loop = state.looping }) } else nil
			end
			return state, nil
		elseif msg.pick_marker ~= nil or type(msg.step_marker) == "number" then
			state.menu = nil
			local markers = props.markers or {}
			local chosen: Marker? = nil
			if type(msg.step_marker) == "number" and #markers > 0 then
				local _, current_index = find_marker(markers, state.marker)
				local next_index = if current_index == 0
					then (if msg.step_marker > 0 then 1 else #markers)
					else ((current_index - 1 + msg.step_marker) % #markers) + 1
				chosen = markers[next_index]
			elseif type(msg.pick_marker) == "string" then
				chosen = find_marker(markers, msg.pick_marker)
			end
			if not chosen then
				state.marker = nil
				local sends: { any } = {}
				if state.looping and state.loop_in == nil then
					state.looping = nil
					table.insert(sends, ask(props, { loop = false }))
				end
				finish_moment(sends, state.at)
				return state, sends
			end
			state.marker = chosen.id
			state.at = math.clamp(chosen.from, 0, total(state, state.cut))
			local sends: { any } = { play(props, state, state.cut, { at = state.at }) }
			if chosen.to and chosen.to > chosen.from and state.looping then
				state.looping = { from = chosen.from, to = chosen.to }
				table.insert(sends, ask(props, { loop = state.looping }))
			end
			finish_moment(sends, state.at)
			return state, sends
		elseif msg.toggle_compare then
			state.comparing = not state.comparing
			local at = if type(msg.at) == "number" then msg.at else state.at
			if state.comparing then
				state.compare_still = nil
				local req = compare_request(props, state, at)
				return state, if req then { req } else nil
			end
			state.compare_wants, state.compare_still = nil, nil
			return state, nil
		elseif msg.trim then
			local shot = state.cut.shots[1]
			local value, length = msg.value, shot and state.lengths[shot.path]
			if type(value) ~= "number" or not shot or not length or (msg.edge and state.cut.locked[VIDEO]) then
				return nil, nil
			end
			if not msg.edge then
				state.at = math.clamp(value - shot.from, 0, lasts(state, shot))
				local sends: { any } = { play(props, state, state.cut, { at = state.at }) }
				if msg.phase == "up" or msg.phase == nil then
					finish_moment(sends, state.at)
				end
				return state, sends
			end
			if msg.phase == "down" or state.trim == nil then
				state.trim = copy(state.cut)
			end
			if msg.edge == "from" then
				shot.from = math.clamp(value, 0, math.max(0, ends(state, shot) - LEAST))
			else
				shot.to = math.clamp(value, math.min(shot.from + LEAST, length), length)
			end
			if msg.phase ~= "up" then
				-- The whole file meanwhile, so the picture follows the end.
				local whole: Cut = { shots = { { id = shot.id, path = shot.path, from = 0 } }, titles = {}, music = {}, off = {}, locked = {} }
				return state, { play(props, state, whole, { at = math.min(value, length - 0.05), play = false }) }
			end
			local before, after = state.trim :: Cut, state.cut
			state.trim, state.cut = nil, before
			change(state, after)
			state.at = if msg.edge == "from" then 0 else math.max(0, lasts(state, shot) - 0.05)
			return state, { play(props, state, state.cut, { at = state.at }) }
		elseif type(msg.edit) == "table" then
			local cut = copy(state.cut)
			for _, op in msg.edit.ops do
				apply(state, cut, op)
			end
			return changed(cut)
		elseif msg.split then
			state.at = msg.split
			local cut = copy(state.cut)
			apply(state, cut, { op = "split", at = msg.split })
			state.timeline = if #cut.shots > 1 then true else state.timeline
			return changed(cut)
		elseif type(msg.selected) == "table" then
			state.selected = msg.selected
			return state, nil
		elseif msg.seek then
			state.at = math.clamp(msg.seek, 0, total(state, state.cut))
			local sends: { any } = { play(props, state, state.cut, { at = state.at }) }
			finish_moment(sends, state.at)
			return state, sends
		elseif msg.play then
			-- Its own cut, whichever is open.
			return state, { play(props, state, state.cut, { play = "toggle" }) }
		elseif msg.hold then
			return state, hold(msg.at)
		elseif msg.draw then
			if msg.phase == "down" then
				state.from, state.mark = { msg.x, msg.y }, nil
			elseif state.from and (msg.phase == "move" or msg.phase == "up") then
				local x, y = math.clamp(msg.x, 0, 1), math.clamp(msg.y, 0, 1)
				local left, top = math.min(x, state.from[1]), math.min(y, state.from[2])
				local mark = { x = left, y = top, width = math.abs(x - state.from[1]), height = math.abs(y - state.from[2]) }
				state.mark = if mark.width > CLICK and mark.height > CLICK then mark else nil
				if msg.phase == "up" then
					state.from = nil
				end
			end
			return state, nil
		elseif msg.typed then
			state.words = msg.value or ""
			return state, nil
		elseif msg.drop then
			table.remove(state.notes, msg.drop)
			return state, nil
		elseif msg.look then
			local note = state.notes[msg.look]
			if not note then
				return nil, nil
			end
			local sends = hold(place(state, note.path, note.source, note.at), note)
			state.mark = note.mark
			finish_moment(sends, state.at)
			return state, sends
		end
		return nil, nil
	end,

	build = function(props: Props, state: State, app: any)
		local media: any = props.media or (app and app.media)
		local poster = state.poster
		local active = media ~= nil and media.ready == true and media.clip == state.me
		local playing = active and media.playing == true
		local length = total(state, state.cut)
		local at: number = if active and not state.holding and not state.trim then media.playhead or 0 else state.at
		local fps: number = if active and type(media.fps) == "number" and media.fps > 0 then media.fps else state.fps
		local frame: number = if active and type(media.frame) == "number" and not state.holding and not state.trim then media.frame else frame_index(at, fps)
		local rate: number = if active and type(media.rate) == "number" and media.rate > 0 then media.rate else state.rate
		local install = if media ~= nil and media.state == "missing" then media.install else nil
		local trouble = problem(media, poster) or (active and media.error) or nil
		local wants = if install then nil else asks(state)
		local ready = trouble == nil and install == nil and wants == nil and length > 0
		local plain = #state.cut.shots == 1 and #state.cut.titles == 0 and #state.cut.music == 0
		local tracks = not plain or state.timeline == true or (state.timeline == nil and props.timeline == true)
		local has_markers = type(props.markers) == "table" and #props.markers > 0
		local compare_label: string? = if type(props.compare) == "table" and type(props.compare.path) == "string"
			then (props.compare.label or file_name(props.compare.path))
			else nil

		local timeline = RULER + VIDEO_ROW + (if #state.cut.titles > 0 then TITLE_ROW else 0) + (if #state.cut.music > 0 then MUSIC_ROW else 0)

		-- As large as leaves the rest in sight under it.
		local wide = math.max(240, (state.width or 760) - 40)
		local shape = if poster and poster.width and poster.height then poster.height / poster.width else 9 / 16
		local extra_rows = (if props.review then 44 else 0) + (if has_markers then 44 else 0)
		local under_it = (if tracks then timeline + 12 else 38) + 44 + 32 + extra_rows + (if #state.notes > 0 then 46 else 0)
		local tall = math.max(150, (state.height or 640) - under_it)
		local width = math.floor(math.min(wide, tall / shape))
		local height = math.floor(width * shape)

		local rows: { any } = {
			clip_stage {
				id = props.id, title = props.title, width = width, height = height,
				ready = ready, active = active, playing = playing, at = at,
				media = media, poster = poster, trouble = trouble, install = install, wants = wants, later = state.later,
				holding = state.holding, held = state.held, mark = state.mark, words = state.words,
				comparing = state.comparing and compare_label ~= nil, compare_label = compare_label, compare_still = state.compare_still,
			},
		}

		if not state.holding and not install then
			local shot = state.cut.shots[1]
			local file = shot and media and media.files and media.files[shot.path]
			local whole = shot and state.lengths[shot.path]
			if not tracks and shot and whole then
				table.insert(rows, ui.row { shrink = false, justify = "center", clip_strip {
					width = wide, length = whole, from = shot.from, to = ends(state, shot), at = if state.trim then nil else shot.from + at,
					thumbs = file and file.thumbs, change = if ready then { trim = true } else nil,
				} })
			end
			-- The app exports one movie at a time; only this editor's is told of here.
			local running = media and media.export
			local export = if state.saving and running and running.id == state.me then running else nil
			local busy = export == nil and running ~= nil and running.state == "running"
			local saving = state.saving == true and (running == nil or (export ~= nil and export.state == "running"))
			table.insert(rows, clip_controls {
				at = at, length = length, fps = fps, frame = frame,
				ready = ready, active = active, playing = playing, tracks = tracks, plain = plain,
				undo = #state.undo, redo = #state.redo, selected = #state.selected,
				saving = saving, busy = busy, export_state = export,
				review = props.review, rate = rate, muted = state.muted, looping = state.looping,
				compare_label = compare_label, comparing = state.comparing,
				markers = props.markers, active_marker = state.marker, loop_in = state.loop_in, loop_out = state.loop_out, menu = state.menu,
			})
			if tracks and length > 0 then
				table.insert(rows, ui.column {
					class = "clip-editor-timeline", height = timeline, shrink = false, gap = "none", style = { clip = true },
					ui.tracks { id = `{props.id or "clip"}-tracks`, document = document(state, media), playhead = at, selected = state.selected, camera = { seq = #state.cut.shots + math.floor(length), fit = true } },
				})
			end
			local failed = state.refused or (export and export.state == "failed" and (export.error or "It could not be saved"))
			if failed then
				table.insert(rows, ui.text { failed, size = "small", tone = "danger", wrap = true })
			end
		end

		if #state.notes > 0 and not state.holding then
			local notes: { any } = {}
			for index, note in state.notes do
				notes[index] = table.clone(note)
				notes[index].at = place(state, note.path, note.source, note.at)
			end
			table.insert(rows, clip_notes { notes = notes, title = props.title })
		end
		if install then
			table.insert(rows, installer(install, state))
		end
		-- Measured again as the agent's cut changes, which is how `update` hears.
		local _, given = read(props)
		return ui.column {
			class = "clip-editor", grow = true, scroll = true, scrollbar = false, measure = { measured = true, given = given },
			ui.column { shrink = false, style = { gap = 12 }, table.unpack(rows) },
		}
	end,
}
