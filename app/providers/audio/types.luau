-- What the `audio` native provider publishes as `app.audio` (`just
-- provider-types` copies it into types/moonframe.d.luau). published.json is
-- an example the check holds it to.

export type BitDepth = "16-bit" | "24-bit" | "32-bit float"

export type Range = {
	start: number,
	["end"]: number,
}

export type Level = {
	name: string,
	-- Instantaneous level in dBFS (-60 to 0).
	level: number,
	-- Held peak in dBFS (-60 to 0).
	peak: number,
}

export type Peaks = {
	name: string,
	min: { number },
	max: { number },
}

export type InputDevice = {
	id: string,
	name: string,
	default: boolean,
	channels: number,
	sample_rate: number,
}

export type Published = {
	state: "idle" | "recording" | "playing",
	sample_rate: number,
	channels: number,
	bit_depth: BitDepth,
	duration: number,
	playhead: number,
	selection: Range?,
	recording_range: Range?,
	looping: boolean,
	edited: boolean,
	can_undo: boolean,
	can_redo: boolean,
	view_start: number,
	view_end: number,
	levels: { Level },
	overview: { Peaks },
	waveform: { Peaks },
	input_device: string?,
	inputs: { InputDevice },
	file_name: string?,
	file_path: string?,
	error: string?,
}

export type Message =
	"record"
	| "toggle-record"
	| "stop"
	| "pause"
	| "play"
	| "toggle-play"
	| "return-to-start"
	| "clear-selection"
	| "zoom-in"
	| "zoom-out"
	| "zoom-fit"
	| "toggle-loop"
	| "crop"
	| "delete"
	| "undo"
	| "redo"
	| "clear"
	| "refresh-devices"
	| {
		action: string,
		id: any?,
		seconds: number?,
		clear_selection: boolean?,
		start: number?,
		["end"]: number?,
		factor: number?,
		anchor: number?,
		enabled: boolean?,
		depth: BitDepth?,
		path: string?,
	}
