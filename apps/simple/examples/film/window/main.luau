-- Editorial film review workshop example: frame-accurate stepping, speed,
-- In/Out beat loops, A/B cut comparison, and frame-pinned review notes.
-- Runs fully self-contained and confined so anyone can try it immediately.

local icon_button = use "icon-button"
local segmented = use "segmented"

-- 1: single-cut review workshop. 2: adds A/B Compare and In/Out beat loop marks.
local STEP = 2

local FPS = 24
local DURATION = 184 -- 3:04 at 24 fps
local RATES = { 0.5, 1, 1.5, 2 }

type Beat = {
	id: string,
	label: string,
	from: number,
	to: number,
	caption: string,
	palette: { string },
}

type Note = {
	id: string,
	at: number,
	frame: number,
	timecode: string,
	beat: string,
	text: string,
	resolved: boolean,
}

type State = {
	tab: string,
	cut: string,
	at: number,
	playing: boolean,
	rate_index: number,
	looping: boolean,
	loop_in: number?,
	loop_out: number?,
	muted: boolean,
	compare: boolean,
	adding_note: boolean,
	note_draft: string,
	beat_title: string,
	beat_from: string,
	beats: { Beat },
	notes: { Note },
	next_id: number,
}

local DEFAULT_BEATS: { Beat } = {
	{
		id = "b01",
		label = "B01 · Opening wide",
		from = 12,
		to = 34,
		caption = "Rain on the glass, slow push toward the doorway.",
		palette = { "#0f172a", "#1e3a5f", "#38bdf8" },
	},
	{
		id = "b02",
		label = "B02 · The embrace",
		from = 44 + 7 / FPS,
		to = 68,
		caption = "Hold on the close two-shot before cutting to the reaction.",
		palette = { "#1c1917", "#7c2d12", "#f59e0b" },
	},
	{
		id = "b03",
		label = "B03 · Pull back",
		from = 78.5,
		to = 112,
		caption = "Dolly back through the hallway; room tone drops under dialogue.",
		palette = { "#18181b", "#3f3f46", "#a78bfa" },
	},
	{
		id = "b04",
		label = "B04 · Streetlamp",
		from = 136,
		to = 178,
		caption = "Final sodium-vapor wide shot as the credits roll in.",
		palette = { "#0c0a09", "#451a03", "#fbbf24" },
	},
}

local DEFAULT_NOTES: { Note } = {
	{
		id = "n1",
		at = 44 + 7 / FPS,
		frame = 1063,
		timecode = "0:44:07",
		beat = "B02 · The embrace",
		text = "Hold 6 frames longer before cutting to the reaction shot.",
		resolved = false,
	},
	{
		id = "n2",
		at = 12 + 4 / FPS,
		frame = 292,
		timecode = "0:12:04",
		beat = "B01 · Opening wide",
		text = "Warm up the key light on the doorway by half a stop.",
		resolved = false,
	},
	{
		id = "n3",
		at = 78.5,
		frame = 1884,
		timecode = "1:18:12",
		beat = "B03 · Pull back",
		text = "Drop room tone 3 dB under the last line.",
		resolved = true,
	},
}

local function frame_of(seconds: number): number
	return math.max(0, math.floor(seconds * FPS + 1e-6))
end

