-- Cabinet's rich media preview pane, mounted by the shell with
-- `ui.mount "media"`. It is told what to show with `{ view = "media", path }`
-- (the selected file's absolute path) or "close". Nothing plays or runs by
-- itself: opening reads the file's facts, and a frame is made only while the
-- pointer is over the scrub strip or a step button is pressed.

local scrub = use "media-scrub"
local peaks = use "media-peaks"
local info = use "media-info"
local python_missing = use "cabinet-python-missing"

local BUCKETS = 24

type State = {
	path: string,
	reading: any,
	at: number,
	bucket: number,
}

local function loose(list: { any }): { any }
	return list
end

local function basename(path: string): string
	return string.match(path, "([^/]+)$") or path
end

-- A link can have a different name from its target. Files in different
-- directories can also have the same name.
local function current(state: State): any
	local reading = state.reading
	if reading and (reading.requested_path or reading.path) == state.path then
		return reading
	end
	return nil
end

local function ask_frame(state: State, at: number)
	local reading = current(state)
	if not reading or reading.kind ~= "video" or not reading.duration then
		return state, {}
	end
	at = math.clamp(at, 0, 1)
	state.at = at
	local bucket = math.min(math.floor(at * BUCKETS), BUCKETS - 1)
	if bucket == state.bucket then
		return state, {}
	end
	state.bucket = bucket
	return state, loose { { to = "provider:media", msg = { scrub = { path = reading.path, at = at } } } }
end

return mod<<State>> {
	region = "main",
	subscribe = { "provider/media" },

	init = function(previous)
		-- A reading belongs to the app process: reopen it from the path.
		local state: State = { path = "", reading = nil, at = 0, bucket = -1 }
		if previous and previous.path and previous.path ~= "" then
			state.path = previous.path
			return state, loose { { to = "provider:media", msg = { open = previous.path } } }
		end
		return state
	end,

	update = function(state, msg)
		if msg == "close" then
			state.path, state.reading, state.at, state.bucket = "", nil, 0, -1
			return state, loose { { to = "provider:media", msg = "close" } }
		end
		if type(msg) ~= "table" then
			return state
		end
		if msg.topic == "provider/media" then
			state.reading = msg.value
			return state
		elseif msg.view == "media" and type(msg.path) == "string" then
			if msg.path == "" then
				state.path, state.reading = "", nil
				return state, loose { { to = "provider:media", msg = "close" } }
			elseif msg.path ~= state.path then
				state.path, state.reading, state.at, state.bucket = msg.path, nil, 0, -1
				return state, loose { { to = "provider:media", msg = { open = msg.path } } }
			end
		elseif msg.scrub and msg.phase and msg.phase ~= "leave" and type(msg.x) == "number" then
			return ask_frame(state, msg.x)
		elseif msg.step then
			local base = if state.bucket >= 0 then (state.bucket + 0.5) / BUCKETS else state.at
			return ask_frame(state, base + msg.step / BUCKETS)
		end
		return state
	end,

	view = function(state, app)
		local reading = current(state)
		-- An optional provider: without Python 3 it ends, and no reading comes.
		local run = app.providers and app.providers.media
		if state.path ~= "" and not reading and run and run.why ~= nil then
			return python_missing { feature = "Media Preview", reason = run.reason }
		end
		if state.path == "" or not reading then
			return ui.column {
				grow = true,
				justify = "center",
				align = "center",
				padding = "large",
				gap = "small",
				ui.icon { "image", size = "large", tone = "muted" },
				ui.text { if state.path == "" then "No file selected" else "Reading…", tone = "muted" },
			}
		end

		local body
		if reading.state == "idle" then
			body = ui.text { "Nothing to show", tone = "muted" }
		elseif reading.kind == "video" then
			local frame = reading.frame
			body = scrub {
				frame = frame and frame.path,
				seconds = frame and frame.at,
				at = state.at,
				duration = reading.duration,
				note = reading.note or reading.frame_error,
			}
		elseif reading.kind == "audio" then
			body = peaks { peaks = reading.peaks, note = reading.note }
		end

		return ui.column {
			grow = true,
			scroll = "y",
			padding = "normal",
			gap = "normal",
			ui.row {
				gap = "small",
				align = "center",
				ui.row { grow = true, ui.text { reading.name or basename(state.path), weight = "semibold", truncate = true } },
				ui.button { "Close", small = true, variant = "ghost", to = "shell", msg = "close-tool" },
			},
			body,
			info { reading = reading, image = app.fs and app.fs.thumbnails and app.fs.thumbnails[state.path] },
		}
	end,
}
