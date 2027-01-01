-- Stateless. The caller owns the recipe, image grants and every write.
local viewer = use "image-viewer"
local video = use "video-viewer"
local slider = use "slider"

local films = {
	{ id = "portra", name = "Portra 400", kind = "Colour negative" },
	{ id = "velvia", name = "Velvia 100", kind = "Colour slide" },
	{ id = "trix", name = "Tri-X 400", kind = "Black & white" },
}

local function chip(label: string, msg: any, active: boolean?, disabled: boolean?)
	return ui.button { label, msg = msg, small = true, disabled = disabled, variant = if active then "primary" else "ghost" }
end

local function section(label: string)
	return ui.row { border = "top", style = { padding = { 10, 0, 0, 0 } }, shrink = false,
		ui.text { label, weight = "semibold" } }
end

local function histogram(bins: any): Element?
	if not bins then return nil end
	local bars: { any } = {}
	for _, height in bins do
		table.insert(bars, ui.column { grow = true, height = math.max(1, height), style = { background = "accent/60" } })
	end
	return ui.row { align = "end", gap = "none", height = 42, shrink = false, table.unpack(bars) }
end

local function inspector(p: any)
	local recipe = p.recipe
	local width = if p.narrow then 174 else 224
	local locked = p.locked or p.photo.readonly
	local rows: { any } = {}
	for i, stock in films do
		local active = stock.id == recipe.stock
		table.insert(rows, ui.row {
			style = { padding = 6, radius = 8, background = if active then "accent/15" else "background" },
			align = "center", gap = "small", shrink = false, msg = { stock = stock.id },
			ui.image { src = p.photo.swatches[i], width = if p.narrow then 40 else 68, height = 44, fit = "cover" },
			ui.column {
				grow = true, gap = "none",
				ui.text { stock.name, weight = "medium", size = "small" },
				ui.text { stock.kind, size = "small", tone = "muted" },
			},
			active and ui.icon { "check", size = "small" },
		})
	end
	local function adjust(label: string, key: string, min: number, max: number, default: number, unit: string?, fine: boolean?)
		return slider { label = label, width = width, min = min, max = max, step = if fine then 0.1 else 1,
			decimals = if fine then 1 else 0, unit = unit, value = recipe[key] or default, default = default,
			change = { adjust = key }, disabled = locked }
	end
	local notes = p.photo.notes or {}
	local crop = recipe.crop or { 0, 0, 1, 1 }
	return ui.column {
		width = width + 32, shrink = false, scroll = "y", style = { padding = 16, gap = 12 }, border = "left",
		ui.row { align = "center", shrink = false,
			ui.text { "Film stock", weight = "semibold" }, ui.spacer(),
			chip("Reset", "reset", false, locked) },
		ui.column { style = { gap = 3 }, shrink = false, table.unpack(rows) },
		histogram(p.photo.histogram),
		adjust("Exposure", "exposure", -3, 3, 0, " EV", true),
		adjust("Contrast", "contrast", -50, 50, 0),
		adjust("Grain", "grain", 0, 100, 20, "%"),
		ui.row { gap = "none", shrink = false,
			chip("Daylight", { adjust = "tungsten", value = false }, not recipe.tungsten),
			chip("Tungsten", { adjust = "tungsten", value = true }, recipe.tungsten) },
		if recipe.stock == "portra" then ui.row { gap = "none", shrink = false,
			chip("Endura", { adjust = "paper", value = "endura" }, recipe.paper == "endura"),
			chip("Crystal", { adjust = "paper", value = "crystal" }, recipe.paper == "crystal") } else nil,
		section("Development"),
		adjust("Push / pull", "push", -2, 3, 0, " stops", true),
		adjust("Diffusion", "diffusion", 0, 100, 0, "%"),
		adjust("Halation", "halo", 0, 100, 0, "%"),
		adjust("Radius", "radius", 1, 200, 35, " µm"),
		chip("Reseed grain", { adjust = "seed", value = ((recipe.seed or 17) + 1) % 2147483647 }),
		section("Crop"),
		ui.row { shrink = false, gap = "none",
			chip("Full", { aspect = 0 }, crop[3] == 1 and crop[4] == 1),
			chip("1:1", { aspect = 1 }), chip("4:5", { aspect = 0.8 }), chip("3:2", { aspect = 1.5 }) },
		if crop[3] < 1 then slider { label = "Horizontal", width = width, min = 0, max = 100, step = 1,
			value = math.round(crop[1] / (1 - crop[3]) * 100), default = 50, change = { anchor = "x" } } else nil,
		if crop[4] < 1 then slider { label = "Vertical", width = width, min = 0, max = 100, step = 1,
			value = math.round(crop[2] / (1 - crop[4]) * 100), default = 50, change = { anchor = "y" } } else nil,
		if p.video and p.photo.ring then chip("Thirds grid", "guides", p.guides) else nil,
		section("Versions"),
		ui.row { shrink = false, gap = "none",
			chip("Duplicate", { action = "variant", new = true }),
			chip(`Next ({notes.variants or 0})`, { action = "variant", new = false }, false, (notes.variants or 0) < 2) },
		section("Organize"),
		ui.input { id = "lab-album", value = p.album or "", placeholder = "Album", change = { field = "album" } },
		ui.input { id = "lab-tags", value = p.tags or "", placeholder = "Tags", change = { field = "tags" } },
		chip("Save details", { rating = notes.rating or 0 }),
		section("Recipe review"),
		ui.input { id = "lab-changes", value = p.changes or "", placeholder = 'Paste JSON changes', change = { field = "changes" } },
		chip("Preview changes", "review", false, locked or not p.changes or p.changes == ""),
		section("Export"),
		ui.row { shrink = false, gap = "none",
			chip("sRGB", { adjust = "space", value = "srgb" }, recipe.space ~= "p3"),
			chip("Display P3", { adjust = "space", value = "p3" }, recipe.space == "p3") },
		chip(if p.metadata then "Recipe included" else "Include recipe", "metadata", p.metadata),
		ui.text { "Film profiles adapted from Spektrafilm by Andrea Volpato · CC BY-SA 4.0",
			tone = "muted", size = "small", wrap = true },
		ui.text { "github.com/andreavolpato/spektrafilm", tone = "muted", size = "small", wrap = true },
		chip("Profile credits and license", { action = "credits" }),
	}
