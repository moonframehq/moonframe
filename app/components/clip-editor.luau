-- A video beside the chat that made it, with as little to change it as it
-- needs: one clip has a thin strip to trim; several, a title or music have a
-- timeline. The agent sets the cut in its props and the user changes it by
-- hand, both undone the same way; the `media` provider plays and saves it.
-- One plays at a time in the app: another that starts takes the picture, and
-- this one shows its poster.

local clip_notes = use "clip-notes"
local clip_notice = use "clip-notice"
local clip_strip = use "clip-strip"
local icon_button = use "icon-button"
local run_command = use "run-command"

type Shot = { id: string, path: string, from: number, to: number?, name: string? }
type Title = { id: string, text: string, at: number, length: number }
type Music = { id: string, path: string, volume: number?, at: number, from: number, length: number? }
type Cut = { shots: { Shot }, titles: { Title }, music: { Music }, off: { [string]: boolean }, locked: { [string]: boolean } }
type Mark = { x: number, y: number, width: number, height: number }
type Note = { at: number, path: string, source: number, text: string, mark: Mark? }
type Still = { path: string, at: number, file: string?, width: number?, height: number?, duration: number?, error: string? }

type Props = {
	id: string?,
	path: string?,
	title: string?,
	clips: { any }?,
	titles: { any }?,
	music: any,
	timeline: boolean?,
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
	-- Where it was left, in seconds of the cut.
	at: number,
	poster: Still?,
	selected: { string },
	timeline: boolean?,
	-- The cut as an end of the strip was pressed.
	trim: Cut?,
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
local LEAST = 0.2
local MOST_UNDO = 30
local MOST_NOTES = 40
-- A drag shorter than this, in fractions of the picture, is a click.
local CLICK = 0.015
-- The timeline's rows, and what each is called in the provider's cut.
local TITLES, VIDEO, MUSIC = "T1", "V1", "A1"

local function clock(seconds: number): string
	local whole = math.max(0, math.floor(seconds + 0.001))
	return string.format("%d:%02d", whole // 60, whole % 60)
end
local function percent(fraction: number): string
	return `{math.floor(fraction * 100 + 0.5)}%`
end
local function file_name(path: string): string
	return string.match(path, "([^/]+)%.%w+$") or path
end

-- The cut ----------------------------------------------------------------------
local function copy(cut: Cut): Cut
	local shots, titles, music = {}, {}, {}
	for index, shot in cut.shots do
		shots[index] = table.clone(shot)
	end
	for index, title in cut.titles do
		titles[index] = table.clone(title)
	end
	for index, piece in cut.music do
		music[index] = table.clone(piece)
	end
	return { shots = shots, titles = titles, music = music, off = table.clone(cut.off), locked = table.clone(cut.locked) }
end

-- The agent's cut, and a text that is the same while it is.
local function read(props: Props): (Cut, string)
	local cut: Cut = { shots = {}, titles = {}, music = {}, off = {}, locked = {} }
	local said = {}
	for index, clip in props.clips or { { path = props.path } } do
		if type(clip.path) == "string" then
			local from, to = tonumber(clip.from) or 0, tonumber(clip.to)
			table.insert(cut.shots, { id = `s{index}`, path = clip.path, from = math.max(0, from), to = to, name = clip.name })
			table.insert(said, `{clip.path}|{from}|{to}|{clip.name}`)
		end
	end
	for index, title in props.titles or {} do
		if type(title.text) == "string" then
			local at, length = tonumber(title.at) or 0, tonumber(title.length) or 3
			table.insert(cut.titles, { id = `t{index}`, text = title.text, at = math.max(0, at), length = math.max(LEAST, length) })
			table.insert(said, `{title.text}|{at}|{length}`)
		end
	end
	local music: any = if type(props.music) == "table" then props.music else {}
	for index, asked in if music.path then { music } else music :: { any } do
		if type(asked.path) == "string" then
			local at, from, length = tonumber(asked.at) or 0, tonumber(asked.from) or 0, tonumber(asked.length)
			local piece: Music = { id = `m{index}`, path = asked.path, volume = tonumber(asked.volume), at = math.max(0, at), from = math.max(0, from), length = length and math.max(LEAST, length) }
			table.insert(cut.music, piece)
			table.insert(said, `{piece.path}|{piece.volume}|{at}|{from}|{length}`)
		end
	end
	return cut, table.concat(said, "\n")
end

local function ends(state: State, shot: Shot): number
	return shot.to or state.lengths[shot.path] or shot.from
end
local function lasts(state: State, shot: Shot): number
	return math.max(0, ends(state, shot) - shot.from)
end
local function total(state: State, cut: Cut): number
	local sum = 0
	for _, shot in cut.shots do
		sum += lasts(state, shot)
	end
	return sum
end
-- The shot that plays at `at`, its place in the list and where it starts.
local function under(state: State, at: number): (Shot?, number, number)
	local start = 0
	for index, shot in state.cut.shots do
		local long = lasts(state, shot)
		if at < start + long or index == #state.cut.shots then
			return shot, index, start
		end
		start += long
	end
	return nil, 0, 0
end
-- When the second `source` of a file plays now, the nearest to `at` if it
-- does several times; `at` once it is cut out.
local function place(state: State, path: string, source: number, at: number): number
	local best, start = nil, 0
	for _, shot in state.cut.shots do
		local now = start + source - shot.from
		if shot.path == path and source >= shot.from - 0.001 and source <= ends(state, shot) + 0.001 then
			if best == nil or math.abs(now - at) < math.abs(best - at) then
				best = now
			end
		end
		start += lasts(state, shot)
	end
	return best or math.min(at, start)
end

local function moved_shot(state: State, cut: Cut, index: number, start: number)
	local before = 0
	for at = 1, index - 1 do
		before += lasts(state, cut.shots[at])
	end
	local shot = table.remove(cut.shots, index) :: Shot
	-- The edge that leads the way it went, against the middle of the others.
	local edge = if start < before then start else start + lasts(state, shot)
	local place, sum = 1, 0
	for _, other in cut.shots do
		local long = lasts(state, other)
		if edge > sum + long / 2 then
			place += 1
		end
		sum += long
	end
	table.insert(cut.shots, place, shot)
end

-- Does what a gesture on the timeline means (moonframe-edit's operations) to
-- this cut, whose shots always follow each other.
local function apply(state: State, cut: Cut, op: any)
	-- Titles and music lie where they were put; shots follow each other.
	local loose = { { track = TITLES, clips = cut.titles }, { track = MUSIC, clips = cut.music } } :: { { track: string, clips: { any } } }
	local function find(id: string?): (any, { any }, number)
		for _, on in loose do
			for index, clip in on.clips do
				if clip.id == id then
					return clip, on.clips, index
				end
			end
		end
		return nil, {}, 0
	end
	-- A locked track keeps what it has, however that is asked.
	local function held(id: string?): boolean
		for _, on in loose do
			if select(2, find(id)) == on.clips then
				return cut.locked[on.track] == true
			end
		end
		return cut.locked[VIDEO] == true
	end
	local function shift(id: string, start: number?, by: number?)
		if held(id) then
			return
		end
		local clip = find(id)
		if clip then
			clip.at = math.max(0, start or clip.at + (by or 0))
			return
		end
		local sum = 0
		for index, shot in cut.shots do
			if shot.id == id then
				moved_shot(state, cut, index, start or sum + (by or 0))
				return
			end
			sum += lasts(state, shot)
		end
	end
	local function drop(id: string)
		if held(id) then
			return
		end
		local clip, list, at = find(id)
		if clip then
			table.remove(list, at)
			return
		end
		for index, shot in cut.shots do
			if shot.id == id and #cut.shots > 1 then
				table.remove(cut.shots, index)
				return
			end
		end
	end
	-- Until when a title or a piece of music goes on.
	local function stops(clip: any): number
		return clip.at + (clip.length or math.max(LEAST, total(state, cut) - clip.at))
	end
	if op.op == "move" then
		shift(op.clip, op.start, nil)
	elseif op.op == "shift" then
		for _, id in op.clips do
			shift(id, nil, op.by)
		end
	elseif op.op == "remove" then
		drop(op.clip)
	elseif op.op == "remove_clips" then
		for _, id in op.clips do
			drop(id)
		end
	elseif (op.op == "trim" or op.op == "split") and held(op.clip) then
		return
	elseif op.op == "trim" then
		local sum = 0
		for _, shot in cut.shots do
			local long = lasts(state, shot)
			if shot.id == op.clip then
				if op.edge == "start" then
					shot.from = math.clamp(shot.from + op.to - sum, 0, math.max(0, ends(state, shot) - LEAST))
				else
					shot.to = math.clamp(shot.from + op.to - sum, shot.from + LEAST, math.max(shot.from + LEAST, state.lengths[shot.path] or math.huge))
				end
				return
			end
			sum += long
		end
		local clip = find(op.clip)
		if clip and op.edge == "start" then
			-- Music starts no earlier than its file.
			local stop = stops(clip)
			local first = if clip.from then math.max(0, clip.at - clip.from) else 0
			local at = math.clamp(op.to, math.min(first, stop - LEAST), stop - LEAST)
			clip.from = clip.from and clip.from + at - clip.at
			clip.length = stop - at
			clip.at = at
		elseif clip then
			clip.length = math.max(LEAST, op.to - clip.at)
		end
	elseif op.op == "split" then
		local clip, list, where = find(op.clip)
		if clip then
			local on, left = op.at - clip.at, stops(clip) - op.at
			if on < LEAST or left < LEAST then
				return
			end
			local after = table.clone(clip)
			state.next += 1
			after.id, after.at = `c{state.next}`, op.at
			-- Its own length from here on, wherever it is moved.
			after.from, after.length = after.from and after.from + on, left
			clip.length = on
			table.insert(list, where + 1, after)
			return
		end
		local sum = 0
		for index, shot in cut.shots do
			local long = lasts(state, shot)
			if shot.id == op.clip or (op.clip == nil and op.at < sum + long) then
				local at = shot.from + op.at - sum
				if at < shot.from + LEAST or at > shot.from + long - LEAST then
					return
				end
				local after = table.clone(shot)
				state.next += 1
				after.id, after.from, after.to, shot.to = `c{state.next}`, at, ends(state, shot), at
				table.insert(cut.shots, index + 1, after)
				return
			end
			sum += long
		end
	elseif op.op == "set_track" and type(op.props) == "table" then
		for key, value in op.props do
			if key == "locked" then
				cut.locked[op.track] = value == true or nil :: any
			elseif key == "hidden" or key == "muted" then
				cut.off[op.track] = value == true or nil :: any
			end
		end
	end
end

local function same(one: Cut, two: Cut): boolean
	local function flat(cut: Cut): string
		local said = {}
		for _, piece in cut.music do
			table.insert(said, `{piece.id}|{piece.path}|{piece.volume}|{piece.at}|{piece.from}|{piece.length}`)
		end
		for _, shot in cut.shots do
			table.insert(said, `{shot.id}|{shot.path}|{shot.name}|{shot.from}|{shot.to}`)
		end
		for _, title in cut.titles do
			table.insert(said, `{title.id}|{title.text}|{title.at}|{title.length}`)
		end
		for _, id in { TITLES, VIDEO, MUSIC } do
			table.insert(said, `{cut.off[id]}|{cut.locked[id]}`)
		end
		return table.concat(said, "\n")
	end
	return flat(one) == flat(two)
end

-- Makes `cut` the one shown, unless nothing changed; the last can be undone.
local function change(state: State, cut: Cut): boolean
	if same(state.cut, cut) then
		return false
	end
	table.insert(state.undo, state.cut)
	if #state.undo > MOST_UNDO then
		table.remove(state.undo, 1)
	end
	state.cut, state.redo = cut, {}
	state.at = math.min(state.at, total(state, cut))
	return true
end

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
-- The user picked `new` for `old`, in every cut there is to go back to.
local function swap(state: State, old: string, new: string)
	local function into(cut: Cut)
		for _, list in { cut.shots, cut.music } :: { { any } } do
			for _, clip in list do
				if clip.path == old then
					clip.path = new
				end
			end
		end
	end
	into(state.cut)
	for _, cuts in { state.undo, state.redo } do
		for _, cut in cuts do
			into(cut)
		end
	end
end

-- What is drawn -------------------------------------------------------------------
-- A ring two pixels thick, over the picture.
local function ring(mark: Mark): Element
	return ui.column {
		class = "clip-editor-ring",
		area = { left = mark.x, top = mark.y, width = mark.width, height = mark.height },
		ui.column { class = "clip-editor-ring", grow = true },
	}
end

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

-- In the picture's place: a file that the user has to pick to be opened.
local function choose(path: string): Element
	return clip_notice {
		icon = "film", title = `Open “{string.match(path, "([^/]+)$") or path}”?`,
		message = "It isn't a file you gave this app. Pick it to use it here.",
		actions = { { label = "Choose the file…", icon = "folder", msg = "choose" } },
	}
end

-- In the picture's place: what is missing, and a way to get it.
local function offer(later: boolean?): Element
	if later then
		return clip_notice { message = "This video needs FFmpeg", actions = { { label = "Install it", msg = "install" } } }
	end
	return clip_notice {
		icon = "film", title = "Videos need FFmpeg", message = "A free video tool. It isn't on this Mac yet.",
		actions = { { label = "Install FFmpeg", icon = "download", msg = "install" }, { label = "Not now", msg = "later" } },
	}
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

-- The cut as `ui.tracks` draws it.
local function document(state: State, media: any): any
	local cut = state.cut
	local shots, titles = {}, {}
	local sources: { [string]: any } = {}
	local start = 0
	for index, shot in cut.shots do
		local long = math.max(LEAST, lasts(state, shot))
		sources[shot.path] = { path = shot.path, duration = state.lengths[shot.path], video = true }
		shots[index] = { id = shot.id, media = shot.path, start = start, ["in"] = shot.from, duration = long, name = shot.name or file_name(shot.path) }
		start += long
	end
	for index, title in cut.titles do
		titles[index] = { id = title.id, start = title.at, duration = title.length, text = title.text }
	end
	local tracks = { { id = VIDEO, kind = "video", name = "Video", hidden = cut.off[VIDEO], locked = cut.locked[VIDEO], clips = shots } } :: { any }
	if #titles > 0 then
		table.insert(tracks, 1, { id = TITLES, kind = "title", name = "Titles", hidden = cut.off[TITLES], locked = cut.locked[TITLES], clips = titles })
	end
	local music = {}
	for _, piece in cut.music do
		-- What is heard of it: to the end of the cut or of the file.
		local file = media and media.files and media.files[piece.path]
		local whole = file and file.duration
		local long = math.min(piece.length or math.huge, start - piece.at, if whole then whole - piece.from else math.huge)
		sources[piece.path] = sources[piece.path] or { path = piece.path, duration = whole, audio = true }
		if long > 0 then
			table.insert(music, { id = piece.id, media = piece.path, start = piece.at, ["in"] = piece.from, duration = long, name = file_name(piece.path) })
		end
	end
	if #cut.music > 0 then
		table.insert(tracks, { id = MUSIC, kind = "audio", name = "Music", muted = cut.off[MUSIC], locked = cut.locked[MUSIC], clips = music })
	end
	return { version = 1, fps = (media and media.clip == state.me and media.fps) or 30, width = 1920, height = 1080, sample_rate = 48000, media = sources, tracks = tracks }
end

local PROPS = {
	["id"] = "an id of its own in the window",
	["path"] = "the video file, an absolute path (.mp4, .mov, .mkv), for one played whole",
	["clips"] = "instead of `path`: the shots in order, { path, from?, to?, name? }, `from` and `to` in the file's seconds; a file may come several times",
	["titles"] = "words over the picture: { text, at, length? = 3 }, `at` in the cut's seconds",
	["music"] = "a sound file under it all: { path, volume? = 0.3, at?, from?, length? }, `at` in the cut's seconds, `from` in the file's; or a list of these",
	["title"] = "what it shows: its saved file's name, and said with the notes",
	["timeline"] = "true opens on the timeline even for one clip",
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
			at = kept.at or 0, holding = false, selected = {}, timeline = kept.timeline, words = kept.words or "", notes = kept.notes or {},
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
		-- The button sends the name, Return a table with the name and the text.
		if msg == "add" or (type(msg) == "table" and msg.msg == "add") then
			local words = string.match(state.words, "^%s*(.-)%s*$") or ""
			local held = state.wants
			if words == "" or #state.notes >= MOST_NOTES or not held then
				return nil, nil
			end
			table.insert(state.notes, { at = state.at, path = held.path, source = held.at, text = words, mark = state.mark })
			table.sort(state.notes, function(a: Note, b: Note)
				return a.at < b.at
			end)
			state.words, state.mark, state.holding = "", nil, false
			return state, nil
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
			if state.holding and state.held == nil and wants and got.path == wants.path and math.abs(got.at - wants.at) < 0.001 then
				state.held = got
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
			if msg.given == nil or msg.given == state.given then
				return state, nil
			end
			-- The agent changed the cut: the user's can be undone back to.
			local cut, given = read(props)
			state.given, state.selected, state.trim = given, {}, nil
			if not change(state, cut) then
				return state, nil
			end
			local sends = learn(props, state)
			table.insert(sends, play(props, state, state.cut, { play = false }))
			return state, sends
		elseif msg.alive then
			-- Its place, should another editor take the player.
			state.at = msg.at or state.at
			return state, { ask(props, "watching") }
		elseif msg.toggle ~= nil then
			state.holding, state.mark = false, nil
			if msg.toggle then
				return state, { play(props, state, state.cut, { play = true }) }
			end
			state.at = msg.at or state.at
			return state, { ask(props, "pause") }
		elseif msg.trim then
			local shot = state.cut.shots[1]
			local value, length = msg.value, shot and state.lengths[shot.path]
			if type(value) ~= "number" or not shot or not length or (msg.edge and state.cut.locked[VIDEO]) then
				return nil, nil
			end
			if not msg.edge then
				state.at = math.clamp(value - shot.from, 0, lasts(state, shot))
				return state, { play(props, state, state.cut, { at = state.at }) }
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
			return state, { play(props, state, state.cut, { at = state.at }) }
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
		local install = if media ~= nil and media.state == "missing" then media.install else nil
		local trouble = problem(media, poster) or (active and media.error) or nil
		local wants = if install then nil else asks(state)
		local ready = trouble == nil and install == nil and wants == nil and length > 0
		local plain = #state.cut.shots == 1 and #state.cut.titles == 0 and #state.cut.music == 0
		local tracks = not plain or state.timeline == true or (state.timeline == nil and props.timeline == true)

		local timeline = RULER + VIDEO_ROW + (if #state.cut.titles > 0 then TITLE_ROW else 0) + (if #state.cut.music > 0 then MUSIC_ROW else 0)

		-- As large as leaves the rest in sight under it.
		local wide = math.max(240, (state.width or 760) - 40)
		local shape = if poster and poster.width and poster.height then poster.height / poster.width else 9 / 16
		local under_it = (if tracks then timeline + 12 else 38) + 44 + 32 + (if #state.notes > 0 then 46 else 0)
		local tall = math.max(150, (state.height or 640) - under_it)
		local width = math.floor(math.min(wide, tall / shape))
		local height = math.floor(width * shape)

		local picture: Element
		if install then
			picture = offer(state.later)
		elseif wants then
			picture = choose(wants)
		elseif state.holding then
			local held = state.held
			picture = ui.column {
				grow = true, gap = "none", cursor = "crosshair", pointer = { draw = true },
				if held and held.file
					then ui.image { held.file, width = width, height = height, fit = "contain", overlay = { state.mark and ring(state.mark) } }
					else clip_notice { message = (held and held.error) or "Holding the picture…" },
			}
		elseif active and not trouble then
			picture = ui.video {
				id = props.id or "clip", source = media.ring or "", color = media.color or "rec709",
				width = width, height = height, filter = "linear",
				-- Said while it plays: a video nobody sees stops.
				stats = if playing then { alive = true, at = at } else nil,
			}
		else
			local file = poster and poster.file
			picture = ui.column {
				grow = true, gap = "none", msg = if ready then { toggle = true } else nil,
				if file and not trouble then ui.image { file, width = width, height = height, fit = "contain" } else clip_notice { message = trouble, icon = if trouble then "film" else nil },
				ready and ui.row {
					float = "fill", align = "center", justify = "center",
					ui.row { class = "clip-editor-start", width = 48, height = 48, align = "center", justify = "center", ui.icon "play" },
				},
			}
		end
		local rows: { any } = {
			ui.row { shrink = false, justify = "center", ui.column { class = if install or wants then "clip-editor-offer" else "clip-editor-frame", width = width, height = height, shrink = false, gap = "none", style = { clip = true }, picture } },
		}

		if state.holding then
			table.insert(rows, ui.row {
				shrink = false, align = "center", gap = "small",
				ui.input { id = "note", value = state.words, grow = true, focus = true, placeholder = if state.mark then `What should change at {clock(state.at)}?` else "Drag on the picture to circle something, then say what should change", change = { typed = true }, submit = "add" },
				ui.button { "Add note", small = true, variant = "primary", msg = "add", disabled = string.match(state.words, "%S") == nil },
				ui.button { "Cancel", small = true, variant = "ghost", msg = "watch" },
			})
		elseif not install then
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
			local saving = state.saving and (running == nil or (export ~= nil and export.state == "running"))
			local out: Element
			if saving then
				out = ui.row { shrink = false, align = "center", gap = "small", ui.text { `Saving… {percent((export and export.progress) or 0)}`, size = "small", tone = "muted" }, ui.button { "Cancel", small = true, variant = "ghost", msg = "stop" } }
			elseif export and export.state == "done" then
				out = ui.row { shrink = false, align = "center", gap = "small", ui.text { "Saved in Movies", size = "small", tone = "muted" }, ui.button { "Show", small = true, variant = "outline", msg = "show" }, ui.button { "Save again", small = true, variant = "ghost", msg = "save", disabled = not ready or busy, tooltip = if busy then "Another video is being saved" else nil } }
			else
				out = ui.button { "Save video", icon = "download", small = true, variant = "primary", msg = "save", disabled = not ready or busy, tooltip = if busy then "Another video is being saved" else nil }
			end
			local function tool(icon: string, tooltip: string, msg: any, off: boolean?, on: boolean?): Element
				return icon_button { icon = icon, tooltip = tooltip, size = "small", msg = msg, disabled = not ready or off == true, active = on }
			end
			table.insert(rows, ui.row {
				shrink = false, align = "center", gap = "small",
				icon_button { icon = if playing then "pause" else "play", tooltip = if playing then "Pause" else "Play", disabled = not ready, msg = { toggle = not playing, at = at } },
				ui.text { `{clock(at)} / {clock(length)}`, size = "small", tone = "muted" },
				ui.spacer(),
				(#state.undo > 0 or #state.redo > 0) and tool("undo-2", "Undo", "undo", #state.undo == 0),
				(#state.undo > 0 or #state.redo > 0) and tool("redo-2", "Redo", "redo", #state.redo == 0),
				tool("pencil", "Draw on this picture and say what should change", { hold = true, at = at }),
				tool("scissors", "Cut here", { split = at }),
				tracks and tool("trash-2", "Delete what is selected", "delete", #state.selected == 0),
				plain and tool("chart-gantt", if tracks then "Hide the timeline" else "Show the timeline", if tracks then "strip" else "tracks", false, tracks),
				out,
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
