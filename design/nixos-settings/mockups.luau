-- Mockups for a NixOS Settings app in the spirit of macOS System Settings,
-- starting with the Desktop & Dock page that today lives in the dock's own
-- Quickshell window (~/.config/quickshell/penso-dock/DockSettings.qml).
-- Values are the user's real dock settings (~/.config/penso-floating/settings.json).

local slider = use "slider"
local switch = use "switch"
local segmented = use "segmented"
local search = use "search-field"
local choice_cards = use "choice-cards"
local swatches = use "swatches"
local dropdown = use "dropdown"
local settings_page = use "settings-page"
local nav_buttons = use "nav-buttons"

local function loose(list: { any }): { any }
	return list
end

------------------------------------------------------------------------
-- Demo data: the dock as configured today

local DOCK = { size = 36, magnification = 169, opacity = 83, theme = "custom", indicator = "rails", position = "bottom" }

local PINNED = loose {
	{ icon = "folder", grad = "160deg, #60a5fa, #2563eb" },
	{ icon = "layout-grid", grad = "160deg, #a78bfa, #6d28d9" },
	{ icon = "globe", grad = "160deg, #fbbf24, #ea580c" },
	{ icon = "terminal", grad = "160deg, #475569, #0f172a", running = true },
	{ icon = "flame", grad = "160deg, #fb923c, #c2410c", running = true },
	{ icon = "message-circle", grad = "160deg, #60a5fa, #1d4ed8", running = true },
	{ icon = "hard-drive", grad = "160deg, #94a3b8, #475569" },
	{ icon = "type", grad = "160deg, #f472b6, #be185d" },
	{ icon = "activity", grad = "160deg, #34d399, #047857" },
	{ icon = "server", grad = "160deg, #22d3ee, #0e7490" },
	{ icon = "moon", grad = "160deg, #818cf8, #3730a3", running = true },
}

-- Sidebar categories, macOS style: a coloured rounded tile per page.
local CATEGORIES = loose {
	{ group = 1, id = "wifi", label = "Wi-Fi", icon = "wifi", color = "#3b82f6" },
	{ group = 1, id = "bluetooth", label = "Bluetooth", icon = "bluetooth", color = "#3b82f6" },
	{ group = 1, id = "network", label = "Network", icon = "globe", color = "#3b82f6" },
	{ group = 1, id = "tailscale", label = "Tailscale", icon = "shield", color = "#334155" },
	{ group = 2, id = "notifications", label = "Notifications", icon = "bell", color = "#ef4444" },
	{ group = 2, id = "sound", label = "Sound", icon = "volume-2", color = "#ec4899" },
	{ group = 2, id = "focus", label = "Focus", icon = "moon", color = "#6366f1" },
	{ group = 3, id = "general", label = "General", icon = "settings", color = "#6b7280" },
	{ group = 3, id = "appearance", label = "Appearance", icon = "palette", color = "#4b5563" },
	{ group = 3, id = "dock", label = "Desktop & Dock", icon = "panel-bottom", color = "#4b5563" },
	{ group = 3, id = "displays", label = "Displays", icon = "monitor", color = "#3b82f6" },
	{ group = 3, id = "wallpaper", label = "Wallpaper", icon = "image", color = "#06b6d4" },
	{ group = 3, id = "corners", label = "Hot Corners", icon = "square-dashed", color = "#8b5cf6" },
	{ group = 4, id = "keyboard", label = "Keyboard", icon = "keyboard", color = "#6b7280" },
	{ group = 4, id = "trackpad", label = "Trackpad", icon = "mouse-pointer-2", color = "#6b7280" },
	{ group = 4, id = "power", label = "Battery & Power", icon = "battery", color = "#22c55e" },
	{ group = 4, id = "privacy", label = "Privacy & Security", icon = "lock", color = "#3b82f6" },
	{ group = 5, id = "nixos", label = "NixOS", icon = "snowflake", color = "#5277c3" },
	{ group = 5, id = "updates", label = "Software Update", icon = "refresh-cw", color = "#6b7280" },
}

------------------------------------------------------------------------
-- Pieces

-- A rounded colour tile with a white glyph: the macOS sidebar icon.
local function tile(icon: string, color: string, size: number?)
	local s = size or 22
	return ui.row {
		width = s, height = s, align = "center", justify = "center", shrink = false,
		style = { background = color, radius = math.floor(s * 0.27) },
		ui.icon { icon, style = { color = "#ffffff", size = math.floor(s * 0.6) } },
	}
