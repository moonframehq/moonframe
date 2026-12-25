-- Left sidebar: macOS Finder-style floating rounded sidebar card with
-- traffic-light inset, crisp 14px typography, blue Favorites icons, and Locations.

local function section_header(title: string)
	return ui.row {
		style = { padding = { 14, 12, 6, 12 } },
		ui.text { title, size = 11, weight = "semibold", tone = "muted" },
	}
end

local function normalize_icon(icon: string?): string?
	if icon == "app-window" then
		return "layout-grid"
	end
	return icon
end

local function nav_row(label: string, icon: string?, active: boolean, path: string, blue_icon: boolean)
	local resolved = normalize_icon(icon)
	local leading
	if resolved then
		leading = ui.row {
			width = 24,
			justify = "center",
			align = "center",
			ui.icon {
				resolved,
				size = 19,
				tone = if blue_icon then "accent" else "muted",
			},
		}
	end

	local accept_drop: Data = { drop_into = path }
	local label_weight: Weight = if active then "semibold" else "medium"

	return ui.row {
		height = 34,
		align = "center",
		msg = { go = path },
		accept = accept_drop,
		drop = accept_drop,
		to = "browser",
		class = "cab-nav",
		state = if active then "active" else "idle",
		style = {
			gap = 10,
			padding = { 0, 12 },
			radius = 10,
		},
		leading,
		ui.text {
			label,
			size = 14,
			weight = label_weight,
			truncate = true,
		},
	}
end

return mod {
	view = function(_state, app)
		local fs = app.fs
		local current = fs and fs.path or ""
		local locs = fs and fs.locations

		local items: { any } = {
			-- Room for macOS traffic lights at top-left, plus Finder's Hide Sidebar toggle on the right.
			ui.row {
				height = 44,
				align = "center",
				drag = true,
				style = { padding = { 4, 8, 0, 74 } },
				ui.spacer(),
				ui.row {
					class = "cab-pill-btn",
					width = 28,
					height = 28,
					justify = "center",
					align = "center",
					tooltip = "Hide Sidebar (⌥⌘S)",
					msg = "toggle-sidebar",
					to = "shell",
					ui.icon { "panel-left", size = 15, tone = "muted" },
				},
			},
		}

		if locs and locs.favorites and #locs.favorites > 0 then
			table.insert(items, section_header("Favorites"))
			for _, fav in locs.favorites do
				table.insert(items, nav_row(fav.name, fav.icon, current == fav.path, fav.path, true))
			end
		end

		if locs and locs.volumes and #locs.volumes > 0 then
			table.insert(items, ui.column { height = 10 })
			table.insert(items, section_header("Locations"))
			for _, vol in locs.volumes do
				table.insert(items, nav_row(vol.name, vol.icon, current == vol.path, vol.path, false))
			end
		end

		return ui.column {
			grow = true,
			padding = "small",
			surface = "background",
			ui.column {
				grow = true,
				scroll = "y",
				surface = "sidebar",
				border = "all",
				gap = "none",
				style = {
					radius = 12,
					padding = { 6, 10, 14, 10 },
				},
				table.unpack(items),
			},
		}
	end,
}
