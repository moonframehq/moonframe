-- Each equal-area cell fills one rectangle. One batched paths element keeps
-- the portable preview independent of the host's native video feature.
local function preview(rows: any, width: number, height: number): Element?
	if type(rows) ~= "table" or #rows == 0 or #rows > 32 or type(rows[1]) ~= "table" then
		return nil
	end
	local count = #rows[1]
	if count == 0 or count * #rows > 480 then
		return nil
	end
	local paths: { Polyline } = {}
	local dx, dy = width / count, height / #rows
	for y = 1, #rows do
		local row = rows[y]
		if type(row) ~= "table" or #row ~= count then
			return nil
		end
		for x = 1, count do
			local color = row[x]
			if type(color) ~= "string" or #color ~= 7 or not string.match(color, "^#%x%x%x%x%x%x$") then
				return nil
			end
			local mid = (x - 0.5) * dx
			table.insert(paths, {
				color = color, stroke = dx + 0.5, points = { mid, (y - 1) * dy, mid, y * dy },
			})
		end
	end
	return ui.paths { paths = paths, width = width, height = height }
end

return component {
	title = "Instrument Frame",
	category = "Simple",
	icon = "monitor",
	description = "The monitor in Live Instruments, with a portable test card preview.",
	when = "Inside live-instruments.",
	props = {},
	example = { width = 280, preview = { { "#ffc093", "#9ccbc0", "#7897be" } } },

	build = function(props: any)
		local width = props.width or 280
		local height = math.floor(width * 9 / 16)
		local picture = props.video or preview(props.preview, width, height)
		return ui.column {
			width = width, height = height, shrink = false, align = "center", justify = "center",
			style = { background = "#0b0d10", clip = true, radius = 7 },
			picture or ui.text { "No frame available", style = { color = "#a1a9b6" } },
		}
	end,
}
