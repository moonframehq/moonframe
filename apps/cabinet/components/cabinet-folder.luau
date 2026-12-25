-- Browser and inspector both resolve artwork relative to mods/<name>/.
-- With ready cover paths (props.covers) the folder shows up to three framed
-- previews on its face; `frac` (0..1, a scrub) shows one cover at a time.
local MAX_COVERS = 3

return component {
	title = "Cabinet Folder",
	category = "Data",
	icon = "folder",
	description = "Blue folder artwork with optional living cover previews.",
	when = "A directory appears in Cabinet.",
	props = {
		width = "Width in points",
		covers = "array of ready absolute image cache paths (optional)",
		frac = "scrub position 0..1 choosing one cover (optional)",
	},
	example = { width = 96 },
	build = function(props: any)
		local width = props.width or 96
		local height = math.round(width * 0.8)
		local art = ui.image {
			src = "../../art/folder.svg", width = width, height = height, fit = "contain",
		}
		local covers = props.covers
		if not covers or #covers == 0 or width < 48 then
			return art
		end
		local n = math.min(#covers, MAX_COVERS)
		local cards: { Child } = {}
		local function card(index: number, x: number, y: number, w: number, h: number)
			return ui.column {
				area = { left = x, top = y, width = w, height = h },
				ui.image { src = tostring(covers[index]), fit = "cover", width = width * w, height = height * h, style = { radius = 3 } },
			}
		end
		if props.frac ~= nil and #covers > 1 then
			local i = math.max(1, math.min(#covers, math.floor(props.frac * #covers) + 1))
			table.insert(cards, card(i, 0.2, 0.3, 0.6, 0.55))
		else
			-- Back to front: the front card is lowest and widest.
			for k = n, 1, -1 do
				local depth = n - k
				table.insert(cards, card(k, 0.25 - depth * 0.03, 0.22 + depth * 0.07, 0.5 + depth * 0.06, 0.5))
			end
		end
		return ui.column { width = width, height = height, gap = "none", art, table.unpack(cards) }
	end,
}
