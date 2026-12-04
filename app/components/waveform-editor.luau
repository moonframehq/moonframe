-- An Adobe Audition-style interactive audio waveform editor: overview minimap
-- strip, time ruler, multi-channel (mono/stereo) symmetric peak lanes, right
-- dB amplitude scale, live recording / punch-in overwrite colouring, playhead
-- cursor, click-to-seek, drag-to-select, wheel zoom/pan, and audio file drop.
-- Pairs directly with `app.audio` (`provider:audio`) and `transport-bar`.

type Channel = {
	name: string?,
	min: { number },
	max: { number },
	color: string?,
}

type Range = {
	start: number,
	["end"]: number,
}

type Props = {
	channels: { Channel }?,
	overview: { Channel }?,
	duration: number?,
	playhead: number?,
	selection: Range?,
	recording_range: Range?,
	recording: boolean?,
	view_start: number?,
	view_end: number?,
	show_overview: boolean?,
	show_ruler: boolean?,
	show_db_scale: boolean?,
	color: string?,
	recording_color: string?,
	height: number?,
	empty_title: string?,
	empty_hint: string?,
	seek: any,
	select: any,
	pan: any,
	zoom: any,
	drop: any,
	id: string?,
	to: string?,
}

type State = {
	dragging: boolean,
	drag_moved: boolean,
	anchor_x: number,
	anchor_sec: number,
	current_sec: number,
	panning: boolean,
}

local DB_GUTTER = 34
local OVERVIEW_HEIGHT = 26
local RULER_HEIGHT = 22
local DRAG_THRESHOLD_PX = 4
local DEFAULT_WAVE_COLOR = "#34d399"
local DEFAULT_RECORD_COLOR = "#f87171"

-- Formats seconds for ruler ticks, adding tenths when zoomed in closely.
local function format_tick(seconds: number, step: number): string
	local clamped = math.max(0, seconds)
	local mins = math.floor(clamped / 60)
	local rem = clamped - mins * 60
	if step < 1 then
		return string.format("%d:%04.1f", mins, rem)
	end
	return string.format("%d:%02d", mins, math.floor(rem + 0.5))
end

local TICK_STEPS: { number } = { 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300 }

local function pick_tick_step(span: number): number
	if span <= 0 then
		return 1
	end
	local target = span / 8
	for _, step in TICK_STEPS do
		if step >= target then
			return step
		end
	end
	return 600
end

local function merge_msg(base: any, extra: { [string]: any }): any
	local out: { [string]: any } = {}
	if type(base) == "table" then
		for k, v in base do
			out[k] = v
		end
	else
		out.msg = base
	end
	for k, v in extra do
		out[k] = v
	end
	return out
end

