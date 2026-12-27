-- The face of one of the crew. Its agent drew the object, three times: parts
-- round a head, a grid of pixels, and lines (components/crew-draft
-- checks them). The eyes are the app's and say how that one is, alike on every
-- face: shut while it rests, open at work, wide while it asks. Nothing moves.

export type Face = { name: string, color: string, round: string, pixel: string, line: string, eyes: string }

type Props = { face: Face, look: string?, state: string?, size: number? }

-- The square the round and line looks are drawn in, and the pixels in a row.
local SIDE, CELLS = 48, 12
local WHITE, PUPIL = "#ffffff", "#1b1b1e"

local COLORS: { [string]: { main: string, dark: string } } = {
	amber = { main = "#d08c0b", dark = "#96630a" },
	blue = { main = "#3b82f6", dark = "#1d4ed8" },
	green = { main = "#16a34a", dark = "#0f7435" },
	orange = { main = "#ea7a2f", dark = "#b4520f" },
	pink = { main = "#db4c8c", dark = "#a52a64" },
	red = { main = "#dc4a41", dark = "#a02a23" },
	teal = { main = "#0d9488", dark = "#0b665e" },
	violet = { main = "#8b5cf6", dark = "#6432d6" },
}

local function box(x: number, y: number, width: number, height: number, color: string, radius: number): any
	return ui.row { float = { left = x, top = y }, width = width, height = height, style = { background = color, radius = radius } }
end

-- "1 2 3;4 5 6", as `crew-draft` leaves a drawing.
local function numbers(text: string): { { number } }
	local lines: { { number } } = {}
	for line in string.gmatch(text, "[^;]+") do
		local found: { number } = {}
		for word in string.gmatch(line, "%S+") do
			table.insert(found, tonumber(word) or 0)
		end
		table.insert(lines, found)
	end
	return lines
end

local function eyes(parts: { any }, unit: number, state: string?, at: { number }, color: string, pupil: string?)
	local top = at[3]
	for index = 1, 2 do
		local x = at[index]
		if state == "asks" then
			table.insert(parts, box((x - 4) * unit, (top - 2) * unit, 8 * unit, 13 * unit, color, 4 * unit))
			if pupil then
				table.insert(parts, box((x - 2) * unit, top * unit, 4 * unit, 5 * unit, pupil, 2 * unit))
			end
		elseif state == "working" or state == "done" then
			table.insert(parts, box((x - 2.5) * unit, top * unit, 5 * unit, 9 * unit, color, 2.5 * unit))
		else
			table.insert(parts, box((x - 4) * unit, (top + 6) * unit, 8 * unit, 2.5 * unit, color, unit))
		end
	end
end

local function round(face: Face, state: string?, unit: number): { any }
	local color = (COLORS[face.color] or COLORS.blue).main
	local parts: { any } = {}
	for _, part in numbers(face.round) do
		table.insert(parts, box(part[1] * unit, part[2] * unit, part[3] * unit, part[4] * unit, color, part[5] * unit))
	end
	table.insert(parts, box(4 * unit, 11 * unit, 40 * unit, 35 * unit, color, 15 * unit))
	eyes(parts, unit, state, { 17, 31, 26 }, WHITE, PUPIL)
	return parts
end

local function pixel(face: Face, state: string?, cell: number): { any }
	local color = COLORS[face.color] or COLORS.blue
	local parts: { any } = {}
	local y, seen = 0, false
	for row in string.gmatch(face.pixel, "[^;]+") do
		-- The first row with eyes is the one a shut eye leaves out.
		local upper = not seen and string.find(row, "e", 1, true) ~= nil
		seen = seen or upper
		local x = 1
		while x <= #row do
			local kind = string.sub(row, x, x)
			local last = x
			while string.sub(row, last + 1, last + 1) == kind do
				last += 1
			end
			local fill: string? = nil
			if kind == "#" then
				fill = color.main
			elseif kind == "d" then
				fill = color.dark
			elseif kind == "e" then
				local open = state == "asks" or state == "working" or state == "done"
				fill = if not upper then WHITE elseif state == "asks" then PUPIL elseif open then WHITE else color.main
			end
			if fill then
				table.insert(parts, box((x - 1) * cell, y * cell, (last - x + 1) * cell, cell, fill, 0))
			end
			x = last + 1
		end
		y += 1
	end
	return parts
end

local function line(face: Face, state: string?, unit: number, size: number): { any }
	local color = (COLORS[face.color] or COLORS.blue).main
	local paths: { any } = {}
	for _, points in numbers(face.line) do
		for index, at in points do
			points[index] = at * unit
		end
		table.insert(paths, { points = points, color = color, stroke = math.max(1.5, 2.6 * unit), radius = 4 * unit })
	end
	local parts: { any } = { ui.row { float = { left = 0, top = 0 }, ui.paths { width = size, height = size, paths = paths } } }
	eyes(parts, unit, state, numbers(face.eyes)[1] or { 18, 30, 26 }, color)
	return parts
end

return component {
	title = "Crew Face",
	category = "Crew",
	icon = "smile",
	description = "One of the crew's faces in the look the user picked, whose eyes say how that one is.",
	when = "The Crew plugin's mods, wherever one of the crew is shown.",
	props = {
		["face"] = "a member as `crew/crew` has it: { name, color, round, pixel, line, eyes }",
		["look"] = "line (default) | round | pixel",
		["state"] = "asks | working | done | idle (default): how its chat stands",
		["size"] = "its side in pixels, 48 without it; a multiple of 12 keeps pixels even",
	},
	example = {
		face = {
			name = "Trips",
			color = "blue",
			round = "7 3 12 16 6;29 3 12 16 6",
			pixel = "....dddd....;....d..d....;.##########.;############;##d######d##;##d#e##e#d##;##d#e##e#d##;##d######d##;##d######d##;############;.##########.;..dd....dd..",
			line = "6 14 42 14 42 41 6 41 6 14;17 14 17 7 31 7 31 14;12 41 12 45;36 41 36 45",
			eyes = "18 30 25",
		},
		state = "working",
	},

	build = function(props: Props)
		local size = props.size or SIDE
		local face, state = props.face, props.state
		local parts: { any } = if props.look == "round"
			then round(face, state, size / SIDE)
			elseif props.look == "pixel" then pixel(face, state, size / CELLS)
			else line(face, state, size / SIDE, size)
		return ui.row { width = size, height = size, shrink = false, table.unpack(parts) }
	end,
}
