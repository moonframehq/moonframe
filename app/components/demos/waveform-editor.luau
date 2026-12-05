-- Interactive Adobe Audition-style stereo waveform editor paired with the
-- studio transport bar: click to seek, drag to select, click ruler to clear,
-- toggle recording punch-in highlight, zoom, and switch input devices.
local waveform_editor = use "waveform-editor"
local transport_bar = use "transport-bar"

local DURATION = 8.368

local function make_peaks(count: number, seed: number): ({ number }, { number })
	local lo = table.create<<number>>(count)
	local hi = table.create<<number>>(count)
	for i = 1, count do
		local t = (i - 1) / math.max(count - 1, 1)
		local phrase = 0
		if t > 0.04 and t < 0.27 then
			phrase = math.sin((t - 0.04) / 0.23 * math.pi)
		elseif t > 0.34 and t < 0.49 then
			phrase = math.sin((t - 0.34) / 0.15 * math.pi) * 0.92
		elseif t > 0.56 and t < 0.72 then
			phrase = math.sin((t - 0.56) / 0.16 * math.pi) * 0.88
		elseif t > 0.77 and t < 0.96 then
			phrase = math.sin((t - 0.77) / 0.19 * math.pi) * 0.96
		end
		local syll = 0.42 + 0.58 * math.abs(math.sin(i * 0.37 + seed) * math.cos(i * 0.19 - seed * 0.5))
		local amp = math.clamp(phrase * syll, 0.008, 0.96)
		local asym = 0.88 + 0.12 * math.sin(i * 0.61 + seed)
		hi[i] = math.floor(amp * 1000) / 1000
		lo[i] = -math.floor(amp * asym * 1000) / 1000
	end
	return lo, hi
end

local L_MIN, L_MAX = make_peaks(180, 0.2)
local R_MIN, R_MAX = make_peaks(180, 1.4)

local function slice_peaks(arr: { number }, v_start: number, v_end: number): { number }
	local n = #arr
	local i0 = math.clamp(math.floor(v_start * (n - 1)) + 1, 1, n)
	local i1 = math.clamp(math.ceil(v_end * (n - 1)) + 1, i0 + 1, n)
	local out = table.create<<number>>(i1 - i0 + 1)
	for k = 1, i1 - i0 + 1 do
		out[k] = arr[i0 + k - 1]
	end
	return out
end

local DEVICES: { any } = {
	{ id = "default", label = "System default (MacBook Pro Microphone)" },
	{ id = "studio", label = "Studio Audio" },
	{ id = "usb", label = "USB Condenser Mic" },
}

type State = {
	playhead: number,
	selection: { start: number, ["end"]: number }?,
	recording: boolean,
	playing: boolean,
	looping: boolean,
	view_start: number,
	view_end: number,
	device: string,
	devices_open: boolean,
}

return mod {
	init = function(): State
		return {
			playhead = 2.916,
			selection = nil,
			recording = true,
			playing = false,
			looping = false,
			view_start = 0,
			view_end = 1,
			device = "studio",
			devices_open = false,
		}
	end,

	update = function(state: State, msg: any)
		if msg == "return-start" then
			state.playhead = 0
		elseif msg == "toggle-play" then
			state.playing = not state.playing
			if state.playing then
				state.recording = false
			end
		elseif msg == "toggle-record" then
			state.recording = not state.recording
			if state.recording then
				state.playing = false
			end
		elseif msg == "toggle-loop" then
			state.looping = not state.looping
		elseif msg == "zoom-in" then
			local span = math.max(0.05, (state.view_end - state.view_start) * 0.5)
			local mid = (state.view_start + state.view_end) * 0.5
			state.view_start = math.clamp(mid - span * 0.5, 0, 1 - span)
			state.view_end = state.view_start + span
		elseif msg == "zoom-out" then
			local span = math.min(1, (state.view_end - state.view_start) * 2)
			local mid = (state.view_start + state.view_end) * 0.5
			state.view_start = math.clamp(mid - span * 0.5, 0, 1 - span)
			state.view_end = state.view_start + span
		elseif msg == "zoom-fit" then
			state.view_start = 0
			state.view_end = 1
		elseif msg == "toggle-devices" then
			state.devices_open = not state.devices_open
		elseif msg == "close-devices" then
			state.devices_open = false
		elseif type(msg) == "table" then
			if msg.msg == "seek" then
				state.playhead = msg.seconds or 0
				if msg.clear_selection then
					state.selection = nil
				end
			elseif msg.msg == "select" then
				state.selection = { start = msg.start, ["end"] = msg["end"] }
				state.playhead = msg.start
			elseif msg.msg == "pan" then
				state.view_start = msg.view_start or 0
				state.view_end = msg.view_end or 1
			elseif msg.msg == "zoom" then
				local span = math.clamp((state.view_end - state.view_start) * (msg.factor or 1), 0.05, 1)
				local anchor = msg.anchor or 0.5
				local s = math.clamp(anchor - span * 0.5, 0, 1 - span)
				state.view_start = s
				state.view_end = s + span
			elseif msg.device then
				state.device = msg.device
				state.devices_open = false
			end
		end
		return state
	end,

	view = function(state: State)
		local rec_range = if state.recording then { start = 0, ["end"] = state.playhead } else nil
		local status = if state.recording
			then "Recording"
			elseif state.playing then "Playing"
			elseif state.selection then string.format(
				"%.2fs – %.2fs",
				state.selection.start,
				state.selection["end"]
			)
			else "No selection"

		return ui.column {
			gap = "none",
			height = 380,
			waveform_editor {
				channels = {
					{
						name = "L",
						min = slice_peaks(L_MIN, state.view_start, state.view_end),
						max = slice_peaks(L_MAX, state.view_start, state.view_end),
					},
					{
						name = "R",
						min = slice_peaks(R_MIN, state.view_start, state.view_end),
						max = slice_peaks(R_MAX, state.view_start, state.view_end),
					},
				},
				overview = {
					{ name = "L", min = L_MIN, max = L_MAX },
					{ name = "R", min = R_MIN, max = R_MAX },
				},
				duration = DURATION,
				playhead = state.playhead,
				selection = state.selection,
				recording_range = rec_range,
				recording = state.recording,
				view_start = state.view_start,
				view_end = state.view_end,
				seek = "seek",
				select = "select",
				pan = "pan",
				zoom = "zoom",
			},
			transport_bar {
				time = state.playhead,
				status = status,
				playing = state.playing,
				recording = state.recording,
				looping = state.looping,
				return_start = "return-start",
				toggle_play = "toggle-play",
				toggle_record = "toggle-record",
				toggle_loop = "toggle-loop",
				zoom_out = "zoom-out",
				zoom_in = "zoom-in",
				zoom_fit = "zoom-fit",
				levels = if state.recording or state.playing
					then {
						{ name = "L", level = -14, peak = -6 },
						{ name = "R", level = -9, peak = -2 },
					}
					else {
						{ name = "L", level = -60, peak = -60 },
						{ name = "R", level = -60, peak = -60 },
					},
				devices = DEVICES,
				selected_device = state.device,
				devices_open = state.devices_open,
				toggle_devices = "toggle-devices",
				dismiss_devices = "close-devices",
			},
		}
	end,
}
