-- Stateless controls. Only the guarded host interprets their messages.
local audio_meter = use "audio-meter"
local dropdown = use "dropdown"
local waveform_editor = use "waveform-editor"

local function clock(seconds: number): string
	local ms = math.round(seconds * 1000)
	return string.format("%02d:%02d.%03d", math.floor(ms / 60000), math.floor(ms / 1000) % 60, ms % 1000)
end

local function tool(label: string, icon: IconName, msg: string, enabled: boolean, on: boolean?): Element
	return ui.button {
		icon = icon, tooltip = label, accessibility_label = label,
		variant = if on then "primary" else "ghost", small = true, msg = msg, disabled = not enabled,
	}
end

local function input(audio: any, state: any): Element
	local options: { any } = { { id = "default", label = "System input" } }
	local name = if audio.input_device then "Selected input" else "System input"
	for _, device in audio.inputs do
		if device.id == audio.input_device then
			name = device.name
		end
		table.insert(options, { id = device.id, label = device.name, detail = `{device.sample_rate / 1000} kHz` })
	end
	return dropdown {
		icon = "mic", value = name, selected = audio.input_device or "default",
		options = options, toggle = "inputs", dismiss = "dismiss", event = "device",
		open = state.menu == "inputs", trigger_width = if state.narrow then 137 else 194,
		width = 270, max_height = 240, align = "start",
	}
end

local function meter(audio: any, narrow: boolean): Element
	local peak = -60
	for _, track in audio.levels do
		peak = math.max(peak, track.peak)
	end
	return ui.row {
		align = "center", gap = "small", shrink = false,
		audio_meter {
			channels = audio.levels, orientation = "horizontal", scale = not narrow,
			width = if narrow then 90 else 154, bar = 6, tooltip = "Channel levels and held peaks in dBFS",
		},
		ui.text {
			if peak <= -60 then "−∞ dBFS" else string.format("%.1f dBFS", peak),
			style = { font = "mono" }, size = "small", tone = if peak >= -1 then "danger" else "muted",
		},
	}
end