end

-- One inset group: rows on a card, hairlines between them.
local function group(rows: { any })
	local children = {}
	for i, row in rows do
		if i > 1 then
			table.insert(children, ui.row { height = 1, style = { background = "border", margin = { x = 12 } } })
		end
		table.insert(children, row)
	end
	return ui.column {
		gap = "none",
		style = { background = "card", radius = 10, border = true, border_color = "border" },
		table.unpack(children),
	}
end

-- A label on the left, its control on the right, macOS row height.
local function row(label: string, control: any, detail: string?)
	return ui.row {
		align = "center", gap = "normal", style = { padding = { 9, 14 } },
		ui.column { gap = "none", grow = true,
			ui.text { label },
			detail and ui.text { detail, size = "small", tone = "muted" } or nil,
		},
		control,
	}
end

local function heading(text: string)
	return ui.text { text, weight = "semibold", style = { margin = { top = 6, x = 4 } } }
end

-- A macOS slider: small and large glyphs at the ends of the track.
local function ranged(value: number, min: number, max: number, left: string, right: string)
	return ui.row { align = "center", gap = "small",
		ui.text { left, size = "small", tone = "muted" },
		slider { value = value, min = min, max = max, width = 200 },
		ui.text { right, size = "small", tone = "muted" },
	}
end

-- The dock itself, drawn small: a shelf of app tiles with running rails.
local function dock_preview(scale: number?, glass: boolean?)
	local s = scale or 30
	local icons = {}
	for _, app in PINNED do
		table.insert(icons, ui.column { gap = "none", align = "center", style = { gap = 3 },
			ui.row {
				width = s, height = s, align = "center", justify = "center",
				style = { gradient = app.gradient or app.grad, radius = math.floor(s * 0.24) },
				ui.icon { app.icon, style = { color = "#ffffff", size = math.floor(s * 0.5) } },
			},
			ui.row { width = math.floor(s * 0.5), height = 3,
				style = { background = app.running and "accent" or "#00000000", radius = 2 } },
		})
	end
	return ui.row { justify = "center",
		ui.row {
			hug = true, align = "end", gap = "small",
			style = { padding = { 7, 10, 4, 10 }, radius = 16,
				background = glass and "card/70" or "sidebar",
				border = true, border_color = "border", shadow = "0 6px 16px -4px #00000040, 0 1px 3px #0000001a",
			},
			table.unpack(icons),
		},
	}
end

-- The macOS sidebar: traffic-light room, search, account card, groups.
local function mac_sidebar(selected: string)
	local children = {
		ui.row { height = 28 },
		search { id = "mockup-settings-search", placeholder = "Search", icon = true, grow = true },
		ui.row { align = "center", gap = "normal", style = { padding = { 10, 6 } },
			ui.row { width = 36, height = 36, align = "center", justify = "center",
				style = { gradient = "160deg, #7eb8ff, #5277c3", radius = 18 },
				ui.icon { "snowflake", style = { color = "#ffffff", size = 20 } } },
			ui.column { gap = "none",
				ui.text { "penso", weight = "semibold" },
				ui.text { "NixOS 26.05 · quattro", size = "small", tone = "muted" },
			},
		},
	}
	local last = 0
	for _, c in CATEGORIES do
		if c.group ~= last then
			table.insert(children, ui.row { height = 8 })
			last = c.group
		end
		table.insert(children, ui.row {
			align = "center", gap = "small", selected = c.id == selected,
			style = c.id == selected
					and { padding = { 4, 6 }, radius = 6, background = "accent", color = "#ffffff" }
				or { padding = { 4, 6 }, radius = 6 },
			tile(c.icon, c.color, 20),
			ui.text { c.label, style = c.id == selected and { color = "#ffffff" } or nil },
		})
	end
	return ui.column {
		width = 230, gap = "none", surface = "sidebar", border = "right", scroll = true,
		style = { padding = { 0, 10, 10, 10 }, gap = 1 },
		table.unpack(children),
	}
end

local function mac_header(title: string)
	return ui.row { align = "center", gap = "small", style = { padding = { 10, 16 } }, border = "bottom",
		nav_buttons { can_back = true, can_forward = false },
		ui.text { title, weight = "semibold", size = "large" },
	}
end

------------------------------------------------------------------------
-- A. Now: the dock's own window, as it draws today

