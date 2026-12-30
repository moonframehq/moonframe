-- Mount directly in a generated window. Only this instance can start a
-- one-file cut. The native relay checks every path, including on resume.
local browser = use "media-library-browser"
local catalogue: any = use "media-library-catalogue" {}
local player = use "media-library-player"

type Props = { id: string, title: string?, items: { any }? }
type File = { id: string, path: string }
type State = {
	files: { File }, serial: number, favorites: { [string]: boolean },
	positions: { [string]: number }, queue: { string }, current: string?,
	selected: string?, group: string?, tab: string, query: string, page: number, scroll: number,
	expanded: boolean, width: number?, height: number?, narrow: boolean?,
}

-- Each instance has its own environment. Don't serialize the catalogue,
-- permission replies, playback identity or a caller's paths in library state.
local model: any
local result: any
local links: { [string]: string } = {}
local queuedPaths: { [string]: string } = {}
local picking: string? = nil
local session: any = nil
local notice: string? = nil

local function send(message: any): { any }
	return { { to = "provider:media", msg = message } }
end

local function position(state: State, id: string, seconds: number)
	local at = if seconds > 0 then seconds else nil
	if state.positions[id] == at then
		return
	end
	state.positions = table.clone(state.positions)
	state.positions[id] = at
end

local function remove(state: State, id: string)
	local index = table.find(state.queue, id)
	if not index then
		return
	end
	local queue = table.clone(state.queue)
	table.remove(queue, index)
	state.queue, queuedPaths[id] = queue, nil
end

