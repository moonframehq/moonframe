-- Compact macOS Finder path bar (clickable breadcrumbs) and centered status bar.

local breadcrumbs = use "breadcrumbs"

type State = {
	selected: any,
}

local function build_crumbs(path: string): { any }
	local crumbs: { any } = {
		{ label = "Macintosh HD", icon = "hard-drive", msg = { go = "/" } },
	}
	if path == "" or path == "/" then
		return crumbs
	end
	local acc = ""
	for part in string.gmatch(path, "[^/]+") do
		acc = acc .. "/" .. part
		local target = acc
		table.insert(crumbs, { label = part, icon = "folder", msg = { go = target } })
	end
	return crumbs
end

return mod {
	init = function(): State
		return { selected = nil }
	end,

	update = function(state: State, msg: any)
		if type(msg) == "table" and msg.selected ~= nil then
			state.selected = if msg.selected == false then nil else msg.selected
			return state
		end
	end,

	view = function(state: State, app)
		local fs = app.fs
		local current = fs and fs.path or "/"
		local dir = fs and fs.directories and fs.directories[current]
		local total = dir and dir.total or 0
		local free_label = fs and fs.free_label or ""

		local summary = if dir and dir.loading then "Loading…" else tostring(total) .. (if total == 1 then " item" else " items")
		if dir and dir.partial then summary ..= " · Loading details…" end
		if fs and fs.transfers and fs.transfers > 0 then
			summary ..= " · File operations: " .. tostring(fs.transfers)
		end
		if state.selected then
			local sel_size = state.selected.size_label
			if (state.selected.count or 1) > 1 then
				summary ..= `, {state.selected.count} selected`
			elseif sel_size and sel_size ~= "--" and sel_size ~= "—" then
				summary = summary .. ", 1 selected (" .. sel_size .. ")"
			else
				summary = summary .. ", 1 selected"
			end
		end
		if free_label ~= "" then
			summary = summary .. ", " .. free_label
		end

		local hover = fs and fs.hover
		return ui.column {
			gap = "none",
			ui.divider(),
			ui.row {
				padding = "none",
				align = "center",
				style = { padding = { 4, 14 } },
				breadcrumbs { crumbs = build_crumbs(current), to = "browser" },
			},
			ui.divider(),
			ui.row {
				padding = "none",
				align = "center",
				justify = "center",
				style = { padding = { 4, 14 } },
				ui.spacer(),
				if hover then ui.icon { if hover.action == "Copy" then "copy" else "arrow-right", tone = "accent", size = "small" } else nil,
				ui.text { if hover then hover.action .. " to " .. hover.path else summary,
					size = "small", tone = if hover then "accent" else "muted", truncate = true },
				ui.spacer(),
				if fs and fs.desktop then ui.row {
					width = 136, gap = "small", align = "center", justify = "end",
					ui.icon { "paperclip", size = "small", tone = "accent" },
					ui.text { "Drop attachments", size = "small", tone = "muted" },
				} else nil,
			},
		}
	end,
}
