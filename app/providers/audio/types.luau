-- What the `audio` native provider publishes publicly as `app.audio`, plus
-- the private `SessionEvent` delivered solely to the active authorized mod in
-- `[settings] recorders`. (`just provider-types` copies this into
-- types/moonframe.d.luau; published.json holds an example of `Published`.)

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

-- Minimal non-sensitive status broadcast on `app.audio`.
export type Published = {
	available: boolean,
	state: "idle" | "recording" | "playing",
	-- The authorized mod currently owning the audio session, if any.
	owner: string?,
}

-- Full studio state sent directly to the active recorder mod as a message.
export type SessionEvent = {
	event: "audio",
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
	error: string?,
}

export type Message =
	"subscribe"
	| "record"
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
