-- Transport, editorial review controls, and beat/marker strip for `clip-editor`.
-- Standard mode draws the compact transport + save row; `review = true` adds
-- frame stepping, SMPTE timecode, fps/frame readout, speed picker, loop, mute,
-- Comment, and Compare toggles; `markers` adds a beat selector with In/Out loop.

local icon_button = use "icon-button"

export type Marker = { id: string, label: string, from: number, to: number? }

type Props = {
	at: number,
	length: number,
	fps: number,
	frame: number,
	ready: boolean,
	active: boolean?,
	playing: boolean,
	tracks: boolean,
	plain: boolean,
	undo: number,
	redo: number,
	selected: number,
	saving: boolean,
	busy: boolean,
	export_state: any?,
	review: boolean?,
	rate: number?,
	muted: boolean?,
	looping: { from: number, to: number }?,
	compare_label: string?,
	comparing: boolean?,
	markers: { Marker }?,
	active_marker: string?,
	loop_in: number?,
	loop_out: number?,
	menu: string?,
}

local RATES = { 0.25, 0.5, 1, 1.5, 2 }

local function clock(seconds: number): string
	local whole = math.max(0, math.floor(seconds + 0.001))
	return string.format("%d:%02d", whole // 60, whole % 60)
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

local function percent(fraction: number): string
	return `{math.floor(fraction * 100 + 0.5)}%`
end

local function rate_label(rate: number): string
	if math.abs(rate - math.floor(rate + 0.5)) < 0.01 then
		return `{math.floor(rate + 0.5)}×`
	end
	return `{rate}×`
end

local function fps_label(fps: number): string
	if math.abs(fps - math.floor(fps + 0.5)) < 0.05 then
		return tostring(math.floor(fps + 0.5))
	end
	return string.format("%.2f", fps)
end

local function save_control(props: Props): Element
	local export = props.export_state
	if props.saving then
		return ui.row {
			shrink = false, align = "center", gap = "small",
			ui.text { `Saving… {percent((export and export.progress) or 0)}`, size = "small", tone = "muted" },
			ui.button { "Cancel", small = true, variant = "ghost", msg = "stop" },
		}
	elseif export and export.state == "done" then
		return ui.row {
			shrink = false, align = "center", gap = "small",
			ui.text { "Saved in Movies", size = "small", tone = "muted" },
			ui.button { "Show", small = true, variant = "outline", msg = "show" },
			ui.button { "Save again", small = true, variant = "ghost", msg = "save", disabled = not props.ready or props.busy, tooltip = if props.busy then "Another video is being saved" else nil },
		}
	end
	return ui.button { "Save video", icon = "download", small = true, variant = "primary", msg = "save", disabled = not props.ready or props.busy, tooltip = if props.busy then "Another video is being saved" else nil }
end

local function speed_picker(rate: number, disabled: boolean, open: boolean, active: boolean?): Element
	local items: { any } = {}
	for _, value in RATES do
		local chosen = math.abs(value - rate) < 0.01
		table.insert(items, ui.item {
			rate_label(value),
			selected = chosen,
			msg = { set_rate = value, active = active },
		})
	end
	return ui.popover {
		open = open,
		dismiss = "close-menu",
		side = "top",
		align = "end",
		content = ui.column { width = 96, gap = "none", table.unpack(items) },
		ui.button { rate_label(rate), small = true, variant = "ghost", disabled = disabled, tooltip = "Playback speed", msg = { menu = "speed" } },
	}
end

local function marker_bar(props: Props, fps: number): Element?
	local markers = props.markers
	if not markers or #markers == 0 then
		return nil
	end
	local current: Marker? = nil
	for _, marker in markers do
		if marker.id == props.active_marker then
			current = marker
			break
		end
	end
	local items: { any } = {
		ui.item { "Whole cut", selected = current == nil, msg = { pick_marker = false, fps = fps } },
	}
	for _, marker in markers do
		local chosen = current ~= nil and current.id == marker.id
		table.insert(items, ui.item {
			marker.label,
			detail = smpte(marker.from, fps),
			selected = chosen,
			msg = { pick_marker = marker.id, fps = fps },
		})
	end
	local label = if current then `{smpte(current.from, fps)} - {current.label}` else "Whole cut"
	local loop_range = props.looping
	return ui.row {
		class = "clip-controls-markers",
		shrink = false, align = "center", gap = "small",
		ui.popover {
			open = props.menu == "markers",
			dismiss = "close-menu",
			side = "top",
			align = "start",
			content = ui.column { width = 260, gap = "none", table.unpack(items) },
			ui.button { label, icon = "bookmark", small = true, variant = "ghost", disabled = not props.ready, tooltip = "Jump to beat or marker", msg = { menu = "markers" } },
		},
		icon_button { icon = "chevron-left", size = "small", tooltip = "Previous marker", disabled = not props.ready, msg = { step_marker = -1, fps = fps } },
		icon_button { icon = "chevron-right", size = "small", tooltip = "Next marker", disabled = not props.ready, msg = { step_marker = 1, fps = fps } },
		ui.spacer(),
		loop_range and ui.text { `Loop {clock(loop_range.from)}–{clock(loop_range.to)}`, size = "small", tone = "accent" },
		ui.button { "In", small = true, variant = if props.loop_in ~= nil then "outline" else "ghost", disabled = not props.ready, tooltip = "Set loop start here", msg = { mark_in = props.at, fps = fps, active = props.active } },
		ui.button { "Out", small = true, variant = if props.loop_out ~= nil then "outline" else "ghost", disabled = not props.ready, tooltip = "Set loop end here", msg = { mark_out = props.at, fps = fps, active = props.active } },
		(loop_range ~= nil or props.loop_in ~= nil or props.loop_out ~= nil) and icon_button { icon = "x", size = "small", tooltip = "Clear loop range", msg = { clear_loop = true, active = props.active } },
	}
end

return component {
	title = "Clip Controls",
	category = "Data",
	icon = "sliders-horizontal",
	description = "Transport bar, editorial review controls (frame step, SMPTE, speed, loop, mute, Comment, Compare), and beat/marker strip for `clip-editor`.",
	when = "Inside `clip-editor` only.",
	props = {
		["at"] = "playhead position in seconds",
		["length"] = "total cut length in seconds",
		["fps"] = "frame rate",
		["frame"] = "integer frame index at playhead",
		["ready"] = "whether the cut is ready to play",
		["playing"] = "whether playback is running",
		["review"] = "true shows frame stepping, SMPTE timecode, speed picker, loop, mute, and Comment/Compare buttons",
	},
	styles = {
		[".clip-controls-review"] = { padding = { 4, 8 }, radius = 8, background = "muted/60" },
		[".clip-controls-markers"] = { padding = { 4, 8 }, radius = 8, border = "all", border_color = "border" },
	},
	example = {
		at = 44.25, length = 184, fps = 24, frame = 1062, ready = true, playing = false,
		tracks = false, plain = true, undo = 0, redo = 0, selected = 0, saving = false, busy = false,
		review = true, rate = 1, muted = false,
		markers = { { id = "b02", label = "B02 - The embrace", from = 44.25, to = 52.0 } },
		active_marker = "b02",
	},

	build = function(props: Props)
		local ready, playing, at, length = props.ready, props.playing, props.at, props.length
		local fps = if props.fps > 0 then props.fps else 30
		local out = save_control(props)
		local function tool(icon: string, tooltip: string, msg: any, off: boolean?, on: boolean?): Element
			return icon_button { icon = icon, tooltip = tooltip, size = "small", msg = msg, disabled = not ready or off == true, active = on }
		end

		local markers_row = marker_bar(props, fps)
		if not props.review then
			local bar = ui.row {
				shrink = false, align = "center", gap = "small",
				icon_button { icon = if playing then "pause" else "play", tooltip = if playing then "Pause" else "Play", disabled = not ready, msg = { toggle = not playing, at = at, fps = fps } },
				ui.text { `{clock(at)} / {clock(length)}`, size = "small", tone = "muted" },
				ui.spacer(),
				(props.undo > 0 or props.redo > 0) and tool("undo-2", "Undo", "undo", props.undo == 0),
				(props.undo > 0 or props.redo > 0) and tool("redo-2", "Redo", "redo", props.redo == 0),
				tool("pencil", "Draw on this picture and say what should change", { hold = true, at = at, fps = fps }),
				tool("scissors", "Cut here", { split = at }),
				props.tracks and tool("trash-2", "Delete what is selected", "delete", props.selected == 0),
				props.plain and tool("chart-gantt", if props.tracks then "Hide the timeline" else "Show the timeline", if props.tracks then "strip" else "tracks", false, props.tracks),
				out,
			}
			if not markers_row then
				return bar
			end
			return ui.column { shrink = false, gap = "small", bar, markers_row }
		end

		local rate = props.rate or 1
		local muted = props.muted == true
		local looping = props.looping ~= nil
		local transport = ui.row {
			shrink = false, align = "center", gap = "small",
			tool("step-back", "Previous frame", { step = -1, at = at, fps = fps, active = props.active }),
			icon_button { icon = if playing then "pause" else "play", tooltip = if playing then "Pause" else "Play", disabled = not ready, msg = { toggle = not playing, at = at, fps = fps } },
			tool("step-forward", "Next frame", { step = 1, at = at, fps = fps, active = props.active }),
			ui.text { `{smpte(at, fps)} / {smpte(length, fps)}`, size = "small", style = { font = "mono" }, tone = "muted" },
			ui.spacer(),
			speed_picker(rate, not ready, props.menu == "speed", props.active),
			tool("repeat", if looping then "Turn loop off" else "Loop playback", { toggle_loop = true, length = length, active = props.active }, false, looping),
			tool(if muted then "volume-x" else "volume-2", if muted then "Unmute" else "Mute", { toggle_mute = true, active = props.active }, false, muted),
			(props.undo > 0 or props.redo > 0) and tool("undo-2", "Undo", "undo", props.undo == 0),
			(props.undo > 0 or props.redo > 0) and tool("redo-2", "Redo", "redo", props.redo == 0),
			tool("scissors", "Cut here", { split = at }),
			props.tracks and tool("trash-2", "Delete what is selected", "delete", props.selected == 0),
			props.plain and tool("chart-gantt", if props.tracks then "Hide the timeline" else "Show the timeline", if props.tracks then "strip" else "tracks", false, props.tracks),
			out,
		}
		local review_row = ui.row {
			class = "clip-controls-review",
			shrink = false, align = "center", gap = "small",
			ui.button { "Comment", icon = "message-square", small = true, variant = "outline", disabled = not ready, msg = { hold = true, at = at, fps = fps } },
			ui.text { `{fps_label(fps)} fps · Frame {props.frame}`, size = "small", style = { font = "mono" }, tone = "muted" },
			ui.spacer(),
			props.compare_label and ui.button {
				"Compare", icon = "columns-2", small = true,
				variant = if props.comparing then "primary" else "ghost",
				disabled = not ready,
				msg = { toggle_compare = true, at = at },
			},
		}
		return ui.column {
			shrink = false, gap = "small",
			transport,
			review_row,
			markers_row,
		}
	end,
}
