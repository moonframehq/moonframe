-- Bundled connected playback transport presentation (`player.transport` v1).
-- Renders read-only playback state and emits authorized pause, resume, seek
-- and stop messages. Never requests file access, audio capture or recording.
-- Unknown schema versions render a safe unavailable view with no live controls.

type Props = {
	version: number?,
	state: string?,
	position: number?,
	duration: number?,
	sample_rate: number?,
	title: string?,
	code: string?,
	commands: { [string]: boolean }?,
	compact: boolean?,
	detached: boolean?,
	hidden: boolean?,
	pause_msg: any,
	resume_msg: any,
	seek_msg: any,
	seek_back_msg: any,
	seek_forward_msg: any,
	stop_msg: any,
	detach_msg: any,
	toggle_visibility_msg: any,
	close_msg: any,
	to: string?,
}

local THUMB = 12
local TRACK = 4

local function format_time(frames: number, sample_rate: number): string
	if sample_rate <= 0 then
		return "0:00.0"
	end
	local seconds = math.max(0, frames / sample_rate)
	local mins = math.floor(seconds / 60)
	local secs = math.floor(seconds) % 60
	local tenths = math.floor((seconds - math.floor(seconds)) * 10 + 0.0001)
	if tenths >= 10 then
		tenths = 0
		secs += 1
		if secs >= 60 then
			secs = 0
			mins += 1
		end
	end
	return string.format("%d:%02d.%d", mins, secs, tenths)
end

local function status_label(state: string, code: string?): string
	if state == "playing" then
		return "Playing"
	elseif state == "paused" then
		return "Paused"
	elseif state == "completed" then
		return "Finished"
	elseif state == "cancelled" then
		return "Stopped"
	elseif state == "unknown" then
		return "Player disconnected"
	elseif state == "failed" then
		return if code then "Playback failed (" .. code .. ")" else "Playback failed"
	elseif state == "unavailable" then
		return if code == "denied" then "Controls revoked" else "Controls unavailable"
	end
	return "Idle"
end

