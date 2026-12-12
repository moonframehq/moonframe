-- Directory entries are delivered directly to this mod, never on app.torrent.
local checkbox = use "checkbox"
local empty_state = use "empty-state"
local loading = use "loading"
local stat_tile = use "stat-tile"
local table_view = use "table"

local function button(kind: string, offset: number, title: string, active: boolean, disabled: boolean)
	return ui.button {
		title, small = true, variant = if active then "primary" else "outline", disabled = disabled,
		to = "provider:torrent", msg = { library = { kind = kind, offset = offset } },
	}
end

local function cell(value: string, hint: string)
	return ui.text { value, truncate = true, tooltip = hint }
end

local function results(summary: any, page: any, local_disk: boolean)
	local tabs: { [any]: any } = { gap = "small" }
	for _, pair in {
		{ "storage", "Storage" }, { "matches", "Cross-seeds" }, { "shared", "Shared files" },
		{ "issues", "File issues" }, { "reclaim", "Reclaimable" }, { "orphans", "Untracked" },
	} do
		local kind, title = pair[1], pair[2]
		local count = summary.counts[kind] or 0
		if (kind ~= "orphans" or summary.orphans) and (kind ~= "reclaim" or local_disk) then
			table.insert(tabs, button(kind, 0, `{title}  {count}`, page and page.kind == kind or false, count == 0))
		end
	end
	local rows: { any } = {}
	if page then
		for i, item in page.rows do
			table.insert(rows, {
				id = i, label = item.label, size = item.size,
				name = cell(item.name, item.hash or item.name),
				detail = cell(item.detail, item.detail),
				msg = if item.hash then { focus = item.hash } else {},
			})
		end
	end
	local total = page and summary.counts[page.kind] or 0
	local tip = "Choose a group to inspect the snapshot. Click a torrent to open its details."
	if page then
		if page.kind == "orphans" then
			tip = "These files have no owner in this engine. Other apps may need them. Nothing is deleted."
		elseif page.kind == "matches" then
			tip = if summary.verified then "Each group shares files or has identical file contents. Add a .torrent to check its pieces before seeding."
				else "Group numbers link matching file sizes. Enable SHA-256 comparison and rescan to verify separate copies."
		elseif page.kind == "reclaim" then
			tip = "Estimated exclusive space for completed torrents meeting local rules. Confirm with your tracker before removing."
		else
			tip = "Click a torrent to inspect it. Scan again after changes to files or seeding status."
		end
	end
	return ui.column {
		grow = true, gap = "normal",
		ui.row {
			ui.column { grow = true, stat_tile { label = if local_disk then "On disk" else "Declared", value = summary.allocated, icon = "hard-drive", detail = "counted once" } },
			ui.column { grow = true, stat_tile { label = "Shared", value = summary.shared, icon = "layers", detail = if local_disk then "across torrents" else "by path" } },
			ui.column { grow = true, stat_tile { label = "Reclaimable", value = if local_disk then summary.reclaim else "—", icon = "trash-2", detail = "estimate" } },
			ui.column { grow = true, stat_tile { label = "File issues", value = tostring(summary.counts.issues or 0), icon = "triangle-alert" } },
		},
		summary.skipped > 0 and ui.text { `Partial scan · {summary.skipped} inaccessible or unknown entries. Review file issues before acting.`, tone = "warning" } or nil,
		ui.row(tabs),
		ui.text { tip, tone = "muted", size = "small" },
		table_view {
			grow = true, bordered = true, sortable = false, to = "provider:torrent", rows = rows,
			empty = "Choose a group above",
			columns = {
				{ key = "name", title = if page and page.kind == "orphans" then "File" else "Torrent" },
				{ key = "label", title = "Finding", width = 198 },
				{ key = "detail", title = "Location or details" },
				{ key = "size", title = "Size", align = "right", width = 116 },
			},
		},
		page and total > 100 and ui.row {
			align = "center",
			button(page.kind, math.max(page.offset - 100, 0), "Previous", false, page.offset == 0),
			ui.text { `{page.offset + 1}–{page.offset + #rows} of {total}`, tone = "muted" },
			button(page.kind, page.offset + 100, "Next", false, page.offset + #rows >= total),
		} or nil,
	}
end

return mod<<{ verify: boolean, orphans: boolean, page: any }>> {
	region = "library",
	title = "Library",

	init = function()
		return { verify = false, orphans = false, page = nil }
	end,

	update = function(state, msg)
		if msg == "verify" then
			state.verify = not state.verify
		elseif msg == "orphans" then
			state.orphans = not state.orphans
		elseif type(msg) == "table" and msg.library_page then
			state.page = msg.library_page
		end
		return state
	end,

	view = function(state, app)
		local data = app.torrent
		local library = data and data.library
		if not library then
			return loading { block = true, text = "Loading library…" }
		end
		local page = if state.page and state.page.generation == library.generation then state.page else nil
		local body
		if library.progress then
			body = loading { block = true, text = library.progress }
		elseif library.summary then
			body = results(library.summary, page, library.local_disk)
		else
			body = empty_state {
				icon = "hard-drive", title = "Review storage and cross-seeds",
				message = "Scan the connected library to find shared files and matching torrents. This never changes your files or starts a transfer.",
			}
		end
		return ui.column {
			grow = true, gap = "normal", style = { padding = 24 },
			ui.row {
				align = "center", ui.text { "Library", size = "large", weight = "bold" }, ui.spacer(),
				ui.button { "Add .torrent…", icon = "plus", small = true, variant = "outline", msg = "open-add", to = "toolbar", disabled = not data.engine.connected },
				if library.progress then ui.button { "Cancel", variant = "outline", msg = { library = { cancel = true } }, to = "provider:torrent" }
				else ui.button {
					if library.summary then "Scan again" else "Scan library", icon = "search", variant = "primary",
					disabled = not data.engine.connected or data.total == 0,
					msg = { library = { verify = state.verify, orphans = state.orphans } }, to = "provider:torrent",
				},
			},
			if library.local_disk then ui.row {
				gap = "large",
				checkbox { label = "Compare matching copies with SHA-256", checked = state.verify, msg = "verify" },
				checkbox { label = "Find untracked files in download folders", checked = state.orphans, msg = "orphans" },
			} else ui.text { "Remote engine · file lists and declared sizes only. Disk inspection requires a local engine.", tone = "muted" },
			library.problem and ui.text { library.problem, tone = "danger" } or nil,
			body,
		}
	end,
}
