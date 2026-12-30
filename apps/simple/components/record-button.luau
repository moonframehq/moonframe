-- Records the window, to draw it again as a film: a clip to show somebody, or
-- the whole day. A red pill with the time shows for as long as it does, from
-- what the app says (`app.recording`) and not from what was asked here, so
-- nothing is recorded without it. A build that cannot record says nothing, and
-- there is no button.

local icon_button = use "icon-button"
local progress = use "progress"

type Recording = {
	state: "off" | "recording" | "paused" | "saving",
	take: ("clip" | "day")?,
	seconds: number?,
	bytes: number?,
	percent: number?,
	film: string?,
	day: boolean?,
	problem: string?,
}

type Props = { recording: Recording }

type State = { open: boolean }

local function ask(what: string): any
	return { to = "app:record", msg = what }
end

-- `4:08`, or `1:24:08`.
local function clock(seconds: number): string
	local hours, minutes, rest = seconds // 3600, seconds // 60 % 60, seconds % 60
	if hours > 0 then
		return string.format("%d:%02d:%02d", hours, minutes, rest)
	end
	return string.format("%d:%02d", minutes, rest)
end

local function size(bytes: number): string
	if bytes < 1e6 then
		return `{math.ceil(bytes / 1000)} KB`
	end
	return string.format("%.1f MB", bytes / 1e6)
end

local function about(text: string): Element
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function heading(text: string, detail: string?): Element
	return ui.row { align = "center", ui.text { text, weight = "semibold" }, ui.spacer(), detail and ui.text { detail, size = "small", tone = "muted" } }
end

local function on(recording: Recording): { any }
	local paused, clip = recording.state == "paused", recording.take == "clip"
	return {
		heading(if paused then "Paused" elseif clip then "Recording a clip" else "Recording the day", size(recording.bytes or 0)),
		about(if clip then "Stop makes a film of it, up to the click that opened this." else "Only on this Mac. What is said in chats is left out."),
		ui.row {
			if paused
				then ui.button { "Go On", icon = "play", variant = "outline", style = { width = 127 }, msg = "resume" }
				else ui.button { "Pause", icon = "pause", variant = "outline", style = { width = 127 }, msg = "pause" },
			ui.button { "Stop", icon = "square", variant = "primary", style = { width = 127 }, msg = "stop" },
		},
		ui.button { "Stop and Keep Nothing", small = true, variant = "ghost", msg = "discard" },
	}
end

local function saving(recording: Recording): { any }
	local percent = recording.percent or 0
	return {
		heading("Saving", `{percent}%`),
		progress { value = percent / 100, width = 266, percent = false },
		about "You can go on working.",
	}
end

local function off(recording: Recording): { any }
	return {
		heading "Record this window",
		recording.problem and ui.text { recording.problem, size = "small", tone = "danger", wrap = true },
		recording.film and ui.row {
			class = "record-film",
			align = "center",
			ui.icon { name = "circle-check", size = "small", tone = "success" },
			ui.column { grow = true, gap = "none", ui.text { "Your film is ready", size = "small" }, ui.text { recording.film, size = "small", tone = "muted", truncate = true } },
			ui.button { "Show", small = true, variant = "outline", msg = "show" },
		},
		ui.button { "Record a Clip", icon = "video", variant = "primary", msg = "clip" },
		about "A short, smooth film of how you do something, at 60 pictures a second. The chats in it are kept as they show, until the film is made.",
		ui.button { "Record the Day", icon = "clapperboard", variant = "outline", msg = "day" },
		about "Your clicks, typing and scrolling, without what is said in chats. Only on this Mac.",
		recording.day and ui.button { "Make a Film of the Last Day", icon = "fast-forward", small = true, variant = "ghost", msg = "film" },
		about "Password fields are never kept.",
	}
end

-- No tooltip while the panel is open: it would cover it.
local function pill(recording: Recording, open: boolean): Element
	local time = clock(recording.seconds or 0)
	if recording.state == "saving" then
		return ui.row {
			class = "record-saving",
			height = 26,
			align = "center",
			shrink = false,
			tooltip = if open then nil else "Saving your recording",
			msg = "toggle",
			ui.icon { name = "loader-circle", size = "small", spin = true },
			ui.text { `{recording.percent or 0}%`, size = "small", weight = "semibold" },
		}
	end
	local paused = recording.state == "paused"
	return ui.row {
		class = if paused then "record-paused" else "record-pill",
		height = 26,
		align = "center",
		shrink = false,
		tooltip = if open then nil elseif paused then "Paused: nothing is recorded" else "This window is being recorded",
		msg = "toggle",
		if paused then ui.icon { name = "pause", size = "small" } else ui.row { class = "record-dot", width = 8, height = 8, shrink = false },
		ui.text { time, size = "small", weight = "semibold" },
	}
end

return component {
	title = "Record Button",
	category = "Simple",
	icon = "video",
	guarded = true,
	description = "Records the window as a clip or a day, with a red pill and the time for as long as it does.",
	when = "Simple's shell only: nobody else may ask the app to record.",
	props = {
		["recording"] = "`app.recording`: how it stands",
	},
	styles = {
		[".record-panel"] = { padding = 0, gap = 10 },
		[".record-pill"] = { gap = 7, padding = { 0, 11 }, margin = { 0, 4 }, radius = 999, background = "danger", color = "#ffffff" },
		[".record-pill:hover"] = { background = "danger/85" },
		[".record-paused"] = { gap = 6, padding = { 0, 10 }, margin = { 0, 4 }, radius = 999, background = "danger/20", color = "danger" },
		[".record-dot"] = { background = "#ffffff", radius = 999 },
		[".record-saving"] = { gap = 6, padding = { 0, 10 }, margin = { 0, 4 }, radius = 999, background = "secondary" },
		[".record-film"] = { gap = 8, padding = { 8, 10 }, radius = 8, background = "secondary" },
	},
	example = { recording = { state = "recording", take = "clip", seconds = 5048, bytes = 1700000 } },

	init = function(previous: any): State
		return { open = previous ~= nil and previous.open == true }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "toggle" then
			state.open = not state.open
			-- What comes after this click is no part of what is shown, if it
			-- ends in a pause or a stop.
			local running = props.recording.state == "recording"
			return state, if state.open and running then { ask "menu" } else nil
		elseif msg == "close" then
			state.open = false
			return state, nil
		elseif msg == "stop" or msg == "film" then
			-- Stays open: how far the film is shows here.
			return state, { ask(msg) }
		elseif msg == "clip" or msg == "day" or msg == "pause" or msg == "resume" or msg == "discard" or msg == "show" then
			state.open = false
			return state, { ask(msg) }
		end
		return nil, nil
	end,

	build = function(props: Props, state: State)
		local recording = props.recording
		local running = recording.state == "recording" or recording.state == "paused"
		local content = if running then on(recording) elseif recording.state == "saving" then saving(recording) else off(recording)
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "bottom",
			align = "end",
			gap = 6,
			width = 300,
			keys = { escape = "close" },
			content = ui.column { class = "record-panel", table.unpack(content, 1, 12) },
			if recording.state == "off"
				then icon_button { icon = "video", size = "small", tooltip = if state.open then nil else "Record this window", active = state.open, tone = if recording.problem then "danger" elseif recording.film then "accent" else nil, msg = "toggle" }
				else pill(recording, state.open),
		}
	end,
}