local function smpte(seconds: number): string
	local total_frames = frame_of(seconds)
	local frames = total_frames % FPS
	local secs = (total_frames // FPS) % 60
	local mins = total_frames // (FPS * 60)
	return string.format("%d:%02d:%02d", mins, secs, frames)
end

local function clock(seconds: number): string
	local whole = math.max(0, math.floor(seconds + 0.001))
	return string.format("%d:%02d", whole // 60, whole % 60)
end

local function active_beat(beats: { Beat }, at: number): Beat?
	local found: Beat? = nil
	for _, beat in beats do
		if at >= beat.from - 0.05 and at <= beat.to + 0.05 then
			found = beat
		end
	end
	return found
end

local function rate_label(rate: number): string
	if math.abs(rate - math.floor(rate)) < 0.01 then
		return `{math.floor(rate)}×`
	end
	return string.format("%.1f×", rate)
end

local function scene_frame(cut_label: string, at: number, beat: Beat?, playing: boolean, compare_side: boolean)
	local palette = if beat then beat.palette else { "#111827", "#1f2937", "#60a5fa" }
	local bg = if compare_side then "#18181b" else palette[1]
	local mid = if compare_side then "#334155" else palette[2]
	local glow = if compare_side then "#94a3b8" else palette[3]
	local title = if beat then beat.label else "Whole cut"
	local caption = if beat then beat.caption else "Scrub or pick a beat marker below to inspect a scene."
	local frame = frame_of(at)
	return ui.column {
		grow = true,
		gap = "small",
		padding = "normal",
		style = { background = bg, radius = 10, border = "all" } :: any,
		ui.row {
			align = "center",
			gap = "small",
			ui.badge { cut_label, tone = if compare_side then "muted" else "accent" },
			ui.text { `{smpte(at)} · Frame {frame}`, size = "small", style = { font = "mono", color = "#e5e7eb" } :: any },
			ui.spacer(),
			ui.badge { if playing then "Playing" else "Paused", tone = if playing then "success" else "muted" },
		},
		ui.column {
			grow = true,
			align = "center",
			justify = "center",
			gap = "small",
			padding = "large",
			style = { background = mid, radius = 8 } :: any,
			ui.row {
				align = "center",
				gap = "small",
				ui.icon { if compare_side then "columns-2" else "clapperboard", style = { color = glow } :: any },
				ui.text { title, size = "large", weight = "semibold", style = { color = "#f8fafc" } :: any },
			},
			ui.text { caption, size = "small", wrap = true, style = { color = "#cbd5e1" } :: any },
			if compare_side
				then ui.text { "Previous cut reference frame (6 frames tighter out-point)", size = "small", style = { color = "#94a3b8" } :: any }
				else false,
		},
	}
end

local function watch_view(state: State)
	local beat = active_beat(state.beats, state.at)
	local rate = RATES[state.rate_index] or 1
	local frame = frame_of(state.at)
	local progress = math.clamp(state.at / DURATION, 0, 1)
	local cut_label = if state.cut == "cut-04" then "Cut 04" else "Cut 05"

	local stage: any
	if STEP >= 2 and state.compare then
		stage = ui.row {
			grow = true,
			gap = "small",
			scene_frame("Cut 04 · Reference", state.at, beat, state.playing, true),
			scene_frame("Cut 05 · Active", state.at, beat, state.playing, false),
		}
	else
		stage = scene_frame(`{cut_label} · 24 fps`, state.at, beat, state.playing, false)
	end

	local beat_buttons: { any } = {
		ui.button {
			"Whole cut",
			small = true,
			variant = if beat == nil then "primary" else "ghost",
			msg = { jump = 0 },
		},
	}
	for _, item in state.beats do
		local chosen = beat ~= nil and beat.id == item.id
		table.insert(beat_buttons, ui.button {
			`{item.label} ({clock(item.from)})`,
			small = true,
			variant = if chosen then "primary" else "outline",
			msg = { jump = item.from, beat = item.id },
		})
	end

	local loop_text = if state.loop_in and state.loop_out
		then `{clock(state.loop_in)}–{clock(state.loop_out)}`
		else "Off"

	return ui.column {
		grow = true,
		gap = "small",
		padding = "normal",
		stage,
		ui.column {
			gap = "small",
			padding = "small",
			shrink = false,
			style = { background = "card", radius = 8, border = "all" },
			ui.progress { value = progress, tone = "accent" },
			ui.row {
				align = "center",
				gap = "small",
				icon_button { icon = "chevrons-left", size = "small", tooltip = "Back 10 frames", msg = { step = -10 } },
				icon_button { icon = "chevron-left", size = "small", tooltip = "Previous frame", msg = { step = -1 } },
				ui.button {
					if state.playing then "Pause" else "Play",
					icon = if state.playing then "pause" else "play",
					small = true,
					variant = "primary",
					msg = "toggle_play",
				},
				icon_button { icon = "chevron-right", size = "small", tooltip = "Next frame", msg = { step = 1 } },
				icon_button { icon = "chevrons-right", size = "small", tooltip = "Forward 10 frames", msg = { step = 10 } },
				ui.text { `{smpte(state.at)} / {smpte(DURATION)}`, size = "small", style = { font = "mono" } },
				ui.text { `{FPS} fps · Frame {frame}`, size = "small", tone = "muted", style = { font = "mono" } },
				ui.spacer(),
				ui.button { rate_label(rate), small = true, variant = "outline", tooltip = "Cycle playback speed", msg = "cycle_rate" },
				ui.button {
					if state.looping then `Loop {loop_text}` else "Loop",
					icon = "repeat",
					small = true,
					variant = if state.looping then "primary" else "ghost",
					msg = "toggle_loop",
				},
				icon_button {
					icon = if state.muted then "volume-x" else "volume-2",
					size = "small",
					tooltip = if state.muted then "Unmute" else "Mute",
					active = state.muted,
					msg = "toggle_mute",
				},
				if STEP >= 2
					then ui.button {
						"Compare",
						icon = "columns-2",
						small = true,
						variant = if state.compare then "primary" else "outline",
						msg = "toggle_compare",
					}
					else false,
				ui.button {
					"Comment",
					icon = "message-circle",
					small = true,
					variant = if state.adding_note then "primary" else "outline",
					msg = "toggle_note",
				},
			},
			if state.adding_note
				then ui.row {
					align = "center",
					gap = "small",
					ui.text { `Note at {smpte(state.at)}`, size = "small", tone = "accent", style = { font = "mono" } },
					ui.input {
						id = "film-note-draft",
						value = state.note_draft,
						placeholder = "Write an editorial note for this frame…",
						change = "note_draft",
						submit = "save_note",
						grow = true,
					},
					ui.button { "Save note", small = true, variant = "primary", disabled = state.note_draft == "", msg = "save_note" },
				}
				else false,
			ui.row {
				align = "center",
				gap = "small",
				wrap = true,
				table.unpack(beat_buttons),
				ui.spacer(),
				if STEP >= 2 then ui.button { "In", small = true, variant = "ghost", msg = "mark_in" } else false,
				if STEP >= 2 then ui.button { "Out", small = true, variant = "ghost", msg = "mark_out" } else false,
			},
		},
	}
end

local function beats_view(state: State)
	local rows: { any } = {}
	for _, beat in state.beats do
		table.insert(rows, ui.row {
			align = "center",
			gap = "small",
			padding = "small",
			style = { background = "card", radius = 8, border = "all" },
			ui.icon { "bookmark", tone = "accent" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { beat.label, weight = "medium" },
				ui.text { `{clock(beat.from)} – {clock(beat.to)} · {beat.caption}`, size = "small", tone = "muted", wrap = true },
			},
			ui.button { "Jump", small = true, variant = "outline", msg = { jump_watch = beat.from } },
			ui.button { icon = "trash-2", small = true, variant = "ghost", tooltip = "Remove beat", msg = { remove_beat = beat.id } },
		})
	end
	return ui.column {
		grow = true,
		gap = "small",
		padding = "normal",
		scroll = "y",
		ui.row {
			align = "center",
			gap = "small",
			shrink = false,
			ui.input {
				id = "film-beat-title",
				value = state.beat_title,
				placeholder = "Beat label (e.g. B05 · Credits)",
				change = "beat_title",
				submit = "add_beat",
				grow = true,
			},
			ui.input {
				id = "film-beat-from",
				width = 84,
				value = state.beat_from,
				placeholder = "Sec (95)",
				change = "beat_from",
				submit = "add_beat",
			},
			ui.button { "Add beat", icon = "plus", small = true, variant = "primary", disabled = state.beat_title == "", msg = "add_beat" },
		},
		ui.column { gap = "small", table.unpack(rows) },
	}
end

local function comments_view(state: State)
	local rows: { any } = {}
	for _, note in state.notes do
		table.insert(rows, ui.row {
			align = "center",
			gap = "small",
			padding = "small",
			style = { background = "card", radius = 8, border = "all" },
			ui.icon { if note.resolved then "check" else "message-circle", tone = if note.resolved then "success" else "accent" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { note.text, weight = "medium", wrap = true },
				ui.text { `{note.timecode} · Frame {note.frame} · {note.beat}`, size = "small", tone = "muted", style = { font = "mono" } },
			},
			ui.badge { if note.resolved then "Resolved" else "Open", tone = if note.resolved then "success" else "warning" },
			ui.button { "Go to frame", small = true, variant = "ghost", msg = { jump_watch = note.at } },
			ui.button {
				if note.resolved then "Reopen" else "Resolve",
				small = true,
				variant = "outline",
				msg = { toggle_resolved = note.id },
			},
		})
	end
	return ui.column {
		grow = true,
		gap = "small",
		padding = "normal",
		scroll = "y",
		ui.row {
			align = "center",
			gap = "small",
			shrink = false,
			ui.input {
				id = "film-comments-draft",
				value = state.note_draft,
				placeholder = `Add a note at {smpte(state.at)} (Frame {frame_of(state.at)})…`,
				change = "note_draft",
				submit = "save_note",
				grow = true,
			},
			ui.button { "Add note", icon = "plus", small = true, variant = "primary", disabled = state.note_draft == "", msg = "save_note" },
		},
		ui.column { gap = "small", table.unpack(rows) },
	}
end

return mod<<State>> {
	tab = { title = "Film Workshop", icon = "clapperboard", props = { chat = "right", width = 360 } },
	agents = true,

	init = function(previous: any): State
		if type(previous) == "table" and type(previous.beats) == "table" then
			return previous
		end
		return {
			tab = "watch",
			cut = "cut-05",
			at = 44 + 7 / FPS,
			playing = false,
			rate_index = 2,
			looping = false,
			loop_in = 44 + 7 / FPS,
			loop_out = 68,
			muted = false,
			compare = false,
			adding_note = false,
			note_draft = "",
			beat_title = "",
			beat_from = "",
			beats = table.clone(DEFAULT_BEATS),
			notes = table.clone(DEFAULT_NOTES),
			next_id = 10,
		}
	end,

	update = function(state: State, msg: any)
		local event = if type(msg) == "table" then msg else {}
		local what = event.msg or msg
		if what == "toggle_play" then
			state.playing = not state.playing
		elseif what == "cycle_rate" then
			state.rate_index = (state.rate_index % #RATES) + 1
		elseif what == "toggle_loop" then
			state.looping = not state.looping
		elseif what == "toggle_mute" then
			state.muted = not state.muted
		elseif what == "toggle_compare" then
			state.compare = not state.compare
		elseif what == "toggle_note" then
			state.adding_note = not state.adding_note
		elseif what == "mark_in" then
			state.loop_in = state.at
			if state.loop_out and state.loop_out <= state.at then
				state.loop_out = math.min(DURATION, state.at + 8)
			end
			state.looping = true
		elseif what == "mark_out" then
			state.loop_out = math.max((state.loop_in or 0) + 1, state.at)
			state.looping = true
		elseif what == "note_draft" then
			state.note_draft = event.value or ""
		elseif what == "save_note" then
			local text = string.match(state.note_draft, "^%s*(.-)%s*$") or ""
			if text == "" then
				return state
			end
			state.next_id += 1
			local beat = active_beat(state.beats, state.at)
			local notes = table.clone(state.notes)
			table.insert(notes, 1, {
				id = `n{state.next_id}`,
				at = state.at,
				frame = frame_of(state.at),
				timecode = smpte(state.at),
				beat = if beat then beat.label else "Whole cut",
				text = text,
				resolved = false,
			})
			state.notes = notes
			state.note_draft = ""
			state.adding_note = false
		elseif what == "beat_title" then
			state.beat_title = event.value or ""
		elseif what == "beat_from" then
			state.beat_from = event.value or ""
		elseif what == "add_beat" then
			local title = string.match(state.beat_title, "^%s*(.-)%s*$") or ""
			if title == "" then
				return state
			end
			local from = math.clamp(tonumber(state.beat_from) or state.at, 0, DURATION)
			state.next_id += 1
			local beats = table.clone(state.beats)
			table.insert(beats, {
				id = `b{state.next_id}`,
				label = title,
				from = from,
				to = math.min(DURATION, from + 18),
				caption = "Custom editorial beat marker.",
				palette = { "#111827", "#1e3a5f", "#38bdf8" },
			})
			state.beats = beats
			state.beat_title = ""
			state.beat_from = ""
		elseif type(event.step) == "number" then
			state.playing = false
			local delta = if event.step >= 0 then math.floor(event.step + 0.5) else math.ceil(event.step - 0.5)
			local next_frame = math.clamp(frame_of(state.at) + delta, 0, DURATION * FPS)
			state.at = next_frame / FPS
		elseif type(event.jump) == "number" then
			state.at = math.clamp(event.jump, 0, DURATION)
		elseif type(event.jump_watch) == "number" then
			state.at = math.clamp(event.jump_watch, 0, DURATION)
			state.tab = "watch"
		elseif type(event.tab) == "string" then
			state.tab = event.tab
		elseif type(event.cut) == "string" then
			state.cut = event.cut
		elseif type(event.remove_beat) == "string" then
			local kept: { Beat } = {}
			for _, item in state.beats do
				if item.id ~= event.remove_beat then
					table.insert(kept, item)
				end
			end
			state.beats = kept
		elseif type(event.toggle_resolved) == "string" then
			local updated: { Note } = {}
			for _, item in state.notes do
				if item.id == event.toggle_resolved then
					local copy = table.clone(item)
					copy.resolved = not copy.resolved
					table.insert(updated, copy)
				else
					table.insert(updated, item)
				end
			end
			state.notes = updated
		end
		return state
	end,

	view = function(state: State)
		local beat = active_beat(state.beats, state.at)
		local open_notes = 0
		for _, note in state.notes do
			if not note.resolved then
				open_notes += 1
			end
		end
		local pin_text = if beat
			then `{if state.cut == "cut-04" then "Cut 04" else "Cut 05"} · {smpte(state.at)} · {beat.label}`
			else `{if state.cut == "cut-04" then "Cut 04" else "Cut 05"} · {smpte(state.at)}`

		local body: any
		if state.tab == "beats" then
			body = beats_view(state)
		elseif state.tab == "comments" then
			body = comments_view(state)
		else
			body = watch_view(state)
		end

		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				align = "center",
				gap = "small",
				padding = "normal",
				border = "bottom",
				shrink = false,
				ui.icon { "clapperboard", tone = "accent" },
				ui.text { "JD · Film", weight = "semibold" },
				segmented {
					small = true,
					selected = state.cut,
					event = "cut",
					options = {
						{ id = "cut-05", label = "Cut 05" },
						{ id = "cut-04", label = "Cut 04" },
					},
				},
				ui.badge { pin_text, tone = "accent" },
				ui.spacer(),
				segmented {
					small = true,
					selected = state.tab,
					event = "tab",
					options = {
						{ id = "watch", label = "Watch" },
						{ id = "beats", label = `Beats ({#state.beats})` },
						{ id = "comments", label = `Comments ({open_notes} open)` },
					},
				},
			},
			body,
		}
	end,
}
