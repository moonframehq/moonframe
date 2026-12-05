-- A studio audio transport bar: monospace timecode and status on the left,
-- return-to-start / play-pause / record-stop / loop and zoom controls in the
-- middle, and a horizontal stereo dB level meter plus input device picker on
-- the right. Pairs with `waveform-editor` and `app.audio` (`provider:audio`).

local audio_meter = use "audio-meter"
local dropdown = use "dropdown"

type MeterChannel = {
	name: string?,
	level: number,
	peak: number?,
}

type Props = {
	time: number?,
	status: string?,
	playing: boolean?,
	recording: boolean?,
	looping: boolean?,
	can_play: boolean?,
	can_zoom: boolean?,
	return_start: any,
	toggle_play: any,
	toggle_record: any,
	toggle_loop: any,
	zoom_out: any,
	zoom_in: any,
	zoom_fit: any,
	levels: { MeterChannel }?,
	meter_width: number?,
	meter_tooltip: string?,
	devices: { any }?,
	selected_device: string?,
	device_label: string?,
	devices_open: boolean?,
	toggle_devices: any,
	dismiss_devices: any,
	device_event: string?,
	trailing: { any }?,
	to: string?,
}

local function format_timecode(seconds: number): string
	local clamped = math.max(0, seconds)
	local mins = math.floor(clamped / 60)
	local secs = math.floor(clamped) % 60
	local millis = math.floor((clamped - math.floor(clamped)) * 1000 + 0.5)
	if millis >= 1000 then
		millis = 0
		secs += 1
		if secs >= 60 then
			secs = 0
			mins += 1
		end
	end
	return string.format("%d:%02d.%03d", mins, secs, millis)
end

local EXAMPLE_DEVICES: { any } = {
	{ id = "default", label = "System default (MacBook Pro Microphone)" },
	{ id = "studio", label = "Studio Audio" },
	{ id = "usb", label = "USB Condenser Mic" },
}

