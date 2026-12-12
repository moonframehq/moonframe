-- The video fills the stage. The panel's mask and the floating stack share
-- their dimensions, so revealing controls never changes the picture's fit.
local controls = use "playback-controls"
local track_panel = use "track-panel"

local SUBS = { "srt", "ass", "ssa", "vtt" }
local TYPES = { "mkv", "mp4", "m4v", "mov", "avi", "ts", "m2ts", "webm", "mpg", "mpeg", "flv", "wmv", "ogv" }

type State = {
	scrubbing: number?,
	preview: number?,
	file: string?,
	queued: boolean?,
	nowPlaying: (boolean | { [string]: any })?,
	stats: { [string]: any },
	tracks: boolean,
	idle: number,
	over: boolean,
	mini: boolean,
}

local function command(msg: any)
	return { { to = "provider:engine", msg = msg } }
end

local function session(state: State, engine: any): boolean | { [string]: any }
	local active = not engine.prepared and (engine.state == "playing" or engine.state == "paused")
	local file = if active then engine.file else nil
	if file ~= state.file then
		state.scrubbing, state.preview = nil, nil
		state.file = file
	end
	state.queued = engine.next ~= nil
	if not file then
		return false
	end
	local chapters = #((engine.media or {}).chapters or {}) > 0
	local title = string.match(string.gsub(file, "%?.*$", ""), "([^/]+)$") or "Matinee"
	return {
		title = title, duration = engine.duration or 0, position = engine.position or 0,
		rate = if engine.state == "playing" then (engine.preferences or {}).speed or 1 else 0,
		next = engine.next ~= nil or chapters, previous = chapters,
	}
end

local function scrub(state: State, msg: any): (State, { Send }?)
	if msg.phase == "leave" and state.scrubbing ~= nil then
		return state, nil
	end
	if msg.phase == "up" or msg.phase == "leave" then
		state.scrubbing, state.preview = nil, nil
		local sends = command({ preview = false })
		if msg.phase == "up" then
			table.insert(sends, { to = "provider:engine", msg = { seek = msg.value } })
		end
		return state, sends
	end
	local at = msg.value or math.clamp(msg.x, 0, 1) * msg.duration
	if msg.phase ~= "hover" then
		state.scrubbing = at
	end
	-- Follow the pointer at full resolution. Only decode on a new second.
	local previous = state.preview
	local position = math.min(at, math.max(0, msg.duration - 0.05))
	state.preview = position
	if not previous or math.floor(previous) ~= math.floor(position) then
		return state, command({ preview = math.floor(position) })
	end
	return state, nil
end

