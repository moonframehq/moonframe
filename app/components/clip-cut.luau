-- Pure cut-model helpers for `clip-editor`: reading props into a cut, cloning,
-- timeline operations (`apply`), undo history (`change`), file path swapping,
-- and converting a cut to a `ui.tracks` document. `clip_cut {}` returns the
-- helper table; it draws nothing unless previewed with `shows = true`.

export type Shot = { id: string, path: string, from: number, to: number?, name: string? }
export type Title = { id: string, text: string, at: number, length: number }
export type Music = { id: string, path: string, volume: number?, at: number, from: number, length: number? }
export type Cut = { shots: { Shot }, titles: { Title }, music: { Music }, off: { [string]: boolean }, locked: { [string]: boolean } }

local LEAST = 0.2
local MOST_UNDO = 30
local TITLES, VIDEO, MUSIC = "T1", "V1", "A1"

local function file_name(path: string): string
	return string.match(path, "([^/]+)%.%w+$") or path
end

local function smpte(seconds: number, fps: number): string
	local rate = if fps > 0 then fps else 30
	local total_frames = math.max(0, math.floor(seconds * rate + 1e-6))
	local rounded_fps = math.max(1, math.floor(rate + 0.5))
	local frames = total_frames % rounded_fps
	local secs = (total_frames // rounded_fps) % 60
	local mins = total_frames // (rounded_fps * 60)
	return string.format("%d:%02d:%02d", mins, secs, frames)
end

local function frame_index(seconds: number, fps: number): number
	local rate = if fps > 0 then fps else 30
	return math.max(0, math.floor(seconds * rate + 1e-6))
end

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

local function read(props: any): (Cut, string)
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

local function ends(state: any, shot: Shot): number
	return shot.to or state.lengths[shot.path] or shot.from
end

local function lasts(state: any, shot: Shot): number
	return math.max(0, ends(state, shot) - shot.from)
end

local function total(state: any, cut: Cut): number
	local sum = 0
	for _, shot in cut.shots do
		sum += lasts(state, shot)
	end
	return sum
end

local function under(state: any, at: number): (Shot?, number, number)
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

local function place(state: any, path: string, source: number, at: number): number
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

local function moved_shot(state: any, cut: Cut, index: number, start: number)
	local before = 0
	for at = 1, index - 1 do
		before += lasts(state, cut.shots[at])
	end
	local shot = table.remove(cut.shots, index) :: Shot
	local edge = if start < before then start else start + lasts(state, shot)
	local pos, sum = 1, 0
	for _, other in cut.shots do
		local long = lasts(state, other)
		if edge > sum + long / 2 then
			pos += 1
		end
		sum += long
	end
	table.insert(cut.shots, pos, shot)
end

local function apply(state: any, cut: Cut, op: any)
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

local function change(state: any, cut: Cut): boolean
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

local function swap(state: any, old: string, new: string)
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

local function document(state: any, media: any): any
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

local all = {
	LEAST = LEAST,
	TITLES = TITLES,
	VIDEO = VIDEO,
	MUSIC = MUSIC,
	apply = apply,
	change = change,
	copy = copy,
	document = document,
	ends = ends,
	file_name = file_name,
	frame_index = frame_index,
	lasts = lasts,
	place = place,
	read = read,
	smpte = smpte,
	swap = swap,
	total = total,
	under = under,
}

return component {
	title = "Clip Cut",
	category = "Data",
	icon = "scissors",
	description = "Pure cut-model helpers for `clip-editor` (shots, titles, music, timeline edits, undo history); draws nothing.",
	when = "Inside `clip-editor` only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Cut model helpers for clip-editor", tone = "muted" } else all
	end,
}
