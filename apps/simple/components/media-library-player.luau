-- The provider is shared with clip-editor. Only a matching cut supplies the
-- ring, position, end event and controls. Keep captions below the native layer.
local icon_button = use "icon-button"
local simple_once = use "simple-once"
local catalogue: any = use "media-library-catalogue" {}

local function line(cues: { any }, at: number): string
	local low, high = 1, #cues
	while low <= high do
		local mid = (low + high) // 2
		local cue = cues[mid]
		if at < cue.from then
			high = mid - 1
		elseif at >= cue.to then
			low = mid + 1
		else
			return cue.text
		end
	end
	return ""
end

-- This instance alone reads app.media while the library has a request.
-- A stale event can neither steer another cut nor advance its queue.
local current: any = nil
local displaced: string? = nil
local opened: string? = nil
local function update(state: any, msg: any, props: any): (any, { any }?)
	local function parent(action: any): (any, { any })
		return state, { { to = "parent", msg = action } }
	end
	if msg == "expand" and (props.expanded or current) then
		return parent("expand")
	end
	if msg == "close" or msg == "next" then
		return parent({ token = props.token, action = msg, active = current ~= nil, at = current and current.at })
	end
	if type(msg) == "table" and (msg.link or msg.retry) and msg.token == props.token then
		return parent(if msg.link then { link = props.key } else { retry = props.key })
	end
	if not current or current.token ~= props.token then
		return nil, nil
	end
	if msg == "subtitle" then
		state.subtitle = (state.subtitle + 1) % (#props.subtitles + 1)
		return state, nil
	elseif type(msg) ~= "table" or msg.token ~= current.token then
		return nil, nil
	end
	local action = { token = props.token, at = current.at } :: any
	if msg.opened then
		opened = props.token
		return parent({ token = props.token, action = "opened" })
	elseif msg.done and current.done then
		action.action = "done"
	elseif msg.pulse and current.playing then
		action.action = "watching"
	elseif msg.toggle then
		action.action = if current.playing then "pause" else "play"
	elseif msg.seek and type(msg.value) == "number" then
		action.action, action.at = "seek", math.clamp(msg.value, 0, current.duration)
	elseif msg.volume and type(msg.value) == "number" then
		action.action, action.volume = "volume", math.clamp(msg.value / 100, 0, 1)
	else
		return nil, nil
	end
	return parent(action)
end

local function bar(value: number, limit: number, change: any, width: number?): Element
	return ui.row {
		height = 18, width = width, grow = not width, align = "center", cursor = "pointer",
		pointer = change, range = { min = 0, max = limit, value = value, step = if width then 1 else 0.1 },
		ui.row {
			grow = true, height = 5, style = { background = "muted-foreground/25", radius = 4 },
			ui.row { area = { top = 0, left = 0, height = 1, width = math.clamp(value / limit, 0, 1) },
				style = { background = "accent", radius = 4 } },
		},
	}
end

local function player(p: any, state: any, media: any): Element
	local id = p.token
	local active = media ~= nil and media.clip == id and media.open == true and not media.error
	-- Opening is published before the first frame allocates its ring.
	local surface = active and type(media.ring) == "string" and media.ring ~= ""
	local playing = active and media.playing == true
	local at = if active then media.playhead or 0 else 0
	local duration = if active then media.duration or 0 else 0
	local done = active and not playing and duration > 0 and at >= duration
	if current and current.token == id and media and media.clip and media.clip ~= id then
		displaced = id
	end
	current = if active then { token = id, at = at, playing = playing, duration = duration, done = done } else nil
	local message
	if p.ask then
		message = "Choose the local file to allow playback."
	elseif p.refused then
		message = "Playback was refused."
	elseif displaced == id then
		message = "Another window took the player."
	elseif not media then
		message = "Media playback is unavailable in this build."
	elseif media.state == "missing" then
		message = "Install FFmpeg 7 to use the media player."
	elseif media.state == "building" then
		message = "Preparing the media player…"
	elseif media.state == "failed" then
		message = "The media player could not start."
	elseif media.clip == id and media.error then
		message = "Could not play this file. Check its format or choose another copy."
	elseif not active then
		message = if media.clip then "Waiting for the shared player" else "Opening…"
	end

	local video = p.kind ~= "track"
	local expanded = video and p.expanded
	local track = p.subtitles[state.subtitle]
	local volume = if active then math.floor((media.volume or 1) * 100 + 0.5) else 0
	local width = math.max(180, (p.width or 560) - 28)
	local height = math.max(90, math.floor(math.min(width * 9 / 16, (p.height or 490) - 190)))
	local function tool(icon: string, tooltip: string, msg: any, off: boolean?): Element
		return icon_button { icon = icon, size = "small", tooltip = tooltip, msg = msg, disabled = off }
	end
	local function screen(w: number, h: number): Element
		return ui.video {
			id = "library-screen", source = media.ring, color = "rec709", filter = "linear", width = w, height = h,
			stats = if playing then { token = id, pulse = true } else nil,
		}
	end
	return ui.column {
		grow = expanded, shrink = false, border = "top", style = { padding = { 10, 14 }, gap = 6, background = "card" },
		expanded and surface and ui.column {
			grow = true, align = "center", justify = "center", style = { background = "#000000", clip = true, radius = 8 },
			screen(width, height),
		},
		active and track and ui.row {
			shrink = false, justify = "center", height = 44, align = "center",
			ui.text { line(track.cues, at), weight = "medium", lines = 2, wrap = true },
		},
		ui.row {
			align = "center", gap = "small", shrink = false,
			-- The visible surface reports once a second while playing. Audio
			-- has a black frame, so keep just a small marker beside its title.
			surface and not expanded and (video or playing) and screen(if video then 66 else 3, 38),
			not video and p.artwork and ui.image { p.artwork, width = 38, height = 38, fit = "cover", style = { radius = 5 } },
			ui.column { grow = true, gap = "none",
				ui.text { p.title, weight = "semibold", truncate = true },
				ui.text { message or p.byline, size = "small", tone = if message then "warning" else "muted", wrap = message ~= nil, truncate = not message },
			},
			(p.ask or (media and media.clip == id and media.error)) and ui.button {
				"Choose file…", small = true, msg = { link = true, token = id },
			},
			not active and not p.ask and (displaced == id or (media and media.state ~= "building")) and ui.button {
				"Retry", small = true, msg = { retry = true, token = id },
			},
			active and tool(if playing then "pause" else "play", if playing then "Pause" else "Continue", { token = id, toggle = true }),
			tool("skip-forward", "Next", "next", not p.hasNext),
			video and (expanded or active) and tool(if expanded then "minimize-2" else "maximize-2", if expanded then "Browse" else "Watch", "expand"),
			tool("x", "Close player", "close"),
		},
		active and ui.row {
			shrink = false, align = "center", gap = "small", wrap = true,
			ui.text { `{catalogue.clock(at)} / {catalogue.clock(duration)}`, size = "small", tone = "muted" },
			bar(at, math.max(0.1, duration), { token = id, seek = true }),
			ui.icon { name = "volume-2", size = "small", tone = "muted", tooltip = `System output · {volume}%` },
			bar(volume, 100, { token = id, volume = true }, 72),
			width >= 470 and ui.text { "System output", tone = "muted", size = "small" },
		},
		active and #p.subtitles > 0 and ui.row {
			shrink = false, align = "center", gap = "small",
			ui.button { if track then `Subtitles · {track.label}` else "Subtitles · Off", small = true,
				icon = "captions", variant = "ghost", msg = "subtitle" },
		},
		surface and video and opened ~= id and not done and simple_once { id = `open-{id}`, msg = { token = id, opened = true } },
		done and simple_once { id = `end-{id}`, msg = { token = id, done = true } },
	}
end

return component {
	title = "Media Library Player", category = "Simple", icon = "play", guarded = "alone",
	description = "Video, timed text and local playback controls.",
	when = "Internal to media-library.", props = {}, example = { id = "example", preview = true },
	init = function() return { subtitle = 0 } end,
	update = update,
	build = function(props: any, state: any, app: any)
		if props.preview then
			return ui.text "System output"
		end
		local listening = not props.ask and not props.refused and displaced ~= props.token
		return player(props, state, if listening and app then app.media else nil)
	end,
}