return mod<<State>> {
	region = "player",
	subscribe = { "provider/engine" },
	keys = {
		up = { nudge = 0.1 },
		down = { nudge = -0.1 },
		["ctrl-secondary-f"] = "fullscreen",
		["secondary-shift-m"] = "mute",
		["secondary-shift-t"] = "tracks",
		left = { skip = -10 },
		right = { skip = 10 },
		["shift-left"] = { skip = -60 },
		["shift-right"] = { skip = 60 },
		["secondary-left"] = "previous-chapter",
		["secondary-right"] = "next-chapter",
		["secondary-o"] = "open",
		["secondary-["] = "back",
	} :: { [string]: any },

	init = function(previous, _, restored)
		local state: State = { stats = {}, tracks = false, idle = 0, over = false, mini = false }
		-- A reload keeps the live window and engine. A launch restores only data.
		if previous and not restored then
			state.mini = previous.mini == true
			state.file, state.queued = previous.file, previous.queued
			state.nowPlaying = previous.nowPlaying
			-- A paused engine may not publish again until a media key is pressed.
			if state.nowPlaying then
				return state, { { to = "app:now-playing", msg = state.nowPlaying } }
			end
		end
		return state
	end,

	update = function(state, msg)
		if typeof(msg) == "table" and msg.topic == "provider/engine" then
			state.nowPlaying = session(state, msg.value or {})
			return state, { { to = "app:now-playing", msg = state.nowPlaying } }
		elseif typeof(msg) == "table" and msg.media then
			if not state.file then
				return state
			end
			if msg.media == "seek" then
				return state, command({ seek = msg.position })
			elseif msg.media == "forward" or msg.media == "backward" then
				return state, command({ skip = if msg.media == "forward" then 10 else -10 })
			elseif msg.media == "previous" or (msg.media == "next" and not state.queued) then
				return state, command(msg.media .. "-chapter")
			end
			return state, command(msg.media)
		elseif typeof(msg) == "table" and msg.stats then
			state.stats = msg
			state.idle = math.min(3, state.idle + 1)
			return state
		end
		state.idle = 0
		if msg == "open" or msg == "import" then
			local subs = msg == "import"
			return state, { {
				to = "app:pick",
				msg = {
					kind = "open",
					prompt = if subs then "Add subtitles" else "Play",
					multiple = not subs,
					types = if subs then SUBS else TYPES,
					reply = { picked = if subs then "subtitles" else "video" },
				},
			} }
		elseif msg == "mini" then
			state.preview, state.scrubbing = nil, nil
			if state.mini then
				return state, { { to = "app:window", msg = { close = "mini" } } }
			end
			state.mini = true
			return state, { { to = "app:window", msg = { open = "mini", on_top = true, closed = "returned" } } }
		elseif msg == "returned" then
			state.mini = false
			return state
		elseif msg == "leaving" then
			state.preview, state.file, state.nowPlaying = nil, nil, nil
			state.tracks, state.over, state.scrubbing = false, false, nil
			local sends: { Send } = { { to = "app:now-playing", msg = false } }
			if state.mini then
				state.mini = false
				table.insert(sends, { to = "app:window", msg = { close = "mini" } })
			end
			return state, sends
		elseif msg == "fullscreen" then
			return state, { { to = "app:command", msg = "toggle-fullscreen" } }
		elseif msg == "tracks" then
			state.tracks = not state.tracks
			state.over = false
			return state
		elseif msg == "back" then
			state.tracks, state.over, state.scrubbing = false, false, nil
			return state, { { to = "shell", msg = "back" } }
		elseif typeof(msg) == "string" then
			return state, command(msg)
		elseif typeof(msg) ~= "table" then
			return
		end
		if msg.swipe then
			if msg.direction == "back" or msg.direction == "forward" then
				return state, command({ skip = if msg.direction == "back" then -10 else 10 })
			end
		elseif msg.picked then
			local path = msg.paths and msg.paths[1]
			local extension = path and string.lower(string.match(path, "%.([^./]+)$") or "")
			if path and (msg.picked == "subtitles" or table.find(SUBS, extension)) then
				return state, command({ external = path })
			elseif path then
				return state, {
					{ to = "provider:engine", msg = { open = path, paths = msg.paths } },
					{ to = "shell", msg = { screen = "player" } },
				}
			end
		elseif msg.scrub then
			return scrub(state, msg)
		elseif msg.volume then
			return state, command({ volume = (msg.value or 0) / 100 })
		elseif msg.panel then
			state.over = msg.phase ~= "leave"
		elseif msg.stage then
			if msg.phase == "hover" then
				state.over = false
			elseif msg.phase == "up" and (msg.clicks or 1) == 1 then
				return state, command("toggle")
			end
		else
			return state, command(msg)
		end
		return state
	end,

	view = function(state, app)
		local engine: any = (app :: any).engine or {}
		local media: any = engine.media or {}
		local video: any = media.video or {}
		local window: any = app.window
		if state.mini then
			return ui.column {
				grow = true, align = "center", justify = "center",
				ui.icon { name = "picture-in-picture-2" },
				ui.text { "Playing in the floating window", tone = "muted" },
				ui.button { "Return to player", msg = "mini" },
				ui.button { "Back to library", msg = "back", variant = "ghost" },
			}
		end
		local width = (window.width or 1280) - (if state.tracks then 300 else 0)
		local inset = math.max(12, math.floor((width - 850) / 2))
		local bubble = nil
		local at = state.preview
		local second = if at then math.floor(at) else nil
		local duration = engine.duration or 0
		local timeline = math.max(width - 2 * inset - 174, 40)
		if at and duration > 0 then
			local center = (width - 2 * inset - timeline) / 2 + timeline * at / duration
			bubble = {
				left = inset + math.clamp(math.floor(center - 100), 0, math.max(0, width - 2 * inset - 200)),
				width = 200, height = 138, gap = 8,
			}
		end
		local panel = {
			preview = bubble,
			inset = inset, bottom = 20, height = 118, radius = 16,
			visible = bubble ~= nil or state.idle < 3 or state.over or state.tracks or state.scrubbing ~= nil
				or engine.state ~= "playing" or engine.segment ~= nil,
		}
		return ui.row {
			grow = true,
			gap = "none",
			ui.column {
				class = "stage",
				grow = true,
				gap = "none",
				ui.column {
					grow = true,
					pointer = { stage = true },
					drop = { picked = "video" },
					swipe = { swipe = true },
					hover = true,
					ui.video {
						source = "matinee",
						color = video.color or "rec709",
						extended = video.hdr or false,
						filter = "linear",
						stats = { stats = true },
						panel = panel,
					},
				},
				controls {
					panel = panel, width = width - 2 * inset, timeline = timeline, engine = engine, scrubbing = state.scrubbing,
					fullscreen = window.fullscreen, tracks = state.tracks, stats = state.stats,
				},
				bubble and second and ui.column {
					float = { left = bubble.left, bottom = panel.bottom + panel.height + bubble.gap },
					width = bubble.width, height = bubble.height, align = "center",
					style = { radius = panel.radius, background = "card", padding = 4, gap = 3, clip = true },
					ui.row {
						width = 192, height = 108, align = "center", justify = "center",
						style = { background = "#000000", radius = 12, clip = true },
						if engine.preview and engine.preview.at == second then ui.image {
							src = engine.preview.path :: string, width = 192, height = 108, fit = "contain",
						} else ui.icon { name = "film", tone = "muted" },
					},
					ui.text { string.format("%02d:%02d:%02d", second // 3600, second // 60 % 60, second % 60), size = "small", weight = "semibold" },
				},
				-- A click with the transport hidden belongs to the picture.
				not panel.visible and ui.row { float = "fill", pointer = { stage = true }, hover = true, drop = { picked = "video" }, swipe = { swipe = true } },
			},
			state.tracks and track_panel {
				tracks = media.tracks, chosen = media.chosen, close = "tracks", media = media,
				preferences = engine.preferences, position = engine.position,
			},
		}
	end,
}
