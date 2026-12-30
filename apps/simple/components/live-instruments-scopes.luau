-- Validate and bound each instrument separately. A missing waveform must
-- neither invent a zero trace nor hide a perfectly good histogram.
local histogram = use "histogram"
local vectorscope = use "vectorscope"
local waveform = use "waveform"

local COLORS = { "#f4656b", "#43ce91", "#5799ff" }

local function series(input: any, limit: number, low: number, high: number): { number }?
	if type(input) ~= "table" or #input == 0 or #input > limit then
		return nil
	end
	local values = table.create<<number>>(#input)
	for i = 1, #input do
		local value = input[i]
		if type(value) ~= "number" or not (value >= low and value <= high) then
			return nil
		end
		values[i] = value
	end
	return values
end

local function tones(input: any, width: number, linear: boolean): Element?
	if type(input) ~= "table" then
		return nil
	end
	local channels = {}
	local length = nil
	for i, color in COLORS do
		local values = series(input[i], 256, 0, 1e12)
		if not values or #values < 2 or (length and #values ~= length) then
			return nil
		end
		length = #values
		channels[i] = { color = color, values = values }
	end
	return histogram { channels = channels, width = width, height = 100, log = not linear }
end

local function wave(input: any, width: number, parade: boolean): Element?
	if type(input) ~= "table" then
		return nil
	end
	local channels = {}
	local length = nil
	for i, color in COLORS do
		local slices = input[i]
		if type(slices) ~= "table" or #slices < 1 or #slices > 8 then
			return nil
		end
		local bands = {}
		for j = 1, #slices do
			local band = slices[j]
			if type(band) ~= "table" then
				return nil
			end
			local low = series(band.low, 128, 0, 1)
			local high = series(band.high, 128, 0, 1)
			if not low or not high or #low ~= #high or (length and #low ~= length) then
				return nil
			end
			length = #low
			for x = 1, #low do
				if low[x] > high[x] then
					return nil
				end
			end
			bands[j] = { low = low, high = high }
		end
		channels[i] = { color = color .. "b0", bands = bands }
	end
	return waveform { channels = channels, width = width, height = 132, parade = parade }
end

local function panel(title: string, body: Element?, toggle: Element?): Element
	return ui.column {
		class = "instruments-panel", shrink = false,
		ui.row {
			align = "center",
			ui.text { title, weight = "medium", size = "small" },
			ui.spacer(),
			toggle,
		},
		body or ui.text { "No readings", tone = "muted", size = "small" },
	}
end

return component {
	title = "Instrument Scopes",
	category = "Simple",
	icon = "activity",
	description = "RGB waveforms, tone counts and a Rec. 709 vectorscope for Live Instruments.",
	when = "Inside live-instruments.",
	props = {},
	example = {},
	styles = {
		[".instruments-panel"] = { background = "muted-foreground/6", radius = 10, padding = 10, gap = 8 },
	},

	build = function(props: any)
		local data = props.reading or {}
		local width = (props.width or 300) - 20
		local points = series(data.scope, 960, -1, 1)
		local function option(label: string, event: string): Element
			if not props.controls then
				return ui.text { label, tone = "muted", size = "small" }
			end
			return ui.button { label, small = true, variant = "ghost", icon = "repeat", msg = { instrument = event } }
		end
		local vectors = if points and #points % 2 == 0
			then ui.row { justify = "center", vectorscope { points = points, size = math.min(width, 168) } }
			else nil
		return ui.column {
			width = width + 20, shrink = false, gap = "small",
			panel("Waveform", wave(data.waveform, width, props.parade == true),
				option(if props.parade then "Parade" else "Overlay", "parade")),
			panel("Histogram", tones(data.tones, width, props.linear == true),
				option(if props.linear then "Linear" else "Log", "linear")),
			panel("Vectorscope", vectors, ui.text { "Cb / Cr", tone = "muted", size = "small" }),
		}
	end,
}