local function now_view()
	local function btn(label: string, on: boolean?)
		return ui.row { grow = true, ui.button { label, variant = on and "primary" or "outline" } }
	end
	return ui.column { gap = "normal", padding = "large", scroll = true,
		ui.text { "Dock Settings", size = "title", weight = "semibold" },
		ui.text { "Changes preview live and save automatically.", size = "small", tone = "muted" },
		ui.text { "Theme", weight = "semibold" },
		ui.row { gap = "small", btn "Desktop", btn "Glass", btn "Minimal", btn "Raised" },
		ui.text { "Custom · Presets follow your desktop colors. Fine-tune them below.", size = "small", tone = "muted" },
		slider { label = "Dock size", value = DOCK.size, min = 24, max = 72, unit = " px", width = 420 },
		slider { label = "Magnification", value = DOCK.magnification, min = 100, max = 200, unit = "%", width = 420 },
		slider { label = "Background opacity", value = DOCK.opacity, min = 0, max = 100, unit = "%", width = 420 },
		ui.row { gap = "small", align = "center",
			ui.row { width = 26, height = 26, style = { background = "sidebar", radius = 6, border = true } },
			ui.input { id = "mockup-hex", value = "#1e1e2e", grow = true },
			ui.button { "Use desktop", variant = "primary" },
		},
		ui.row { gap = "small", align = "center", ui.text { "Running indicators" }, ui.spacer(), btn("Dots"), btn("Rails", true) },
		switch { label = "Ambient edge & active glow", on = true },
		switch { label = "Active-app spotlight", on = false },
		switch { label = "Show active-app name", on = false },
		switch { label = "Shelf gradient", on = true },
		switch { label = "Shelf drop shadow", on = false },
		ui.text { "Position on screen" },
		ui.row { gap = "small", btn "Left", btn("Bottom", true), btn "Right", btn "Top" },
		ui.row { ui.button { "Reset size & magnification", variant = "ghost" }, ui.spacer(), ui.button { "Done", variant = "outline" } },
	}
end

------------------------------------------------------------------------
-- B. Sonoma: macOS System Settings, inset groups

local function dock_groups(extra: { any }?)
	local items = {
		heading "Dock",
		group {
			row("Size", ranged(DOCK.size, 24, 72, "Small", "Large")),
			row("Magnification", ranged(DOCK.magnification, 100, 200, "Off", "Large")),
			row("Position on screen", segmented { selected = DOCK.position, small = true, options = {
				{ id = "left", label = "Left" }, { id = "bottom", label = "Bottom" },
				{ id = "right", label = "Right" }, { id = "top", label = "Top" } } }),
			row("Automatically hide and show the Dock", switch { on = false, small = true }),
			row("Show indicators for open applications", segmented { selected = DOCK.indicator, small = true, options = {
				{ id = "dots", label = "Dots" }, { id = "rails", label = "Rails" } } }),
			row("Show active app name", switch { on = false, small = true }),
		},
		heading "Look",
		group {
			row("Background", ranged(DOCK.opacity, 0, 100, "Clear", "Solid")),
			row("Tint", swatches { size = 18, none = true, selected = "none",
				colors = { "#1e1e2e", "#334155", "#5277c3", "#7c3aed", "#db2777", "#ea580c" } }, "None follows the desktop theme"),
			row("Ambient edge glow", switch { on = true, small = true }),
			row("Shelf gradient", switch { on = true, small = true }),
			row("Drop shadow", switch { on = false, small = true }),
		},
	}
	for _, e in extra or {} do
		table.insert(items, e)
	end
	return items
end

local function sonoma_view()
	local content = dock_groups {
		heading "Hot Corners",
		group {
			row("Top left", ui.text { "Mission Control", tone = "muted" }),
			row("Top right", ui.text { "Notifications", tone = "muted" }),
		},
	}
	return ui.row { gap = "none", grow = true,
		mac_sidebar "dock",
		ui.column { gap = "none", grow = true, surface = "background",
			mac_header "Desktop & Dock",
			ui.column { gap = "small", scroll = true, grow = true, style = { padding = { 14, 22 } },
				table.unpack(content) },
		},
	}
end

------------------------------------------------------------------------
-- C. Live preview: the dock drawn at the top, themes as picture cards

