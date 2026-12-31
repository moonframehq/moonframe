-- A window as a small picture: its boxes, scaled down, with text as bars. The
-- app makes it as data (`app:window-state` with `sketch`), so it is kept with
-- a version and follows the theme. It is one element however much it shows, as
-- a list may have dozens.

type Props = { sketch: any, width: number, height: number, icon: string?, state: string? }

-- A `#rrggbbaa` as it shows at `percent`.
local function faded(color: string, percent: number): string
	local alpha = tonumber(string.sub(color, 8, 9), 16) or 255
	return string.format("%s%02x", string.sub(color, 1, 7), math.floor(alpha * percent / 100 + 0.5))
end

-- A color as the app writes it: `accent/16`, `#rrggbbaa`, or two of those,
-- for light and dark.
local function paint(ink: string): any
	if string.sub(ink, 1, 1) ~= "#" then
		return ink
	end
	local colors, percent = string.match(ink, "^([^/]+)/?(%d*)$")
	local light, dark = string.match(colors or ink, "^(%S+)%s*(%S*)$")
	local shown = tonumber(percent) or 100
	light = faded(light or "#00000000", shown)
	return if dark and dark ~= "" then { light = light, dark = faded(dark, shown) } else light
end

-- `x,y,width,height,color` of each mark, as wide lines. The words too short to
-- see at this size are left out: there are the most of them.
local function drawn(sketch: any, scale: number): { any }
	local paths: { any } = {}
	for x, y, width, height, ink in string.gmatch(sketch.marks, "(%d+),(%d+),(%d+),(%d+),([^;]+)") do
		local wide, high = (tonumber(width) or 0) * scale, (tonumber(height) or 0) * scale
		if wide >= 3 or high >= 3 then
			local left, middle = (tonumber(x) or 0) * scale, (tonumber(y) or 0) * scale + high / 2
			table.insert(paths, { points = { left, middle, left + wide, middle }, stroke = math.max(high, 0.5), color = paint(ink :: string) })
		end
	end
	return paths
end

return component {
	title = "UI Sketch",
	category = "Simple",
	icon = "app-window",
	description = "A window as a small picture: its boxes, icons and colours, with text as bars.",
	when = "Simple's own components, for a version of a window or a saved UI.",
	props = {
		["sketch"] = "what `app:window-state` answered as `sketch`; without it, the `icon` alone",
		["width"] = "pixels",
		["height"] = "pixels",
		["icon"] = "stands for a window not pictured yet",
		["state"] = "`on` for the one shown now, `bare` without a border, inside a card that has one",
	},
	styles = {
		[".ui-sketch"] = { background = "background", border = "all", border_color = "border", radius = 7, clip = true },
		[".ui-sketch:on"] = { border_color = "accent" },
		[".ui-sketch:bare"] = { border = "none", radius = 0 },
	},
	example = {
		width = 176,
		height = 112,
		sketch = {
			width = 880,
			height = 560,
			marks = "28,30,230,16,foreground/85;28,80,824,70,accent/16;48,110,300,10,foreground/60;28,166,824,70,secondary;48,196,240,10,foreground/60",
		},
	},

	build = function(props: Props)
		local sketch = props.sketch
		local empty = type(sketch) ~= "table" or type(sketch.marks) ~= "string"
		local scale = if empty then 1 else props.width / sketch.width
		local block = not empty and sketch.block
		return ui.column {
			class = "ui-sketch",
			state = props.state,
			shrink = false,
			gap = "none",
			width = props.width,
			height = props.height,
			align = if empty then "center" else nil,
			justify = if empty then "center" else nil,
			-- Not `app-window`: `app-` names are an app's own icons, not Lucide's.
			if empty
				then ui.icon { name = (props.icon or "panels-top-left") :: any, tone = "muted" }
				else ui.paths { width = props.width, height = props.height, paths = drawn(sketch, scale) },
			block and ui.row {
				float = { left = block.x * scale - 8, top = block.y * scale - 8 },
				ui.icon { name = block.icon :: any, tone = "muted", style = { size = 16 } },
			},
		}
	end,
}