return component {
	title = "Player Transport",
	category = "Controls",
	icon = "play",
	description = "Bundled connected playback transport presentation with pause/resume, seek scrub bar, tabular timecode and detach/close controls. Unknown schema versions render a safe unavailable state.",
	when = "Presenting a live desktop preview playback session in Player, a detached mod window, or inline in Cabinet. Contains no recorder, microphone or file-access controls.",
	props = {
		["version"] = "transport schema version (only version 1 is supported; unknown versions render an unavailable view)",
		["state"] = "transport state: playing, paused, completed, cancelled, failed, unknown, unavailable or idle",
		["position"] = "current playhead position in frames (default 0)",
		["duration"] = "total audio duration in frames (default 0)",
		["sample_rate"] = "audio sample rate in Hz used for timecode display (default 0)",
		["title"] = "optional display label for the playing item (never a filesystem path)",
		["code"] = "optional public error code when failed or unavailable",
		["commands"] = "map of authorized commands (pause, resume, seek, stop); omit for read-only mode",
		["compact"] = "true for a single-row inline bar (such as Cabinet's browser)",
		["detached"] = "true when the detached controls window is open",
		["hidden"] = "true when live updates are paused because controls are hidden",
		["pause_msg"] = "message sent when Pause is clicked",
		["resume_msg"] = "message sent when Play / Resume is clicked",
		["seek_msg"] = "message sent when the scrub bar is dragged or clicked (host adds value and phase)",
		["seek_back_msg"] = "optional message sent when stepping back",
		["seek_forward_msg"] = "optional message sent when stepping forward",
		["stop_msg"] = "message sent when Stop is clicked",
		["detach_msg"] = "optional message sent to detach or focus the controls window",
		["toggle_visibility_msg"] = "optional message sent to hide or show live transport updates",
		["close_msg"] = "optional message sent to close and unmount a detached window without stopping playback",
		["to"] = "optional mod target for control messages",
	},
	styles = {
		[".pt-card"] = {
			background = "sidebar",
			border = "all",
			border_color = "border",
			radius = 10,
			padding = 12,
			gap = 10,
		},
		[".pt-bar"] = {
			background = "sidebar",
			border = "bottom",
			border_color = "border",
			padding = { 6, 12 },
			gap = 10,
		},
		[".pt-time"] = {
			font = "mono",
			size = "small",
			color = "muted-foreground",
		},
		[".pt-track"] = {
			background = "muted-foreground/25",
			radius = 999,
		},
		[".pt-fill"] = {
			background = "accent",
			radius = 999,
		},
		[".pt-thumb"] = {
			background = "background",
			border = "all",
			border_color = "accent",
			radius = 999,
		},
	},
	example = {
		version = 1,
		state = "paused",
		position = 72000,
		duration = 144000,
		sample_rate = 48000,
		title = "Pacific.wav",
		commands = { pause = true, resume = true, seek = true, stop = true },
		pause_msg = "pause",
		resume_msg = "resume",
		seek_msg = "seek",
		stop_msg = "stop",
	},
	usage = [[local player_transport = use "player-transport"

player_transport {
	version = t.version,
	state = t.state,
	position = t.position,
	duration = t.duration,
	sample_rate = t.sample_rate,
	title = "Pacific.wav",
	commands = t.commands,
	pause_msg = { action = "desktop.transport", command = "pause" },
	resume_msg = { action = "desktop.transport", command = "resume" },
	seek_msg = { action = "desktop.transport", command = "seek" },
	stop_msg = { action = "desktop.transport", command = "stop" },
}]],

	build = function(props: Props)
		local version = if props.version ~= nil then props.version else 1
		if version ~= 1 then
			return ui.row {
				class = if props.compact then "pt-bar" else "pt-card",
				align = "center",
				gap = "small",
				ui.icon { "unplug", size = "small", tone = "warning" },
				ui.text {
					"Playback controls unavailable (unsupported version " .. tostring(version) .. ")",
					size = "small",
					tone = "muted",
					truncate = true,
				},
			}
		end

		local state = props.state or "idle"
		local duration = math.max(0, props.duration or 0)
		local position = math.clamp(props.position or 0, 0, if duration > 0 then duration else 0)
		local sample_rate = math.max(0, props.sample_rate or 0)
		local cmds: { [string]: boolean } = props.commands or {}
		local active = state == "playing" or state == "paused"
		local playing = state == "playing"
		local can_pause = active and playing and cmds.pause == true and props.pause_msg ~= nil
		local can_resume = active and not playing and cmds.resume == true and props.resume_msg ~= nil
		local can_seek = active and duration > 0 and cmds.seek == true and props.seek_msg ~= nil
		local can_stop = active and cmds.stop == true and props.stop_msg ~= nil
		local time_text = format_time(position, sample_rate) .. " / " .. format_time(duration, sample_rate)
		local label = status_label(state, props.code)
		local headline = if props.title and props.title ~= "" then label .. " · " .. props.title else label

		local track_width = if props.compact then 140 else 220
		local fraction = if duration > 0 then math.clamp(position / duration, 0, 1) else 0
		local scrub = ui.row {
			width = track_width,
			height = THUMB,
			shrink = false,
			pointer = if can_seek then props.seek_msg else nil,
			to = if can_seek then props.to else nil,
			range = if can_seek then { min = 0, max = duration, step = 1, value = position } else nil,
			cursor = if can_seek then "pointer" else nil,
			ui.row {
				class = "pt-track",
				width = track_width,
				height = TRACK,
				gap = "none",
				style = { clip = true },
				float = { top = (THUMB - TRACK) / 2, left = 0 },
				ui.row { class = "pt-fill", width = fraction * track_width, height = TRACK },
			},
			ui.row {
				class = "pt-thumb",
				width = THUMB,
				height = THUMB,
				float = { top = 0, left = math.clamp(fraction * track_width - THUMB / 2, 0, track_width - THUMB) },
			},
		}

		local play_pause_btn = if playing
			then ui.button {
				"Pause",
				icon = "pause",
				small = true,
				variant = "outline",
				disabled = not can_pause,
				msg = if can_pause then props.pause_msg else nil,
				to = props.to,
			}
			else ui.button {
				"Resume",
				icon = "play",
				small = true,
				variant = "outline",
				disabled = not can_resume,
				msg = if can_resume then props.resume_msg else nil,
				to = props.to,
			}

		local step_back = if props.seek_back_msg ~= nil
			then ui.button {
				"-5s",
				small = true,
				variant = "ghost",
				disabled = not can_seek,
				msg = if can_seek then props.seek_back_msg else nil,
				to = props.to,
			}
			else nil

		local step_fwd = if props.seek_forward_msg ~= nil
			then ui.button {
				"+5s",
				small = true,
				variant = "ghost",
				disabled = not can_seek,
				msg = if can_seek then props.seek_forward_msg else nil,
				to = props.to,
			}
			else nil

		local stop_btn = ui.button {
			"Stop",
			icon = "square",
			small = true,
			variant = "outline",
			disabled = not can_stop,
			msg = if can_stop then props.stop_msg else nil,
			to = props.to,
		}

		local detach_btn = if props.detach_msg ~= nil and active
			then ui.button {
				if props.detached then "Controls Window" else "Detach",
				icon = "external-link",
				small = true,
				variant = "ghost",
				msg = props.detach_msg,
				to = props.to,
			}
			else nil

		local hide_btn = if props.toggle_visibility_msg ~= nil and active
			then ui.button {
				if props.hidden then "Show" else "Hide",
				small = true,
				variant = "ghost",
				msg = props.toggle_visibility_msg,
				to = props.to,
			}
			else nil

		local close_btn = if props.close_msg ~= nil
			then ui.button {
				"Close",
				small = true,
				variant = "ghost",
				msg = props.close_msg,
				to = props.to,
			}
			else nil

		if props.compact then
			return ui.row {
				class = "pt-bar",
				align = "center",
				shrink = false,
				ui.text { headline, size = "small", tone = if state == "failed" or state == "unknown" then "warning" else "muted", truncate = true },
				ui.spacer(),
				if not props.hidden then ui.row {
					align = "center",
					gap = "small",
					shrink = false,
					play_pause_btn,
					step_back,
					scrub,
					step_fwd,
					ui.text { time_text, class = "pt-time", wrap = false },
					stop_btn,
				} else nil,
				hide_btn,
				detach_btn,
			}
		end

		return ui.column {
			class = "pt-card",
			grow = true,
			justify = "center",
			ui.row {
				align = "center",
				gap = "small",
				ui.icon {
					if playing then "audio-waveform" elseif state == "paused" then "pause" elseif state == "unknown" or state == "unavailable" then "unplug" else "audio-lines",
					size = "small",
					tone = if state == "failed" or state == "unknown" or state == "unavailable" then "warning" elseif active then "accent" else "muted",
				},
				ui.text { headline, weight = "semibold", truncate = true },
				ui.spacer(),
				ui.text { time_text, class = "pt-time", wrap = false },
			},
			if not props.hidden then ui.column {
				gap = "small",
				ui.row { align = "center", justify = "center", scrub },
				ui.row {
					align = "center",
					justify = "center",
					gap = "none",
					play_pause_btn,
					step_back,
					step_fwd,
					stop_btn,
				},
			} else nil,
			if hide_btn or detach_btn or close_btn then ui.row {
				align = "center",
				justify = "center",
				gap = "small",
				hide_btn,
				detach_btn,
				close_btn,
			} else nil,
		}
	end,
}
