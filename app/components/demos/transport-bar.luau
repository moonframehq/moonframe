-- Interactive audio transport bar with timecode, playback/record/loop/zoom,
-- horizontal stereo level meter, and upward-opening input device picker.
local transport_bar = use "transport-bar"

local DEVICES: { any } = {
	{ id = "default", label = "System default (MacBook Pro Microphone)" },
	{ id = "studio", label = "Studio Audio" },
	{ id = "elgato", label = "Elgato Wave:3" },
}

type State = {
	time: number,
	playing: boolean,
	recording: boolean,
	looping: boolean,
	device: string,
	devices_open: boolean,
}

return mod {
	init = function(): State
		return {
			time = 4.916,
			playing = false,
			recording = true,
			looping = false,
			device = "studio",
			devices_open = false,
		}
	end,

	update = function(state: State, msg: any)
		if msg == "start" then
			state.time = 0
		elseif msg == "play" then
			state.playing = not state.playing
			if state.playing then
				state.recording = false
			end
		elseif msg == "record" then
			state.recording = not state.recording
			if state.recording then
				state.playing = false
			end
		elseif msg == "loop" then
			state.looping = not state.looping
		elseif msg == "toggle-devices" then
			state.devices_open = not state.devices_open
		elseif msg == "close-devices" then
			state.devices_open = false
		elseif type(msg) == "table" and msg.device then
			state.device = msg.device
			state.devices_open = false
		end
		return state
	end,

	view = function(state: State)
		return ui.column {
			gap = "large",
			transport_bar {
				time = state.time,
				playing = state.playing,
				recording = state.recording,
				looping = state.looping,
				return_start = "start",
				toggle_play = "play",
				toggle_record = "record",
				toggle_loop = "loop",
				zoom_out = "zoom-out",
				zoom_in = "zoom-in",
				zoom_fit = "zoom-fit",
				levels = if state.recording or state.playing
					then {
						{ name = "L", level = -10, peak = -4 },
						{ name = "R", level = -2, peak = -0.5 },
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