local function theme_preview(bg: string, glass: boolean?)
	local dots = {}
	for i = 1, 6 do
		table.insert(dots, ui.row { width = 12, height = 12,
			style = { gradient = PINNED[i].grad, radius = 3 } })
	end
	return ui.column { height = 64, justify = "end", align = "center",
		style = { gradient = "160deg, #5277c3, #1e293b", radius = 6, padding = { 0, 0, 6, 0 } },
		ui.row { hug = true, gap = "none",
			style = { gap = 3, padding = { 4, 6 }, radius = 6, background = bg, opacity = glass and 0.8 or 1 },
			table.unpack(dots) },
	}
end

local function preview_view()
	return ui.row { gap = "none", grow = true,
		mac_sidebar "dock",
		ui.column { gap = "none", grow = true, surface = "background",
			mac_header "Desktop & Dock",
			ui.column { gap = "small", scroll = true, grow = true, style = { padding = { 14, 22 } },
				ui.column { gap = "none",
					style = { gradient = "160deg, #7eb8ff33, #5277c355", radius = 12, padding = { 26, 0, 14, 0 } },
					dock_preview(34),
					ui.row { justify = "center", ui.text { "Preview · drag the sliders and watch the dock change", size = "small", tone = "muted",
						style = { margin = { top = 10 } } } },
				},
				heading "Style",
				choice_cards { selected = "raised", width = 132, options = {
					{ id = "desktop", title = "Desktop", preview = theme_preview "#1e1e2e" },
					{ id = "glass", title = "Glass", preview = theme_preview("#ffffff", true) },
					{ id = "minimal", title = "Minimal", preview = theme_preview "#00000000" },
					{ id = "raised", title = "Raised", preview = theme_preview "#334155" },
				} },
				heading "Dock",
				group {
					row("Size", ranged(DOCK.size, 24, 72, "Small", "Large")),
					row("Magnification", ranged(DOCK.magnification, 100, 200, "Off", "Large")),
					row("Position on screen", segmented { selected = DOCK.position, small = true, options = {
						{ id = "left", label = "Left" }, { id = "bottom", label = "Bottom" },
						{ id = "right", label = "Right" }, { id = "top", label = "Top" } } }),
					row("Automatically hide and show the Dock", switch { on = false, small = true }),
				},
			},
		},
	}
end

------------------------------------------------------------------------
-- D. Moonframe settings-page: grouped nav, described rows, save footer

local function moonframe_view()
	local function nav_item(id: string, label: string, icon: string)
		return { id = id, label = label, icon = icon }
	end
	return settings_page {
		nav = {
			title = "Settings", subtitle = "NixOS · quattro",
			selected = "dock",
			search = search { id = "mockup-nav-search", placeholder = "Search settings", icon = true, grow = true },
			groups = {
				{ title = "Network", items = { nav_item("wifi", "Wi-Fi", "wifi"), nav_item("bluetooth", "Bluetooth", "bluetooth"), nav_item("tailscale", "Tailscale", "shield") } },
				{ title = "Desktop", items = { nav_item("appearance", "Appearance", "palette"), nav_item("dock", "Dock", "panel-bottom"), nav_item("displays", "Displays", "monitor"), nav_item("corners", "Hot Corners", "square-dashed") } },
				{ title = "Input", items = { nav_item("keyboard", "Keyboard", "keyboard"), nav_item("trackpad", "Trackpad", "mouse-pointer-2") } },
				{ title = "System", items = { nav_item("power", "Power", "battery"), nav_item("nixos", "NixOS", "snowflake"), nav_item("updates", "Updates", "refresh-cw") } },
			},
		},
		title = "Dock",
		subtitle = "Changes preview live on the dock and save on their own.",
		sections = loose {
			{ title = "Layout", rows = loose {
				{ title = "Icon size", description = "Size of each app tile at rest.",
					control = slider { value = DOCK.size, min = 24, max = 72, unit = " px", width = 180 } },
				{ title = "Magnification", description = "How much tiles grow under the pointer; 100% is off.",
					control = slider { value = DOCK.magnification, min = 100, max = 200, unit = "%", width = 180 } },
				{ title = "Position", control = segmented { selected = DOCK.position, options = {
					{ id = "left", label = "Left" }, { id = "bottom", label = "Bottom" },
					{ id = "right", label = "Right" }, { id = "top", label = "Top" } } } },
				{ title = "Auto-hide", description = "Slide the dock away until the pointer reaches the edge.",
					control = switch { on = false } },
			} },
			{ title = "Appearance", rows = loose {
				{ title = "Theme", tag = "Custom", description = "Presets follow your desktop colours.",
					control = dropdown { selected = "raised", open = false, align = "end", options = {
						{ id = "desktop", label = "Desktop" }, { id = "glass", label = "Glass" },
						{ id = "minimal", label = "Minimal" }, { id = "raised", label = "Raised" } } } },
				{ title = "Background opacity", control = slider { value = DOCK.opacity, unit = "%", width = 180 } },
				{ title = "Running indicators", control = segmented { selected = DOCK.indicator, options = {
					{ id = "dots", label = "Dots" }, { id = "rails", label = "Rails" } } } },
				{ title = "Ambient edge & active glow", control = switch { on = true } },
				{ title = "Active-app spotlight", control = switch { on = false } },
				{ title = "Shelf drop shadow", control = switch { on = false } },
			} },
		},
		buttons = { { label = "Reset to defaults", msg = "mockup-reset", variant = "ghost" } },
	}