local function enqueue(state: State, items: { any }, first: boolean)
	local queue: { string } = {}
	local chosen, added = {}, {}
	for _, item in items do
		if not item.path then
			continue
		end
		chosen[item.id] = true
		table.insert(added, item.id)
		queuedPaths[item.id] = item.path
	end
	if #added == 0 then
		notice = "Choose a local file before queuing."
		return
	end
	if first then
		table.insert(queue, added[1])
	end
	for _, id in state.queue do
		if not chosen[id] then
			table.insert(queue, id)
		end
	end
	if not first then
		table.move(added, 1, #added, #queue + 1, queue)
	end
	state.queue = queue
end

local function start(state: State, item: any, restart: boolean?): { any }?
	if not item or not item.path then
		return nil
	end
	if restart then
		position(state, item.id, 0)
	end
	-- On reopening the window, pin the restored queue at the first explicit
	-- play. Replacing metadata must never redirect automatic playback.
	for _, key in state.queue do
		local row = model.byId[key]
		queuedPaths[key] = queuedPaths[key] or (row and row.path) or ""
	end
	remove(state, item.id)
	local token = string.format("library-%08x-%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
	local at = state.positions[item.id] or 0
	session = { item = item, token = token }
	state.current, state.expanded = item.id, false
	return send({ cut = { id = token, at = at, play = true, shots = { { path = item.path, from = 0 } } } })
end

local function advance(state: State): { any }?
	for _, id in state.queue do
		local item = model.byId[id]
		if item and item.path and (not queuedPaths[id] or queuedPaths[id] == item.path) then
			return start(state, item)
		end
	end
	if #state.queue > 0 then
		notice = "Queued files changed. Choose the titles again to play them."
	end
	return nil
end

local function transport(state: State, msg: any): { any }?
	if not session or msg.token ~= session.token then
		return nil
	end
	local action = msg.action
	if msg.at and action ~= "volume" then
		position(state, session.item.id, if action == "done" then 0 else msg.at)
	end
	if action == "done" or action == "close" then
		session, state.current, state.expanded = nil, nil, false
		if action == "done" then
			return advance(state)
		end
		return if msg.active then send("close") else nil
	elseif action == "opened" then
		state.expanded = true
	elseif action == "next" then
		return advance(state)
	elseif action == "watching" or action == "pause" or action == "play" then
		return send(action)
	elseif action == "seek" then
		return send({ seek = msg.at })
	elseif action == "volume" then
		return send({ volume = msg.volume })
	end
	return nil
end

local function pick(id: string): { any }
	picking = id
	return { { to = "app:pick", msg = {
		kind = "open", multiple = id == "", prompt = if id == "" then "Add" else "Use local file",
		types = catalogue.extensions, reply = { picked = true },
	} } }
end

local function picked(state: State, paths: { string }?)
	local target = picking
	picking = nil
	if not target or not paths then
		return
	end
	local files = table.clone(state.files)
	local known = table.clone(model.byPath)
	for _, path in paths do
		if not catalogue.kindOf(path) then
			continue
		end
		if target ~= "" then
			if not model.byId[target] then
				return
			end
			if string.sub(target, 1, 1) == "+" then
				for i, file in files do
					if file.id == target then
						files[i] = { id = target, path = path }
					end
				end
			else
				links = table.clone(links)
				links[target] = path
			end
			if session and session.item.id == target then
				session, state.current, state.expanded = nil, nil, false
			end
			state.selected = target
			break
		end
		if known[path] then
			state.selected = known[path].id
			continue
		end
		state.serial += 1
		local file = { id = `+{state.serial}`, path = path }
		known[path] = file
		table.insert(files, file)
		state.selected = file.id
	end
	state.files, state.tab, state.group, state.query, state.page = files, "All", nil, "", 1
	state.scroll += 1
end

local function init(previous: State?, _props: Props): State
	local kept: any = previous or {}
	return {
		files = kept.files or {}, serial = kept.serial or 0, positions = kept.positions or {},
		favorites = kept.favorites or {}, queue = kept.queue or {}, selected = kept.current or kept.selected,
		tab = kept.tab or "All", query = "", page = 1, scroll = 0, expanded = false,
	}
end

local function update(state: State, msg: any, _props: Props): (State?, { any }?)
	if type(msg) == "table" and msg.measured then
		if state.width == msg.width and state.height == msg.height then
			return nil, nil
		end
		state.width, state.height, state.narrow = msg.width, msg.height, msg.width < 520
		return state, nil
	end
	if type(msg) == "table" and msg.token then
		return state, transport(state, msg)
	end
	notice = nil
	if msg == "import" then
		return nil, pick("")
	elseif msg == "next" then
		return state, advance(state)
	elseif msg == "clear" then
		state.queue, queuedPaths = {}, {}
	elseif msg == "expand" then
		state.expanded = not state.expanded
	elseif msg == "queue_group" and result.name then
		enqueue(state, result.rows, false)
	elseif msg == "back" or msg == "reset" or msg == "deselect" then
		state.selected = nil
		if msg ~= "deselect" then
			state.group, state.query, state.page = nil, "", 1
		end
		state.scroll += 1
	elseif type(msg) ~= "table" then
		return nil, nil
	elseif msg.picked then
		picked(state, msg.paths)
	elseif msg.link and model.byId[msg.link] then
		return nil, pick(msg.link)
	elseif msg.media and session then
		if msg.media.ask and table.find(msg.media.ask, session.item.path) then
			session.ask = true
		elseif msg.media.error then
			session.refused = true
		end
	elseif msg.play or msg.restart or msg.retry then
		local item = model.byId[msg.play or msg.restart or msg.retry]
		local sends = start(state, item, msg.restart ~= nil)
		if msg.retry and sends then
			table.insert(sends, 1, { to = "provider:media", msg = "again" })
		end
		return state, sends
	elseif msg.enqueue or msg.first then
		enqueue(state, { model.byId[msg.enqueue or msg.first] }, msg.first ~= nil)
	elseif msg.remove then
		remove(state, msg.remove)
	elseif msg.up or msg.down then
		local from = table.find(state.queue, msg.up or msg.down)
		if from then
			local to = from + (if msg.up then -1 else 1)
			if state.queue[to] then
				local queue = table.clone(state.queue)
				queue[from], queue[to] = queue[to], queue[from]
				state.queue = queue
				state.page = math.ceil(to / catalogue.pageSize)
			end
		end
	elseif msg.forget and msg.forget ~= state.current then
		for i, file in state.files do
			if file.id == msg.forget then
				state.files = table.clone(state.files)
				table.remove(state.files, i)
				remove(state, file.id)
				position(state, file.id, 0)
				state.favorites[file.id], state.selected = nil, nil
				break
			end
		end
	elseif msg.favorite and model.byId[msg.favorite] then
		state.favorites = table.clone(state.favorites)
		state.favorites[msg.favorite] = if state.favorites[msg.favorite] then nil else true
	elseif msg.tab or msg.search or msg.group or msg.select or msg.page then
		if msg.tab then
			state.tab, state.query = msg.tab, ""
		elseif msg.search then
			state.query = msg.value or ""
		end
		if not msg.page and not msg.select then
			state.group = msg.group
		end
		state.selected, state.page = msg.select, msg.page or (if msg.select then state.page else 1)
		state.scroll += 1
	end
	return state, nil
end

local function build(props: Props, state: State): Element
	model = ui.memo("catalogue", { props, state.files, links }, function()
		return catalogue.index(props.items, state.files, links)
	end)
	local deck
	local expanded = state.expanded
	if session then
		local item = session.item
		deck = player {
			id = "deck", token = session.token, key = item.id, title = item.title, byline = item.byline, artwork = item.artwork,
			subtitles = item.subtitles, kind = item.kind, expanded = expanded, hasNext = #state.queue > 0,
			width = state.width, height = state.height, ask = session.ask, refused = session.refused,
		}
	end
	local body
	if not expanded then
		result = ui.memo("results", {
			model, state.tab, state.query, state.group or "", state.queue, state.favorites,
			if state.tab == "Resume" then state.positions else false,
		}, function() return catalogue.browse(model, state) end)
		body = ui.memo("browser", {
			result, state.selected or "", state.current or "", state.page, state.scroll, state.narrow == true, state.positions,
		}, function()
			return browser { title = props.title, model = model, result = result, state = state }
		end)
	end
	return ui.column {
		grow = true, gap = "none",
		body,
		notice and ui.text { notice, tone = "warning", wrap = true },
		deck,
		ui.column { float = "fill", scroll = "y", scrollbar = false, measure = { measured = true } },
	}
end

return component {
	title = "Media Library", category = "Simple", icon = "library", guarded = "alone",
	description = "A local music and video library with albums, artists, films, seasons, favorites and a playback queue.",
	when = "Mount directly in a Simple chat window or saved window. Use Add files or supply a catalogue. Playback needs Simple's native media provider.",
	props = {
		["id"] = "stable instance name for this library",
		["title"] = "heading, default Library",
		["items"] = "rows with unique short id, title, kind (track, film or episode), optional local path, artist, album, track, show, season, episode, artwork, description, genre, year, duration in seconds, source and subtitles. remote = true ignores path. See apps/simple/media.md.",
	},
	example = { id = "collection", items = {
		{ id = "dawn", kind = "track", title = "Dawn", album = "Tide", artist = "Glass House" },
		{ id = "rain", kind = "film", title = "After the Rain", year = 2026 },
	} },
	usage = [[local library = use "media-library"
return mod { view = function()
	return library { id = "home", title = "Listening room", items = {
		{ id = "take1", kind = "track", title = "First take", artist = "Session", album = "Studio", track = 1 },
	} }
end }]],
	init = init, update = update,
	build = function(props: Props, state: State)
		return build(props, state)
	end,
}
