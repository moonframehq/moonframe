local instruments = use "live-instruments"
local segmented = use "segmented"

-- Two tiny color strips. Measure the same samples we show in the preview.
local strips: { [string]: { { number } } } = {
	Shore = { { 45, 76, 114 }, { 53, 114, 142 }, { 116, 175, 179 }, { 238, 228, 183 }, { 216, 147, 84 }, { 134, 77, 49 } },
	Night = { { 9, 13, 24 }, { 25, 30, 61 }, { 43, 63, 97 }, { 163, 106, 72 }, { 84, 39, 64 }, { 31, 18, 51 } },
}

local function measure(frame: string, gain: number)
	local strip = strips[frame]
	local preview, tones, waveform, scope = {}, {}, {}, {}
	for c = 1, 3 do
		tones[c] = table.create(16, 0)
		waveform[c] = { { low = {}, high = {} } }
	end
	local clipped, total = 0, 0
	for y = 1, 4 do
		local row = {}
		for x, sample in strip do
			local rgb = {}
			for c, code in sample do
				local value = math.min(255, math.round(code * gain * y / 4))
				rgb[c] = value
				tones[c][math.floor(value / 16) + 1] += 1
				local band = waveform[c][1]
				if y == 1 then band.low[x] = value / 255 end
				if y == 4 then band.high[x] = value / 255 end
			end
			local r, g, b = rgb[1], rgb[2], rgb[3]
			row[x] = string.format("#%02x%02x%02x", r, g, b)
			if math.max(r, g, b) == 255 then clipped += 1 end
			local luma = 0.2126 * r + 0.7152 * g + 0.0722 * b
			total += luma
			table.insert(scope, (b - luma) / (255 * 0.9278))
			table.insert(scope, (r - luma) / (255 * 0.7874))
		end
		preview[y] = row
	end
	local samples = #strip * #preview
	return {
		frame = if frame == "Shore" then 1 else 2, preview = preview, width = #strip, height = #preview,
		exposure = gain, samples = samples, clipped = clipped / samples, luma = total / (255 * samples),
		tones = tones, waveform = waveform, scope = scope,
	}
end

return mod<<any>> {
	tab = { title = "Exposure lab", icon = "scan", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		local state = previous or { frame = "Shore", queued = {} }
		state.gain = state.gain or {}
		return state
	end,
	update = function(state, msg)
		if msg.select then state.frame = msg.select
		elseif msg.instrument == "exposure" then state.gain[state.frame] = msg.value
		elseif msg.instrument == "parade" then state.parade = not state.parade
		elseif msg.instrument == "linear" then state.linear = not state.linear
		elseif msg.reset then state.gain[state.frame] = 1
		elseif msg.measured then state.width = msg.width
		elseif msg.queue then state.queued[state.frame] = not state.queued[state.frame] end
	end,
	view = function(state)
		local frame = state.frame
		local queue = 0
		for _, queued in state.queued do if queued then queue += 1 end end
		return ui.column { grow = true, style = { padding = 16 }, gap = "normal",
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
			segmented { selected = frame, options = { { label = "Shore" }, { label = "Night" } } },
			ui.row { align = "center", gap = "small", scroll = "x",
				ui.button { if state.queued[frame] then "Remove" else "Queue frame", msg = { queue = true } },
				ui.button { "Reset exposure", variant = "ghost", msg = { reset = true } }, ui.spacer(), ui.text { `{queue} queued` } },
			instruments {
				source = `{frame} · Demo strip`, width = (state.width or 720) - 32, controls = true,
				reading = measure(frame, state.gain[frame] or 1), parade = state.parade, linear = state.linear,
			},
		}
	end,
}
