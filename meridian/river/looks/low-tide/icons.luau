-- Drawn on a 56 by 50 grid, so the same icon works on the desktop and in rows.
local ink = "#1c1a17"

local function poly(points, fill: string?, open: boolean?)
	return { kind = "poly", points = points, fill = fill, stroke = ink, stroke_width = 1.6, open = open }
end

local function rect(x, y, width, height, fill, radius: number?, bare: boolean?)
	return { kind = "rect", x = x, y = y, width = width, height = height, fill = fill, radius = radius,
		stroke = if bare then nil else ink, stroke_width = 1.6 }
end

local function dot(x, y, r, fill, bare: boolean?)
	return { kind = "ellipse", x = x - r, y = y - r, width = r * 2, height = r * 2, fill = fill,
		stroke = if bare then nil else ink, stroke_width = 1.4 }
end

local art = {
	disk = {
		poly({ 4, 28, 28, 16, 54, 26, 54, 38, 30, 50, 4, 40 }, "#5d6d76"),
		poly({ 4, 28, 28, 16, 54, 26, 30, 38 }, "#a9bac2"),
		{ kind = "ellipse", x = 18, y = 21, width = 22, height = 10, fill = "#e6edef", stroke = ink, stroke_width = 1.3 },
		dot(48, 37, 1.8, "#7dff8a", true),
	},
	folder = {
		poly({ 3, 10, 20, 10, 25, 16, 49, 16, 49, 44, 3, 44 }, "#f5b82e"),
		poly({ 3, 44, 11, 23, 56, 23, 48, 44 }, "#ffd978"),
	},
	note = {
		poly({ 12, 4, 34, 4, 44, 14, 44, 48, 12, 48 }, "#fffdf5"),
		poly({ 34, 4, 34, 14, 44, 14 }, "#d9d3c4"),
		rect(17, 20, 21, 2.6, "#2f6f8f", 0, true),
		rect(17, 26, 17, 2.6, "#2f6f8f", 0, true),
		rect(17, 32, 21, 2.6, "#2f6f8f", 0, true),
		rect(17, 38, 12, 2.6, "#e4502e", 0, true),
	},
	tape = {
		rect(4, 10, 48, 34, "#33434a", 4),
		rect(9, 15, 38, 17, "#f1e8d2", 0, true),
		dot(19, 24, 5, "#33434a", true),
		dot(37, 24, 5, "#33434a", true),
		poly({ 14, 44, 17, 37, 39, 37, 42, 44 }, "#e4502e"),
	},
	picture = {
		rect(5, 7, 46, 38, "#f4e6c9", 2),
		dot(37, 20, 7, "#f04a23", true),
		{ kind = "poly", points = { 6, 38, 14, 27, 21, 32, 30, 26, 40, 33, 50, 30, 50, 44, 6, 44 }, fill = "#12477f" },
		{ kind = "poly", points = { 6, 42, 16, 35, 27, 40, 38, 36, 50, 40, 50, 44, 6, 44 }, fill = "#5c9dbf" },
		{ kind = "rect", x = 5, y = 7, width = 46, height = 38, radius = 2, stroke = ink, stroke_width = 1.6 },
	},
	terminal = {
		rect(4, 8, 48, 37, "#12343b", 4),
		{ kind = "poly", points = { 12, 18, 19, 25, 12, 32 }, stroke = "#ffd24a", stroke_width = 3, open = true },
		rect(23, 31, 13, 3, "#f1ede3", 0, true),
	},
}

local function scaled(list, scale: number)
	local out = {}
	for i, item in list do
		local copy = table.clone(item)
		for _, key in { "x", "y", "width", "height", "radius" } do
			if copy[key] then copy[key] *= scale end
		end
		if copy.points then
			copy.points = table.clone(copy.points)
			for j, n in copy.points do
				copy.points[j] = n * scale
			end
		end
		copy.stroke_width = math.max(0.8, (copy.stroke_width or 1) * scale)
		out[i] = copy
	end
	return out
end

return function(name: string, x: number, y: number, scale: number?)
	local list = art[name] or art.note
	return { x = x, y = y, if scale then scaled(list, scale) else list }
end
