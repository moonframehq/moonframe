-- One index per snapshot. Only these fields reach the views. A catalogue
-- entry is a description, never a command, provider name or network request.
local audio = {
	aac = true, aif = true, aiff = true, caf = true, flac = true, m4a = true,
	mp3 = true, oga = true, ogg = true, opus = true, wav = true,
}
local video = {
	avi = true, m4v = true, mkv = true, mov = true, mp4 = true, mpeg = true,
	mpg = true, mxf = true, ts = true, webm = true,
}
local extensions: { string } = {}
for _, formats in { audio, video } do
	for ext in formats do
		table.insert(extensions, ext)
	end
end
table.sort(extensions)

local function text(value: any): string?
	return if type(value) == "string" and string.find(value, "%S") then value else nil
end

local function suffix(value: any): string?
	local path = text(value)
	if not path or string.sub(path, 1, 1) ~= "/" or string.find(path, "[%c?#]") or string.find(path, "//", 1, true)
		or string.find(path, "/../", 1, true) or string.find(path, "/./", 1, true) then
		return nil
	end
	return string.match(string.lower(path), "%.([a-z0-9]+)$")
end

local function kindOf(path: any): string?
	local ext = suffix(path)
	if not ext then
		return nil
	end
	return if audio[ext] then "track" elseif video[ext] then "film" else nil
end

local function art(value: any): string?
	local ext = suffix(value)
	return if ext and table.find({ "png", "jpg", "jpeg", "webp", "avif" }, ext) then value else nil
end