end

------------------------------------------------------------------------
-- E. The NixOS page: what makes it this machine's settings, not a clone

local function nixos_view()
	local function generation(n: number, when: string, label: string, current: boolean?)
		return ui.row { align = "center", gap = "normal", style = { padding = { 8, 14 } },
			ui.text { "#" .. n, tone = "muted", style = { font = "mono" } },
			ui.column { gap = "none", grow = true,
				ui.text { label },
				ui.text { when, size = "small", tone = "muted" },
			},
			current and ui.badge { "Current", tone = "success" } or ui.button { "Boot into", small = true, variant = "ghost" },
		}
	end
	return ui.row { gap = "none", grow = true,
		mac_sidebar "nixos",
		ui.column { gap = "none", grow = true, surface = "background",
			mac_header "NixOS",
			ui.column { gap = "small", scroll = true, grow = true, style = { padding = { 14, 22 } },
				ui.column { align = "center", gap = "small", style = { padding = { 14, 0 } },
					tile("snowflake", "#5277c3", 64),
					ui.text { "NixOS 26.05 (Yarara)", size = "title", weight = "semibold" },
					ui.text { "quattro · Linux 7.3.9 · flake github:penso/nixos-config", tone = "muted", size = "small" },
				},
				group {
					row("System configuration", ui.button { "Rebuild & Switch", variant = "primary", small = true },
						"Last switched today at 17:41"),
					row("Flake inputs", ui.button { "Update…", small = true, variant = "outline" },
						"nixpkgs is 6 days old · 3 inputs behind"),
					row("Automatic garbage collection", switch { on = true, small = true }, "Weekly, keep 10 generations"),
				},
				heading "Generations",
				group {
					generation(412, "Today, 17:41 · nixpkgs 2a4f1e9", "Desktop: quickshell dock 0.4", true),
					generation(411, "Yesterday, 22:03 · nixpkgs 2a4f1e9", "Add ghostty and font-manager"),
					generation(410, "Dec 16 · nixpkgs 98c7d10", "Kernel 7.3.8"),
				},
				heading "Storage",
				group {
					row("Nix store", ui.text { "64.2 GB · 18,402 paths", tone = "muted" }),
					row("Reclaimable", ui.button { "Collect garbage", small = true, variant = "outline" }, "≈ 11.8 GB in old generations"),
				},
			},
		},
	}
end

return {
	ask = "A macOS-style Settings app for this NixOS machine, starting with the Desktop & Dock page",
	width = 1040,
	variants = {
		{ name = "Now", note = "Today's Quickshell dock window, redrawn: one long column of buttons, sliders and switches.",
			width = 480, height = 760, body = now_view },
		{ name = "Sonoma", note = "macOS System Settings: coloured category tiles, inset rounded groups, Small–Large sliders. Most familiar; dense.",
			height = 720, body = sonoma_view },
		{ name = "Live preview", note = "Same shell, with the dock drawn on top and themes as picture cards. Best for tuning looks; fewer settings per screen.",
			height = 720, body = preview_view },
		{ name = "Moonframe native", note = "The built-in settings-page: grouped nav, described rows, save footer. Least custom code; less Mac-like.",
			height = 720, body = moonframe_view },
		{ name = "NixOS page", note = "The page macOS doesn't have: rebuild, flake updates, generations to boot into, store size.",
			height = 720, body = nixos_view },
	},
}