return component {
	title = "Transport Bar",
	category = "Controls",
	icon = "play",
	description = "An audio transport bar with tabular timecode, playback/record/loop/zoom buttons, horizontal stereo dBFS meter, and input device selector.",
	when = "Along the bottom of an audio recorder, waveform editor, or media studio paired with `waveform-editor` and `app.audio`. For an inline chat audio player use `audio-clip`; for a plain app footer use `status-bar`.",
	props = {
		["time"] = "current playhead or recording time in seconds, formatted m:ss.mmm (default 0)",
		["status"] = "muted caption under the timecode (e.g. \"Recording\", \"Playing\", \"No selection\")",
		["playing"] = "true while playing back (shows pause icon)",
		["recording"] = "true while recording (highlights timecode and record button in danger)",
		["looping"] = "true when loop playback is enabled",
		["can_play"] = "false dims play/return buttons when nothing is recorded (default true)",
		["can_zoom"] = "false dims zoom buttons when nothing is recorded (default true)",
		["return_start"] = "message sent when Return to Start is clicked",
		["toggle_play"] = "message sent when Play / Pause is clicked",
		["toggle_record"] = "message sent when Record / Stop is clicked",
		["toggle_loop"] = "message sent when Loop is clicked",
		["zoom_out"] = "message sent when Zoom Out is clicked",
		["zoom_in"] = "message sent when Zoom In is clicked",
		["zoom_fit"] = "message sent when Zoom to Fit is clicked",
		["levels"] = "optional list of { name?, level, peak? } in dBFS for the horizontal `audio-meter`",
		["meter_width"] = "width of the horizontal level meter in pixels (default 128)",
		["meter_tooltip"] = "tooltip over the level meter (default \"Level while recording and playing\")",
		["devices"] = "optional `dropdown` options for the microphone / input device picker",
		["selected_device"] = "id of the selected input device",
		["device_label"] = "explicit label shown on the device button",
		["devices_open"] = "true while the device menu is open",
		["toggle_devices"] = "message sent when the device button is clicked",
		["dismiss_devices"] = "message sent when the device menu closes",
		["device_event"] = "message key sent when a device is picked (default \"device\")",
		["trailing"] = "optional extra elements on the far right",
		["to"] = "mod to send messages to, if not the drawing one",
	},
	styles = {
		[".transport-bar"] = {
			background = "sidebar",
			border = "top",
			border_color = "border",
			padding = { 10, 14 },
			gap = 12,
		},
		[".transport-time"] = {
			font = "mono",
			font_size = 20,
			weight = "medium",
			color = "foreground",
		},
		[".transport-time-rec"] = { color = "danger" },
		[".transport-status"] = { size = "small", color = "muted-foreground" },
		[".transport-status-rec"] = { size = "small", color = "danger" },
		[".transport-btn"] = {
			width = 30,
			height = 30,
			radius = 7,
			color = "foreground",
		},
		[".transport-btn:hover"] = { background = "list-hover" },
		[".transport-btn:selected"] = { background = "accent/16", color = "accent" },
		[".transport-btn-dim"] = { opacity = 0.4 },
		[".transport-rec"] = {
			width = 30,
			height = 30,
			radius = 7,
			color = "danger",
		},
		[".transport-rec:hover"] = { background = "danger/14" },
		[".transport-rec-active"] = {
			background = "danger/22",
			border = "all",
			border_color = "danger/55",
			color = "danger",
		},
		[".transport-rec-dot"] = { width = 10, height = 10, radius = 999, background = "danger" },
		[".transport-rec-stop"] = { width = 9, height = 9, radius = 2, background = "danger" },
		[".transport-divider"] = { width = 1, height = 18, background = "border" },
	},
	example = {
		time = 2.916,
		recording = true,
		status = "Recording",
		looping = false,
		return_start = "start",
		toggle_play = "play",
		toggle_record = "record",
		toggle_loop = "loop",
		zoom_out = "zoom-out",
		zoom_in = "zoom-in",
		zoom_fit = "zoom-fit",
		levels = {
			{ name = "L", level = -14, peak = -6 },
			{ name = "R", level = -11, peak = -4 },
		},
		devices = EXAMPLE_DEVICES,
		selected_device = "studio",
		toggle_devices = "toggle-devices",
		dismiss_devices = "dismiss-devices",
	},
	usage = [[local transport_bar = use "transport-bar"

transport_bar {
	time = state.audio.playhead,
	playing = state.audio.state == "playing",
	recording = state.audio.state == "recording",
	looping = state.audio.looping,
	can_play = state.audio.duration > 0,
	return_start = "return-start",
	toggle_play = "toggle-play",
	toggle_record = "toggle-record",
	toggle_loop = "toggle-loop",
	zoom_out = "zoom-out",
	zoom_in = "zoom-in",
	zoom_fit = "zoom-fit",
	levels = state.audio.levels,
	devices = device_options,
	selected_device = state.audio.input_device or "default",
	devices_open = state.devices_open,
	toggle_devices = "toggle-devices",
	dismiss_devices = "close-devices",
}]],

	build = function(props: Props)
		local recording = props.recording == true
		local playing = props.playing == true
		local can_play = props.can_play ~= false
		local can_zoom = props.can_zoom ~= false
		local status: string = props.status
			or (if recording then "Recording" elseif playing then "Playing" else "No selection")

		local function control_btn(icon: string, tip: string, msg: any, active: boolean?, enabled: boolean?)
			local ok = enabled ~= false and msg ~= nil
			local class: any = if enabled == false then { "transport-btn", "transport-btn-dim" } else "transport-btn"
			return ui.row {
				class = class,
				align = "center",
				justify = "center",
				shrink = false,
				selected = active == true,
				tooltip = tip,
				msg = if ok then msg else nil,
				to = props.to,
				cursor = if ok then "pointer" else nil,
				ui.icon { name = icon :: any, size = "small" },
			}
		end

		local rec_class: any = if recording then { "transport-rec", "transport-rec-active" } else "transport-rec"
		local record_btn = ui.row {
			class = rec_class,
			align = "center",
			justify = "center",
			shrink = false,
			tooltip = if recording then "Stop recording (R)" else "Record (R)",
			msg = props.toggle_record,
			to = props.to,
			cursor = if props.toggle_record ~= nil then "pointer" else nil,
			ui.row { class = if recording then "transport-rec-stop" else "transport-rec-dot" },
		}

		local has_zoom = props.zoom_out ~= nil or props.zoom_in ~= nil or props.zoom_fit ~= nil
		local trailing_items: { Element } = {}
		if props.levels and #props.levels > 0 then
			table.insert(trailing_items, audio_meter {
				orientation = "horizontal",
				width = props.meter_width or 128,
				bar = 5,
				scale = true,
				tooltip = props.meter_tooltip or "Level while recording and playing",
				channels = props.levels,
			})
		end
		if props.devices and #props.devices > 0 then
			table.insert(trailing_items, dropdown {
				icon = "mic",
				side = "top",
				align = "end",
				width = 240,
				options = props.devices,
				selected = props.selected_device,
				value = props.device_label,
				open = props.devices_open == true,
				toggle = props.toggle_devices,
				dismiss = props.dismiss_devices,
				event = props.device_event or "device",
				to = props.to,
			})
		end
		for _, item in props.trailing or {} do
			table.insert(trailing_items, item)
		end

		return ui.row {
			class = "transport-bar",
			align = "center",
			shrink = false,
			-- Left: tabular timecode + status
			ui.column {
				width = 136,
				shrink = false,
				gap = "none",
				ui.text {
					format_timecode(props.time or 0),
					class = if recording then { "transport-time", "transport-time-rec" } else "transport-time",
					wrap = false,
				},
				ui.text {
					status,
					class = if recording then "transport-status-rec" else "transport-status",
					truncate = true,
				},
			},
			ui.spacer(),
			-- Center: transport + zoom buttons
			ui.row {
				align = "center",
				style = { gap = 4 },
				shrink = false,
				props.return_start ~= nil
					and control_btn("skip-back", "Return to start", props.return_start, false, can_play),
				props.toggle_play ~= nil and control_btn(
					if playing then "pause" else "play",
					if playing then "Stop playback (Space)" else "Play (Space)",
					props.toggle_play,
					playing,
					can_play
				),
				props.toggle_record ~= nil and record_btn,
				props.toggle_loop ~= nil
					and control_btn("repeat", "Loop playback", props.toggle_loop, props.looping == true, true),
				has_zoom and ui.row {
					class = "transport-divider",
					style = { margin = { 0, 6 } },
				},
				props.zoom_out ~= nil and control_btn("minus", "Zoom out", props.zoom_out, false, can_zoom),
				props.zoom_in ~= nil and control_btn("plus", "Zoom in", props.zoom_in, false, can_zoom),
				props.zoom_fit ~= nil
					and control_btn("move-horizontal", "Zoom to fit", props.zoom_fit, false, can_zoom),
			},
			ui.spacer(),
			-- Right: stereo dB meter + mic input picker
			ui.row {
				align = "center",
				gap = "normal",
				shrink = false,
				table.unpack(trailing_items),
			},
		}
	end,
}