local function clock(seconds: number): string
	local n = math.floor(seconds)
	if n >= 3600 then
		return string.format("%d:%02d:%02d", n // 3600, n // 60 % 60, n % 60)
	end
	return string.format("%d:%02d", n // 60, n % 60)
end

local function number(value: any): number?
	return if type(value) == "number" and value >= 0 and value < 1e8 then value else nil
end

local function subtitles(raw: any): { any }
	local tracks = {}
	if type(raw) ~= "table" then
		return tracks
	end
	for _, track in raw do
		if type(track) ~= "table" or not text(track.label) or type(track.cues) ~= "table" then
			continue
		end
		local cues = {}
		local endAt = 0
		for _, cue in track.cues do
			if type(cue) == "table" and number(cue.from) and number(cue.to) and cue.from >= endAt
				and cue.to > cue.from and text(cue.text) then
				table.insert(cues, { from = cue.from, to = cue.to, text = cue.text })
				endAt = cue.to
			end
		end
		if #cues > 0 then
			table.insert(tracks, { label = track.label, cues = cues })
		end
	end
	return tracks
end

local function filename(path: string): string
	return string.match(path, "([^/]+)%.[^.]+$") or "Untitled"
end

local function entry(row: any, id: string, linked: string?): any
	local path = linked or (row.remote ~= true and kindOf(row.path) and row.path)
	local kind = row.kind or kindOf(path)
	if kind ~= "track" and kind ~= "film" and kind ~= "episode" then
		return nil
	end
	local title = text(row.title) or (path and filename(path))
	if not title then
		return nil
	end
	local artist = text(row.artist)
	local album = text(row.album)
	local show = text(row.show)
	local season = number(row.season) or 1
	local episode = number(row.episode)
	local genre = text(row.genre)
	local year = number(row.year)
	local byline = genre or "Film"
	if kind == "track" then
		artist = artist or "Unknown artist"
		album = album or "Singles"
		byline = `{artist}  ·  {album}`
	elseif kind == "episode" then
		show = show or "Series"
		byline = `{show}  ·  S{season}` .. (if episode then ` E{episode}` else "")
	elseif year then
		byline ..= `  ·  {year}`
	end
	local detail = text(row.description)
	return {
		id = id, title = title, kind = kind, path = path or nil, artwork = art(row.artwork),
		byline = byline, artist = artist, album = album, show = show, season = season,
		order = if kind == "episode" then episode else number(row.track),
		description = detail, genre = genre, year = year, duration = number(row.duration),
		source = text(row.source), subtitles = subtitles(row.subtitles),
		search = string.lower(table.concat({ title, byline, genre or "", detail or "", text(row.source) or "", tostring(year or "") }, " ")),
	}
end

-- Give files picked without a catalogue useful groups when the name
-- identifies them. Never enumerate a folder or inspect its neighbours.
local function imported(file: any): any
	local path = file.path
	local title = filename(path)
	local row: any = { path = path }
	if kindOf(path) == "track" then
		local artist, album, n, song = string.match(title, "^(.+) %- (.+) %- (%d+) %- (.+)$")
		if artist then
			row.artist, row.album, row.track, row.title = artist, album, tonumber(n), song
		else
			row.artist, row.title = string.match(title, "^(.+) %- (.+)$")
		end
	else
		local show, season, episode, name = string.match(title, "^(.+) %- [Ss](%d+)[Ee](%d+) %- (.+)$")
		if show then
			row.kind, row.title, row.show = "episode", name, show
			row.season, row.episode = tonumber(season), tonumber(episode)
		end
	end
	return entry(row, file.id, nil)
end

local function index(items: { any }?, files: { any }, links: { [string]: string }): any
	local list, byId, byPath = {}, {}, {}
	local function add(item: any)
		if not item then
			return
		end
		item.index = #list + 1
		byId[item.id] = item
		if item.path then
			byPath[item.path] = item
		end
		table.insert(list, item)
	end
	for _, row in items or {} do
		if type(row) ~= "table" then
			continue
		end
		local id = text(row.id)
		if id and #id <= 96 and string.match(id, "^[%w_%-%.]+$") and not byId[id] then
			add(entry(row, id, links[id]))
		end
	end
	for _, file in files do
		if kindOf(file.path) then
			add(imported(file))
		end
	end
	return { list = list, byId = byId, byPath = byPath }
end

local function groupName(tab: string, item: any): (string?, string?)
	if tab == "Albums" and item.kind == "track" then
		return item.album, item.artist
	elseif tab == "Artists" and item.kind == "track" then
		return item.artist, nil
	elseif tab == "Seasons" and item.kind == "episode" then
		return item.show, `Season {item.season}`
	end
	return nil, nil
end

local function ordered(a: any, b: any): boolean
	if a.kind == "track" and a.album ~= b.album then
		return (a.album or "") < (b.album or "")
	end
	if a.order == b.order then
		return a.index < b.index
	end
	return (a.order or math.huge) < (b.order or math.huge)
end

local function browse(model: any, state: any): any
	local tab = state.tab
	if tab == "Queue" then
		local queued = {}
		for _, key in state.queue do
			table.insert(queued, model.byId[key] or { id = key, title = "Unavailable", byline = "Removed from catalogue" })
		end
		return { rows = queued }
	end
	local needle = string.lower(state.query)
	local groups: { [string]: any } = {}
	local rows: { any } = {}
	local grouped = tab == "Albums" or tab == "Artists" or tab == "Seasons"
	local selected = model.byId[state.group]
	local name, sub
	if selected then
		name, sub = groupName(tab, selected)
	end
	for _, item in model.list do
		if needle ~= "" and not string.find(item.search, needle, 1, true) then
			continue
		end
		if not grouped then
			if tab == "All" or (tab == "Films" and item.kind == "film")
				or (tab == "Favorites" and state.favorites[item.id]) or (tab == "Resume" and state.positions[item.id]) then
				table.insert(rows, item)
			end
			continue
		end
		local title, by = groupName(tab, item)
		if not title then
			continue
		end
		if name then
			if title == name and sub == by then
				table.insert(rows, item)
			end
			continue
		end
		local key = `{#title}:{title}{by or ""}`
		local group = groups[key]
		if not group then
			group = { id = item.id, title = title, byline = by, count = 0, kind = item.kind }
			groups[key] = group
			table.insert(rows, group)
		end
		group.count += 1
		group.artwork = group.artwork or item.artwork
	end
	if name then
		table.sort(rows, ordered)
	end
	return { rows = rows, covers = grouped and not name, name = name, sub = sub }
end

local api = { pageSize = 12, index = index, browse = browse, clock = clock, extensions = extensions, kindOf = kindOf }
return component {
	title = "Media Library Catalogue", category = "Simple", icon = "library",
	description = "Local media formats, grouping and search for the library.",
	when = "Internal to media-library.", props = {}, example = { preview = true },
	build = function(props: any): any
		return if props.preview then ui.text "Media catalogue" else api
	end,
}
