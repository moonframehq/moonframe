-- The small picture on an example's card, drawn from data so it follows the
-- theme: boxes, a road and its stops, a word large enough to read. The boxes are
-- one text, `x,y,width,height,color` of each, as a publish of the `chat`
-- provider holds only so many values.

type Word = { x: number, y: number, width: number, text: string, tone: string?, center: boolean?, large: boolean? }
type Picture = {
	width: number,
	height: number,
	marks: string,
	lines: { any }?,
	dots: { { x: number, y: number, color: string } }?,
	words: { Word }?,
}
type Props = { picture: Picture }

-- How wide a stop is drawn.
local DOT = 11
-- The corners of the card it tops (components/example-gallery), inside its line.
local CARD = 9

local function boxes(picture: Picture): { any }
	local out: { any } = {}
	for left, top, wide, high, color in string.gmatch(picture.marks, "(%d+),(%d+),(%d+),(%d+),([^;]+)") do
		local x, y = tonumber(left) or 0, tonumber(top) or 0
		-- Not past a picture cut to a smaller card, whose corner it has.
		local width, height = math.min(tonumber(wide) or 0, picture.width - x), tonumber(high) or 0
		if width <= 0 then
			continue
		end
		-- What fills the picture has the card's own corners, at the top.
		local corner: any = math.min(height / 2, 4)
		if height >= picture.height then
			corner = { if x == 0 then CARD else 0, if x + width >= picture.width then CARD else 0, 0, 0 }
		end
		table.insert(out, ui.row {
			width = width,
			height = height,
			float = { left = x, top = y },
			style = { background = color, radius = corner } :: any,
		})
	end
	return out
end

return component {
	title = "Example Picture",
	category = "Simple",
	icon = "image",
	description = "What an example's window looks like, small.",
	when = "`example-gallery` draws it.",
	props = {
		["picture"] = "an example's `picture`: { width, height, marks }, `marks` a `x,y,width,height,color;` for each box, and { points, color, stroke } `lines`, { x, y, color } `dots`, { x, y, width, text, tone?, center?, large? } `words`, all in its pixels",
	},
	example = {
		picture = {
			width = 206,
			height = 104,
			marks = "0,0,206,104,secondary/60;28,62,46,16,success/50;80,62,46,16,muted-foreground/20;132,62,46,16,muted-foreground/20",
			words = { { x = 0, y = 28, width = 206, text = "fuimos", center = true, large = true } },
		},
	},

	build = function(props: Props)
		local picture = props.picture
		local over = boxes(picture)
		if picture.lines then
			table.insert(over, ui.row { float = "fill", ui.paths { width = picture.width, height = picture.height, paths = picture.lines } })
		end
		local dots: { any } = picture.dots or {}
		for _, dot in dots do
			table.insert(over, ui.row {
				width = DOT,
				height = DOT,
				float = { left = dot.x - DOT / 2, top = dot.y - DOT / 2 } :: any,
				style = { background = dot.color, radius = DOT } :: any,
			})
		end
		local words: { any } = picture.words or {}
		for _, word in words do
			table.insert(over, ui.row {
				width = word.width,
				float = { left = word.x, top = word.y } :: any,
				justify = if word.center then "center" else "start",
				ui.text { word.text, size = if word.large then "large" else "normal", weight = "semibold", tone = word.tone :: any },
			})
		end
		return ui.column {
			width = picture.width,
			height = picture.height,
			shrink = false,
			gap = "none",
			style = { clip = true },
			table.unpack(over),
		}
	end,
}