end

local function rating(value: number)
	local stars: { any } = {}
	for i = 1, 5 do
		table.insert(stars, ui.row { msg = { rating = if value == i then 0 else i }, style = { padding = 3 },
			ui.icon { name = "star", size = "small", tone = if value >= i then "accent" else "muted" } })
	end
	return ui.row { gap = "none", shrink = false, table.unpack(stars) }
end

return component {
	title = "Photo editor", category = "Simple", icon = "aperture",
	description = "A film inspector and a synchronised pair of photo viewers.",
	when = "Supply preview paths and a recipe. Handle adjustments, ratings and actions in the owner.",
	props = { photo = "developed preview, original and stock samples", recipe = "editable settings" },
	example = {},
	build = function(p: any)
		local photo = p.photo
		if not photo then return ui.column {} end
		local guides: { any } = {}
		if p.guides then
			for i = 1, 2 do
				table.insert(guides, { x = i / 3, y = 0, width = 0.001, height = 1, color = "#ffffff88" })
				table.insert(guides, { x = 0, y = i / 3, width = 1, height = 0.001, color = "#ffffff88" })
			end
		end
		local function picture(before: boolean)
			if not before and p.video and photo.ring and not p.split and not p.loupe then
				return video { id = "lab-video", source = photo.ring, still = true, guides = guides, color = "linear-p3", controls = true,
					zoom = p.zoom, center = p.center, change = "view", stats = false, probed = "probe" }
			end
			return viewer { id = if before then "lab-original" else "lab", controls = true,
				src = if before then photo.original else photo.preview, zoom = p.zoom, center = p.center, change = "view" }
		end
		return ui.row { grow = true, gap = "none",
			ui.column { grow = true, gap = "none",
				ui.row { grow = true, gap = "small",
					if p.split then picture(true) else nil, picture(p.original == true and not p.split),
					if p.loupe and photo.loupe then ui.column {
						float = { right = 12, bottom = 48 }, style = { padding = 4, background = "background", radius = 6 },
						msg = "loupe", ui.image { src = photo.loupe, width = 420, height = 320, fit = "contain" } } else nil,
				},
				ui.row { padding = "small", border = "top", shrink = false, align = "center",
					rating((photo.notes and photo.notes.rating) or 0),
					ui.spacer(),
					ui.text { p.probe or (if p.split then "Original  /  Developed" elseif p.original then "Original"
						elseif p.developing then "Developing…" else `{photo.width} × {photo.height}`), size = "small", tone = "muted" },
					chip("Loupe", "loupe", p.loupe),
				},
			},
			inspector(p),
		}
	end,
}