-- Extracts the sub-slice of `min_vals` / `max_vals` covering `[hl_start, hl_end]`
-- within `[view_start_sec, view_end_sec]`, returning the normalized viewport bounds
-- and sliced arrays so highlighted (recording / punch-in) audio draws cleanly
-- without any overlapping center hairline on untouched regions.
local function slice_highlight(
	min_vals: { number },
	max_vals: { number },
	view_start_sec: number,
	view_end_sec: number,
	hl: Range?
): (number?, number?, { number }?, { number }?)
	local count = math.min(#min_vals, #max_vals)
	if count < 2 or not hl or hl["end"] <= hl.start or view_end_sec <= view_start_sec then
		return nil, nil, nil, nil
	end
	if hl["end"] <= view_start_sec or hl.start >= view_end_sec then
		return nil, nil, nil, nil
	end
	local span = view_end_sec - view_start_sec
	local f0 = math.clamp((hl.start - view_start_sec) / span, 0, 1)
	local f1 = math.clamp((hl["end"] - view_start_sec) / span, 0, 1)
	if f1 <= f0 then
		return nil, nil, nil, nil
	end
	local i0 = math.clamp(math.floor(f0 * (count - 1)) + 1, 1, count)
	local i1 = math.clamp(math.ceil(f1 * (count - 1)) + 1, i0, count)
	if i1 - i0 < 1 then
		return nil, nil, nil, nil
	end
	local n = i1 - i0 + 1
	local s_min = table.create<<number>>(n)
	local s_max = table.create<<number>>(n)
	for k = 1, n do
		s_min[k] = min_vals[i0 + k - 1]
		s_max[k] = max_vals[i0 + k - 1]
	end
	local exact_f0 = (i0 - 1) / (count - 1)
	local exact_f1 = (i1 - 1) / (count - 1)
	return exact_f0, exact_f1, s_min, s_max
end

-- Builds one responsive GPU waveform canvas (upper + lower filled envelopes).
local function envelope_layers(
	min_vals: { number },
	max_vals: { number },
	color: string
): { Element }
	if #min_vals < 2 or #max_vals < 2 then
		return {}
	end
	return {
		ui.row {
			float = { left = -3.5, right = -3.5, top = -3.5, bottom = -3.5 },
			ui.line {
				points = max_vals,
				min = -1,
				max = 1,
				baseline = 0,
				area = true,
				stroke = 0.5,
				style = { color = color, background = color, border_color = "#00000000" },
			},
		},
		ui.row {
			float = { left = -3.5, right = -3.5, top = -3.5, bottom = -3.5 },
			ui.line {
				points = min_vals,
				min = -1,
				max = 1,
				baseline = 0,
				area = true,
				stroke = 0.5,
				style = { color = color, background = color, border_color = "#00000000" },
			},
		},
	}
end

-- Synthesizes a realistic demo speech waveform for previews.
local function sample_speech_peaks(count: number, seed: number): ({ number }, { number })
	local lo = table.create<<number>>(count)
	local hi = table.create<<number>>(count)
	for i = 1, count do
		local t = (i - 1) / math.max(count - 1, 1)
		-- Phrases separated by quiet pauses, matching real voice recordings.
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
		local syll = 0.45 + 0.55 * math.abs(math.sin(i * 0.37 + seed) * math.cos(i * 0.19 - seed * 0.5))
		local amp = math.clamp(phrase * syll, 0.008, 0.95)
		local asym = 0.88 + 0.12 * math.sin(i * 0.61 + seed)
		hi[i] = math.floor(amp * 1000) / 1000
		lo[i] = -math.floor(amp * asym * 1000) / 1000
	end
	return lo, hi
end

local EXAMPLE_L_MIN, EXAMPLE_L_MAX = sample_speech_peaks(140, 0.2)
local EXAMPLE_R_MIN, EXAMPLE_R_MAX = sample_speech_peaks(140, 1.4)

return component {
	title = "Waveform Editor",
	category = "Content",
	icon = "audio-waveform",
	description = "An Adobe Audition-style interactive audio waveform editor with overview minimap, time ruler, stereo/mono lanes, dB scale, playhead, click-to-seek, drag-to-select, recording overwrite colouring, zoom/pan, and file drop.",
	when = "Audio recording, voiceover capture, podcast editing, or sample trimming paired with `app.audio` (`provider:audio`) and `transport-bar`. For image/video colour exposure scopes use `waveform`; for compact chat voice notes use `audio-clip`.",
	props = {
		["channels"] = "list of { name?, min = { -1..0 }, max = { 0..1 }, color? } for the visible viewport (mono or stereo L/R)",
		["overview"] = "optional full-clip peak channels for the top minimap strip (defaults to `channels`)",
		["duration"] = "total audio length in seconds (default 0)",
		["playhead"] = "current playhead position in seconds (default 0)",
		["selection"] = "optional selected range { start, end } in seconds",
		["recording_range"] = "optional active recording / punch-in overwrite range { start, end } in seconds, drawn in `recording_color`",
		["recording"] = "true while actively recording",
		["view_start"] = "left edge of the zoomed viewport as a 0..1 fraction of `duration` (default 0)",
		["view_end"] = "right edge of the zoomed viewport as a 0..1 fraction of `duration` (default 1)",
		["show_overview"] = "show the top overview minimap strip (default true)",
		["show_ruler"] = "show the time ruler above the lanes (default true)",
		["show_db_scale"] = "show the right-hand dB scale gutter (-6, -∞, -6) (default true)",
		["color"] = "waveform fill colour (default #34d399)",
		["recording_color"] = "active recording / overwrite colour (default #f87171)",
		["height"] = "fixed height in pixels (default: fill parent via grow)",
		["empty_title"] = "headline shown when duration is 0 (default \"Press R to record\")",
		["empty_hint"] = "subtitle shown when duration is 0",
		["seek"] = "message sent on waveform click or ruler click, with `seconds`, `fraction`, and `clear_selection` added",
		["select"] = "message sent on drag-to-select, with `start`, `end`, and `phase` (move/up) added",
		["pan"] = "message sent on overview scrub or horizontal wheel, with `view_start` and `view_end` added",
		["zoom"] = "message sent on wheel zoom, with `factor` and `anchor` (0..1) added",
		["drop"] = "message sent when audio files are dropped onto the editor, with `paths` added",
		["id"] = "keeps drag state distinct when multiple editors live in one mod (default \"main\")",
		["to"] = "mod to send messages to, if not the drawing one",
	},
	styles = {
		[".waveform-editor"] = {
			background = "#141619",
			border = "all",
			border_color = "border",
			radius = 6,
			clip = true,
		},
		[".waveform-overview"] = {
			background = "#101215",
			border = "bottom",
			border_color = "#ffffff14",
			clip = true,
		},
		[".waveform-overview-shade"] = { background = "#00000066" },
		[".waveform-overview-window"] = {
			border = "all",
			border_color = "#ffffff55",
			radius = 2,
		},
		[".waveform-ruler"] = {
			background = "#17191d",
			border = "bottom",
			border_color = "#ffffff18",
			clip = true,
		},
		[".waveform-ruler-tick"] = { background = "#ffffff2e" },
		[".waveform-ruler-minor"] = { background = "#ffffff18" },
		[".waveform-ruler-label"] = { font = "mono", font_size = 10, color = "#9ca3af" },
		[".waveform-lane"] = {
			background = "#141619",
			border = "bottom",
			border_color = "#ffffff16",
			clip = true,
		},
		[".waveform-lane-last"] = { background = "#141619", clip = true },
		[".waveform-guide"] = { background = "#ffffff10" },
		[".waveform-center-line"] = { background = "#ffffff1c" },
		[".waveform-channel-tag"] = { font = "mono", font_size = 10, color = "#6b7280" },
		[".waveform-db-gutter"] = {
			background = "#17191d",
			border = "left",
			border_color = "#ffffff14",
		},
		[".waveform-db-label"] = { font = "mono", font_size = 9, color = "#6b7280" },
		[".waveform-selection"] = {
			background = "#38bdf824",
			border = "left",
			border_color = "#38bdf888",
		},
		[".waveform-selection-end"] = { background = "#38bdf888" },
		[".waveform-playhead"] = { background = "#ef4444" },
		[".waveform-playhead-cap"] = { background = "#ef4444", radius = 2 },
		[".waveform-empty-title"] = { size = "large", weight = "medium", color = "#e5e7eb" },
		[".waveform-empty-hint"] = { size = "small", color = "#9ca3af" },
	},
	example = {
		height = 280,
		duration = 8.368,
		playhead = 2.916,
		recording = true,
		recording_range = { start = 0, ["end"] = 2.916 },
		channels = {
			{ name = "L", min = EXAMPLE_L_MIN, max = EXAMPLE_L_MAX },
			{ name = "R", min = EXAMPLE_R_MIN, max = EXAMPLE_R_MAX },
		},
	},
	usage = [[local waveform_editor = use "waveform-editor"

-- `state.audio` is the private `{ event = "audio", ... }` snapshot sent by
-- `provider:audio` to mods listed in its `[settings] recorders`.
waveform_editor {
	channels = state.audio.waveform,
	overview = state.audio.overview,
	duration = state.audio.duration,
	playhead = state.audio.playhead,
	selection = state.audio.selection,
	recording_range = state.audio.recording_range,
	recording = state.audio.state == "recording",
	view_start = state.audio.view_start,
	view_end = state.audio.view_end,
	seek = "seek",
	select = "select",
	pan = "pan",
	zoom = "zoom",
	drop = "drop-wav",
}]],

	init = function(previous: State?): State
		return previous
			or {
				dragging = false,
				drag_moved = false,
				anchor_x = 0,
				anchor_sec = 0,
				current_sec = 0,
				panning = false,
			}
	end,

	update = function(state: State, msg: any, props: Props)
		if type(msg) ~= "table" then
			return nil
		end
		local duration = math.max(0, props.duration or 0)
		local v_start = math.clamp(props.view_start or 0, 0, 1)
		local v_end = math.clamp(props.view_end or 1, v_start, 1)
		local v_span = math.max(0.0001, v_end - v_start)
		local target = props.to or "parent"

		if msg.wf == "ruler" then
			if msg.phase == "down" and props.seek ~= nil and duration > 0 then
				local x = math.clamp(msg.x or 0, 0, 1)
				local frac = v_start + x * v_span
				local sec = frac * duration
				return state, {
					{
						to = target,
						msg = merge_msg(props.seek, {
							seconds = sec,
							fraction = frac,
							clear_selection = true,
						}),
					},
				}
			end
			return nil
		end

		if msg.wf == "overview" then
			if duration <= 0 then
				return nil
			end
			local x = math.clamp(msg.x or 0, 0, 1)
			if msg.phase == "down" then
				state.panning = true
			elseif msg.phase == "up" then
				state.panning = false
			end
			if msg.phase == "down" or (msg.phase == "move" and state.panning) then
				if v_span < 0.999 and props.pan ~= nil then
					local half = v_span * 0.5
					local ns = math.clamp(x - half, 0, 1 - v_span)
					return state, {
						{
							to = target,
							msg = merge_msg(props.pan, {
								view_start = ns,
								view_end = ns + v_span,
							}),
						},
					}
				elseif props.seek ~= nil then
					return state, {
						{
							to = target,
							msg = merge_msg(props.seek, {
								seconds = x * duration,
								fraction = x,
								clear_selection = false,
							}),
						},
					}
				end
			end
			return state
		end

		if msg.wf == "lanes" then
			if duration <= 0 then
				return nil
			end
			local x = math.clamp(msg.x or 0, 0, 1)
			local width = math.max(1, msg.width or 1)
			local frac = v_start + x * v_span
			local sec = frac * duration

			if msg.phase == "down" then
				state.dragging = true
				state.drag_moved = false
				state.anchor_x = x * width
				state.anchor_sec = sec
				state.current_sec = sec
				return state
			elseif msg.phase == "move" and state.dragging then
				local dist = math.abs(x * width - state.anchor_x)
				if dist >= DRAG_THRESHOLD_PX then
					state.drag_moved = true
				end
				state.current_sec = sec
				if state.drag_moved and props.select ~= nil then
					local lo = math.min(state.anchor_sec, sec)
					local hi = math.max(state.anchor_sec, sec)
					return state, {
						{
							to = target,
							msg = merge_msg(props.select, {
								start = lo,
								["end"] = hi,
								phase = "move",
							}),
						},
					}
				end
				return state
			elseif msg.phase == "up" and state.dragging then
				local moved = state.drag_moved
				local anchor = state.anchor_sec
				state.dragging = false
				state.drag_moved = false
				if moved and props.select ~= nil then
					local lo = math.min(anchor, sec)
					local hi = math.max(anchor, sec)
					return state, {
						{
							to = target,
							msg = merge_msg(props.select, {
								start = lo,
								["end"] = hi,
								phase = "up",
							}),
						},
					}
				elseif props.seek ~= nil then
					return state, {
						{
							to = target,
							msg = merge_msg(props.seek, {
								seconds = sec,
								fraction = frac,
								clear_selection = false,
							}),
						},
					}
				end
				return state
			end
			return nil
		end

		if msg.wf == "wheel" then
			if duration <= 0 then
				return nil
			end
			local dx = msg.dx or 0
			local dy = msg.dy or 0
			if math.abs(dx) > math.abs(dy) and props.pan ~= nil and v_span < 0.999 then
				local shift = (-dx / math.max(1, msg.width or 600)) * v_span
				local ns = math.clamp(v_start + shift, 0, 1 - v_span)
				return state, {
					{
						to = target,
						msg = merge_msg(props.pan, {
							view_start = ns,
							view_end = ns + v_span,
						}),
					},
				}
			elseif dy ~= 0 and props.zoom ~= nil then
				local factor = if dy < 0 then 0.85 else 1.18
				local x = math.clamp(msg.x or 0.5, 0, 1)
				local anchor = v_start + x * v_span
				return state, {
					{
						to = target,
						msg = merge_msg(props.zoom, {
							factor = factor,
							anchor = anchor,
						}),
					},
				}
			end
		end
		return nil
	end,

	build = function(props: Props, kept: any)
		local state: State = kept
			or {
				dragging = false,
				drag_moved = false,
				anchor_x = 0,
				anchor_sec = 0,
				current_sec = 0,
				panning = false,
			}

		local channels: { Channel } = props.channels or {}
		local duration = math.max(0, props.duration or 0)
		local playhead = math.clamp(props.playhead or 0, 0, math.max(duration, 0.0001))
		local v_start = math.clamp(props.view_start or 0, 0, 1)
		local v_end = math.clamp(props.view_end or 1, v_start, 1)
		if v_end <= v_start then
			v_start, v_end = 0, 1
		end
		local v_span = v_end - v_start
		local v_start_sec = v_start * duration
		local v_end_sec = v_end * duration
		local v_span_sec = math.max(0.0001, v_end_sec - v_start_sec)

		local wave_color = props.color or DEFAULT_WAVE_COLOR
		local rec_color = props.recording_color or DEFAULT_RECORD_COLOR
		local show_db = props.show_db_scale ~= false
		local show_overview = props.show_overview ~= false
		local show_ruler = props.show_ruler ~= false

		local has_audio = duration > 0
			and #channels > 0
			and channels[1].max ~= nil
			and #channels[1].max >= 2

		-- Active selection: live drag overrides committed selection smoothly.
		local active_sel: Range? = props.selection
		if state.dragging and state.drag_moved then
			active_sel = {
				start = math.min(state.anchor_sec, state.current_sec),
				["end"] = math.max(state.anchor_sec, state.current_sec),
			}
		end

		local playhead_view_frac: number? = nil
		if duration > 0 then
			local f = (playhead - v_start_sec) / v_span_sec
			if f >= 0 and f <= 1 then
				playhead_view_frac = f
			end
		end

		-- 1. Top overview minimap strip
		local overview_row: Element? = nil
		if show_overview then
			local ov_channels = props.overview or channels
			local ov_layers: { Element } = {}
			if has_audio and #ov_channels > 0 then
				local first = ov_channels[1]
				for _, el in envelope_layers(first.min, first.max, first.color or wave_color) do
					table.insert(ov_layers, el)
				end
				local hf0, hf1, r_min, r_max =
					slice_highlight(first.min, first.max, 0, duration, props.recording_range)
				if hf0 and hf1 and r_min and r_max then
					table.insert(ov_layers, ui.row {
						area = { left = hf0, top = 0, width = hf1 - hf0, height = 1 },
						style = { background = "#101215", clip = true },
						table.unpack(envelope_layers(r_min, r_max, rec_color)),
					})
				end
			else
				table.insert(ov_layers, ui.row {
					class = "waveform-center-line",
					area = { left = 0, top = 0.5, width = 1 },
					height = 1,
				})
			end

			if has_audio and (v_start > 0.001 or v_end < 0.999) then
				if v_start > 0 then
					table.insert(ov_layers, ui.row {
						class = "waveform-overview-shade",
						area = { left = 0, top = 0, width = v_start, height = 1 },
					})
				end
				if v_end < 1 then
					table.insert(ov_layers, ui.row {
						class = "waveform-overview-shade",
						area = { left = v_end, top = 0, width = 1 - v_end, height = 1 },
					})
				end
				table.insert(ov_layers, ui.row {
					class = "waveform-overview-window",
					area = { left = v_start, top = 0, width = v_span, height = 1 },
				})
			end

			if has_audio and duration > 0 then
				local pf = math.clamp(playhead / duration, 0, 1)
				table.insert(ov_layers, ui.row {
					class = "waveform-playhead",
					area = { left = pf, top = 0, height = 1 },
					width = 1.5,
				})
			end

			overview_row = ui.row {
				class = "waveform-overview",
				height = OVERVIEW_HEIGHT,
				shrink = false,
				ui.row {
					grow = true,
					height = OVERVIEW_HEIGHT,
					pointer = if has_audio and (props.pan ~= nil or props.seek ~= nil)
						then { wf = "overview" }
						else nil,
					cursor = if has_audio and (props.pan ~= nil or props.seek ~= nil) then "pointer" else nil,
					table.unpack(ov_layers),
				},
				show_db and ui.row {
					class = "waveform-db-gutter",
					width = DB_GUTTER,
					height = OVERVIEW_HEIGHT,
					shrink = false,
				},
			}
		end

		-- 2. Time ruler
		local ruler_row: Element? = nil
		if show_ruler then
			local ruler_marks: { Element } = {}
			local span_for_ticks = if duration > 0 then v_span_sec else 8
			local start_for_ticks = if duration > 0 then v_start_sec else 0
			local end_for_ticks = start_for_ticks + span_for_ticks
			local step = pick_tick_step(span_for_ticks)
			local first_tick = math.ceil(start_for_ticks / step) * step
			local tick_sec = first_tick
			local safety = 0
			while tick_sec <= end_for_ticks + step * 0.001 and safety < 40 do
				safety += 1
				local frac = (tick_sec - start_for_ticks) / span_for_ticks
				if frac >= -0.001 and frac <= 1.001 then
					local clamped = math.clamp(frac, 0, 1)
					table.insert(ruler_marks, ui.row {
						class = "waveform-ruler-tick",
						area = { left = clamped, top = 0.55, height = 0.45 },
						width = 1,
					})
					if clamped < 0.94 then
						table.insert(ruler_marks, ui.row {
							area = { left = clamped, top = 0 },
							style = { padding = { left = 3, top = 2 } },
							ui.text {
								format_tick(tick_sec, step),
								class = "waveform-ruler-label",
								wrap = false,
							},
						})
					end
				end
				-- Minor ticks between major ticks
				for sub = 1, 3 do
					local sub_sec = tick_sec + step * (sub / 4)
					local sub_frac = (sub_sec - start_for_ticks) / span_for_ticks
					if sub_frac > 0 and sub_frac < 1 then
						table.insert(ruler_marks, ui.row {
							class = "waveform-ruler-minor",
							area = { left = sub_frac, top = 0.72, height = 0.28 },
							width = 1,
						})
					end
				end
				tick_sec += step
			end

			if playhead_view_frac ~= nil then
				table.insert(ruler_marks, ui.row {
					area = { left = playhead_view_frac, top = 0, height = 1 },
					width = 0,
					ui.row {
						class = "waveform-playhead-cap",
						float = { left = -4, bottom = 0 },
						width = 8,
						height = 5,
					},
				})
			end

			ruler_row = ui.row {
				class = "waveform-ruler",
				height = RULER_HEIGHT,
				shrink = false,
				ui.row {
					grow = true,
					height = RULER_HEIGHT,
					pointer = if has_audio and props.seek ~= nil then { wf = "ruler" } else nil,
					cursor = if has_audio and props.seek ~= nil then "pointer" else nil,
					table.unpack(ruler_marks),
				},
				show_db and ui.row {
					class = "waveform-db-gutter",
					width = DB_GUTTER,
					height = RULER_HEIGHT,
					align = "center",
					justify = "center",
					shrink = false,
					ui.text { "dB", class = "waveform-db-label", wrap = false },
				},
			}
		end

		-- 3. Multi-channel waveform lanes
		local lane_list: { Channel } = if has_audio
			then channels
			else { { name = "L", min = {}, max = {} }, { name = "R", min = {}, max = {} } }

		local lane_rows: { Element } = {}
		for idx, ch in lane_list do
			local is_last = idx == #lane_list
			local ch_layers: { Element } = {
				-- Subtle -6 dB guides and center -∞ line
				ui.row { class = "waveform-guide", area = { left = 0, top = 0.25, width = 1 }, height = 1 },
				ui.row { class = "waveform-center-line", area = { left = 0, top = 0.5, width = 1 }, height = 1 },
				ui.row { class = "waveform-guide", area = { left = 0, top = 0.75, width = 1 }, height = 1 },
			}

			if has_audio then
				for _, el in envelope_layers(ch.min, ch.max, ch.color or wave_color) do
					table.insert(ch_layers, el)
				end
				local hf0, hf1, r_min, r_max =
					slice_highlight(ch.min, ch.max, v_start_sec, v_end_sec, props.recording_range)
				if hf0 and hf1 and r_min and r_max then
					local rec_children: { Element } = {
						ui.row { class = "waveform-guide", area = { left = 0, top = 0.25, width = 1 }, height = 1 },
						ui.row { class = "waveform-center-line", area = { left = 0, top = 0.5, width = 1 }, height = 1 },
						ui.row { class = "waveform-guide", area = { left = 0, top = 0.75, width = 1 }, height = 1 },
					}
					for _, el in envelope_layers(r_min, r_max, rec_color) do
						table.insert(rec_children, el)
					end
					table.insert(ch_layers, ui.row {
						area = { left = hf0, top = 0, width = hf1 - hf0, height = 1 },
						style = { background = "#141619", clip = true },
						table.unpack(rec_children),
					})
				end
			end

			if ch.name then
				table.insert(ch_layers, ui.row {
					float = { left = 6, top = 4 },
					ui.text { ch.name, class = "waveform-channel-tag", wrap = false },
				})
			end

			lane_rows[idx] = ui.row {
				class = if is_last then "waveform-lane-last" else "waveform-lane",
				grow = true,
				ui.row {
					grow = true,
					table.unpack(ch_layers),
				},
				show_db and ui.column {
					class = "waveform-db-gutter",
					width = DB_GUTTER,
					shrink = false,
					justify = "between",
					align = "center",
					style = { padding = { 10, 0 } },
					ui.text { "-6", class = "waveform-db-label", wrap = false },
					ui.text { "-∞", class = "waveform-db-label", wrap = false },
					ui.text { "-6", class = "waveform-db-label", wrap = false },
				},
			}
		end

		-- Shared selection & playhead overlays spanning all channel lanes
		local overlays: { Element } = {}
		if has_audio and active_sel and active_sel["end"] > active_sel.start then
			local sel_s = math.clamp((active_sel.start - v_start_sec) / v_span_sec, 0, 1)
			local sel_e = math.clamp((active_sel["end"] - v_start_sec) / v_span_sec, 0, 1)
			if sel_e > sel_s then
				table.insert(overlays, ui.row {
					class = "waveform-selection",
					area = { left = sel_s, top = 0, width = sel_e - sel_s, height = 1 },
				})
				table.insert(overlays, ui.row {
					class = "waveform-selection-end",
					area = { left = sel_e, top = 0, height = 1 },
					width = 1,
				})
			end
		end
		if has_audio and playhead_view_frac ~= nil then
			table.insert(overlays, ui.row {
				class = "waveform-playhead",
				area = { left = playhead_view_frac, top = 0, height = 1 },
				width = 1.5,
			})
		end

		local empty_overlay: Element? = nil
		if not has_audio then
			empty_overlay = ui.column {
				float = "fill",
				align = "center",
				justify = "center",
				gap = "small",
				style = { padding = 20 },
				ui.text { props.empty_title or "Press R to record", class = "waveform-empty-title" },
				ui.text {
					props.empty_hint
						or "Space plays. Drag to select, then R records over the selection. Drop a WAV to open it.",
					class = "waveform-empty-hint",
				},
			}
		end

		local interactive = has_audio and (props.seek ~= nil or props.select ~= nil)
		local lanes_area = ui.column {
			grow = true,
			ui.column {
				grow = true,
				gap = "none",
				table.unpack(lane_rows),
			},
			-- Overlay + pointer/wheel capture area aligned with the waveform (excluding dB gutter)
			ui.row {
				float = {
					left = 0,
					top = 0,
					bottom = 0,
					right = if show_db then DB_GUTTER else 0,
				},
				pointer = if interactive then { wf = "lanes" } else nil,
				wheel = if has_audio and (props.zoom ~= nil or props.pan ~= nil) then { wf = "wheel" } else nil,
				cursor = if interactive then "crosshair" else nil,
				table.unpack(overlays),
			},
			empty_overlay,
		}

		return ui.column {
			class = "waveform-editor",
			grow = props.height == nil,
			height = props.height,
			drop = props.drop,
			to = props.to,
			overview_row,
			ruler_row,
			lanes_area,
		}
	end,
}