return component {
	title = "Audio Studio console",
	category = "Audio Studio",
	icon = "audio-waveform",
	description = "Waveform, level meters and transport for a private audio session.",
	props = { audio = "Native session event", state = "Display options", problem = "Device or file error", record = "Local record button message" },
	example = {
		audio = {
			state = "idle", waveform = {}, overview = {}, levels = {}, inputs = {},
			duration = 0, playhead = 0, sample_rate = 48000, channels = 2, bit_depth = "24-bit",
		},
		state = {}, record = "preview",
	},
	styles = {
		[".studio"] = { padding = 14, gap = 12 },
		[".studio-time"] = { font = "mono", font_size = 21, weight = "medium" },
		[".studio-transport"] = { background = "secondary/55", radius = 10, padding = 10, gap = 5 },
	},
	build = function(props: any)
		local audio, state = props.audio, props.state
		local narrow = state.narrow == true
		local recording = audio.state == "recording" or state.pending == "record"
		local playing = audio.state == "playing" or state.pending == "play"
		local active = recording or playing or state.pending == "stop"
		local ready = not active and not state.pending and not state.confirm
		local loaded = ready and audio.duration > 0
		local selection = audio.selection
		local edit = loaded and selection ~= nil
		local status = if state.pending == "stop" then "Stopping…"
			elseif state.pending == "record" then "Starting microphone…"
			elseif recording then "Recording"
			elseif playing then "Playing"
			elseif state.pending == "save" then "Saving…"
			elseif state.pending == "open" then "Opening…"
			else "Microphone off"
		return ui.column {
			class = "studio", grow = true,
			ui.row {
				align = "center", gap = "small", shrink = false,
				ui.column {
					grow = true, gap = "none",
					ui.text { audio.file_name or "New recording", weight = "medium", truncate = true },
					not narrow and ui.text {
						`{audio.sample_rate / 1000} kHz   ·   {audio.bit_depth}   ·   {if audio.channels == 1 then "Mono" else "Stereo"}{if audio.edited then "   ·   Unsaved" else ""}`,
						tone = "muted", size = "small",
					},
				},
				ui.button { "Open WAV", small = true, variant = "ghost", msg = "open", disabled = not ready },
				ui.button { "Save WAV", small = true, variant = "outline", msg = "save", disabled = not loaded },
			},
			state.confirm and ui.row {
				align = "center", scroll = "x",
				ui.text { "Replace unsaved audio?", tone = "danger" },
				ui.button { "Cancel", msg = "cancel", variant = "ghost" },
				ui.button { "Choose WAV", msg = "discard", variant = "danger" },
			},
			props.problem and ui.text { props.problem, tone = "danger", size = "small", lines = 2 },
			ui.row {
				align = "center", shrink = false,
				ui.column {
					grow = true, gap = "none",
					ui.text { clock(audio.playhead), class = "studio-time", tone = if recording then "danger" else nil },
					ui.text { status, size = "small", tone = if recording then "danger" else "muted" },
				},
				meter(audio, narrow),
			},
			ui.row {
				class = "studio-transport", align = "center", shrink = false,
				if active then ui.button { "Stop", icon = "square", variant = "danger", msg = "stop" }
				else ui.button { "Record", icon = "mic", variant = "danger", msg = props.record, disabled = not ready,
					tooltip = if edit then "Replace selection" else "Record from playhead" },
				if playing then ui.button { "Pause", icon = "pause", msg = "pause" }
				else ui.button { "Play", icon = "play", msg = "play", disabled = not loaded },
				not active and tool("Loop", "repeat", "toggle-loop", loaded, audio.looping),
				ui.spacer(),
				not narrow and ready and input(audio, state),
			},
			waveform_editor {
				-- During transport the editor is read-only. Draw inline to avoid copying
				-- every peak through another Luau VM on each meter update.
				id = if active then nil else "wave", channels = audio.waveform, overview = audio.overview,
				duration = audio.duration, playhead = audio.playhead, selection = selection,
				view_start = audio.view_start, view_end = audio.view_end,
				recording_range = audio.recording_range, recording = recording,
				empty_title = if recording then "Listening…" else "No audio yet",
				empty_hint = if recording then "Press Stop to finish." else "Record or open a WAV file.",
				seek = loaded and "seek" or nil, select = loaded and "select" or nil,
				pan = loaded and "pan" or nil, zoom = loaded and "zoom" or nil,
			},
			ui.row {
				shrink = false, align = "center", gap = "none", scroll = "x",
				tool("Go to start", "skip-back", "rewind", loaded),
				tool("Go to end", "skip-forward", "end", loaded),
				tool("Undo", "undo-2", "undo", ready and audio.can_undo == true),
				tool("Redo", "redo-2", "redo", ready and audio.can_redo == true),
				ui.button { "Crop", tooltip = "Keep selection", small = true, variant = "ghost", disabled = not edit, msg = "crop" },
				ui.button { "Delete", tooltip = "Remove selection", small = true, variant = "ghost", disabled = not edit, msg = "delete" },
				edit and tool("Clear selection", "x", "clear-selection", edit),
				ui.spacer(),
				tool("Zoom out", "zoom-out", "zoom-out", loaded),
				tool("Fit audio", "scan", "zoom-fit", loaded),
				tool("Zoom in", "zoom-in", "zoom-in", loaded),
			},
			ui.row {
				shrink = false, align = "center",
				narrow and ready and input(audio, state),
				not narrow and ui.text {
					if recording then "Stop to edit and save"
					elseif selection then `{clock(selection.start)} – {clock(selection["end"])}   ·   Record replaces selection`
					elseif loaded then "Drag to select   ·   Record overwrites from playhead"
					else "Audio stays local", truncate = true, size = "small", tone = "muted",
				},
				ui.spacer(),
				ui.text { clock(audio.duration), style = { font = "mono" }, tone = "muted", size = "small" },
			},
		}
	end,
}
