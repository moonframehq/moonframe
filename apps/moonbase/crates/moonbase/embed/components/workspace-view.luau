-- Workspace layout view for the embedded Moonbase entry: vault file tree,
-- tabbed block editor, and Wiki health card (log.md, dangling links, orphans).

local note_page = use "note-page"

local TREE_ROW = 28
local HIT_ROW = 70
local PAGE = 200

type FileRow = { path: string, title: string }

local function page_id(page: number): string
	return if page == 1 then "all" else `all-{page}`
end

local function stem(path: string): string
	return (string.gsub(string.match(path, "([^/]+)$") or path, "%.md$", ""))
end

local function snippet(text: string?): string
	local out = string.gsub(text or "", "[\1\2]", "")
	out = string.gsub(out, "%s+", " ")
	return out
end

local function loaded(state: any): ({ FileRow }, number)
	local files: { FileRow } = {}
	local have: { [string]: boolean } = {}
	for page = 1, state.pages or 1 do
		for _, row in (state.views[page_id(page)] or {}).rows or {} do
			if not have[row.path] then
				have[row.path] = true
				table.insert(files, row)
			end
		end
	end
	return files, (state.views.all or {}).total or #files
end

local function tree_rows(state: any): { any }
	local rows: { any } = {}
	local seen: { [string]: boolean } = {}
	local files, total = loaded(state)
	table.sort(files, function(a: FileRow, b: FileRow)
		return a.path < b.path
	end)
	local folded = state.folded or {}
	for _, file in files do
		local parts = string.split(file.path, "/")
		local prefix = ""
		local hidden = false
		for depth = 1, #parts - 1 do
			prefix = if prefix == "" then parts[depth] else `{prefix}/{parts[depth]}`
			if not seen[prefix] and not hidden then
				seen[prefix] = true
				table.insert(rows, { folder = prefix, name = parts[depth], depth = depth - 1, folded = folded[prefix] == true })
			end
			hidden = hidden or folded[prefix] == true
		end
		if not hidden then
			table.insert(rows, { path = file.path, name = file.title, depth = #parts - 1 })
		end
	end
	if #files < total then
		table.insert(rows, { more = true, name = `{#files} of {total} notes · Load more`, depth = 0 })
	end
	return rows
end

local function tree_pane(state: any)
	if (state.ws_query or "") ~= "" then
		local view = state.views.ws_search or {}
		local hits: { any } = view.rows or {}
		local offset: number = view.offset or 0
		local count = offset + #hits + (if #hits >= PAGE then 1 else 0)
		return ui.column {
			grow = true,
			gap = "none",
			ui.text { "Results", class = "mb-nav-heading" },
			count == 0 and ui.column { padding = "large", ui.text { "Nothing found.", class = "mb-muted mb-small" } },
			count > 0 and ui.list {
				id = "mb-hits",
				count = count,
				row_height = HIT_ROW,
				grow = true,
				range = { ws_page = true },
				row = function(i)
					local hit = hits[i - offset]
					if not hit then
						return ui.column { class = "mb-note-row", height = HIT_ROW - 4, ui.text { "…", class = "mb-muted" } }
					end
					return ui.column {
						class = "mb-note-row",
						selected = hit.path == state.open,
						msg = { open = hit.path },
						height = HIT_ROW - 4,
						ui.text { hit.title, class = "mb-note-row-title", truncate = true },
						ui.text { snippet(hit.snippet), class = "mb-note-row-excerpt", truncate = true },
					}
				end,
			},
		}
	end
	local rows = tree_rows(state)
	return ui.column {
		grow = true,
		gap = "none",
		ui.row {
			class = "mb-nav",
			style = { padding = { 10, 8, 4, 8 } },
			ui.row {
				class = "mb-search",
				grow = true,
				align = "center",
				ui.icon { "search", class = "mb-muted" },
				ui.input {
					id = "mb-ws-search",
					value = state.ws_query or "",
					placeholder = "Search vault…",
					change = { ws_query = true },
					keys = { escape = { ws_query = true, clear = true } },
					grow = true,
					class = "mb-bare-input",
				},
			},
		},
		ui.text { "Vault", class = "mb-nav-heading" },
		ui.list {
			id = "mb-tree",
			count = #rows,
			row_height = TREE_ROW,
			grow = true,
			row = function(i)
				local row = rows[i]
				local indent = if row.depth > 0 then ui.row { style = { width = row.depth * 14 } } else nil
				if row.more then
					return ui.row {
						class = "mb-nav-row",
						align = "center",
						height = TREE_ROW - 2,
						msg = "more",
						ui.icon { "ellipsis", class = "mb-nav-icon" },
						ui.row { grow = true, gap = "none", ui.text { row.name, class = "mb-muted", truncate = true } },
					}
				end
				if row.folder then
					return ui.row {
						class = "mb-nav-row",
						align = "center",
						height = TREE_ROW - 2,
						msg = { fold = row.folder },
						indent,
						ui.icon { if row.folded then "folder" else "folder-open", class = "mb-nav-icon" },
						ui.row { grow = true, gap = "none", ui.text { row.name, truncate = true } },
					}
				end
				return ui.row {
					class = "mb-nav-row",
					selected = row.path == state.open,
					align = "center",
					height = TREE_ROW - 2,
					msg = { open = row.path },
					indent,
					ui.icon { "file-text", class = "mb-nav-icon" },
					ui.row { grow = true, gap = "none", ui.text { row.name, truncate = true } },
				}
			end,
		},
	}
end

local function notice_row(notice: any): Element?
	if not notice then
		return nil
	end
	return ui.row {
		class = "mb-head-notice",
		align = "center",
		max_width = 320,
		msg = if notice.open then { open = notice.open } else nil,
		tooltip = if notice.open then `Open {notice.open}` else notice.text,
		notice.tone and ui.icon { if notice.tone == "danger" then "circle-alert" else "triangle-alert", tone = notice.tone :: any, size = "small" },
		ui.text { notice.text, tone = (notice.tone or "muted") :: any, size = "small", truncate = true },
	}
end

local function editor_pane(state: any)
	local tabs: { Element } = {}
	for _, path in state.tabs or {} do
		table.insert(
			tabs,
			ui.row {
				class = "mb-note-row",
				selected = path == state.open,
				align = "center",
				gap = "small",
				style = { margin = 0, padding = { 5, 10 } },
				msg = { open = path },
				ui.icon { "file-text", class = "mb-muted" },
				ui.text { stem(path), class = "mb-small", truncate = true },
				ui.row { msg = { close = path }, ui.icon { "close", class = "mb-muted" } },
			}
		)
	end
	local note = state.views.note
	local context = state.views.context or {}
	local info = context.info or {}
	return ui.column {
		class = "mb-card",
		grow = true,
		gap = "none",
		ui.row {
			class = "mb-card-head",
			gap = "small",
			align = "center",
			ui.row { grow = true, gap = "small", scroll = "x", table.unpack(tabs) },
			notice_row(state.notice),
			state.open and ui.row {
				class = "mb-head-action",
				align = "center",
				msg = if state.enhancing then nil else "enhance",
				tooltip = "Fetch page titles and site icons for this note's links",
				ui.icon { name = if state.enhancing then "loader-circle" else "sparkles", spin = state.enhancing == true, size = "small" },
				ui.text { if state.enhancing then "Enhancing…" else "Enhance", class = "mb-small" },
			},
		},
		if note and note.text
			then ui.column { grow = true, scroll = true, note_page { id = "mb-workspace", note = note, width = 640 } }
			else ui.column { grow = true, align = "center", justify = "center", ui.text { if state.open then "Opening…" else "Open a note from the tree.", class = "mb-muted" } },
		state.open and ui.row {
			padding = "small",
			border = "top",
			align = "center",
			gap = "normal",
			ui.text { `{#(context.backlinks or {})} backlinks`, class = "mb-muted mb-small" },
			ui.text { `{#(context.mentions or {})} unlinked mentions`, class = "mb-muted mb-small" },
			ui.spacer(),
			ui.text { `{info.words or 0} words`, class = "mb-muted mb-small" },
		},
	}
end

local function log_entries(text: string): { any }
	local out: { any } = {}
	for day, op, title in string.gmatch(text, "## %[(%d%d%d%d%-%d%d%-%d%d)%] (%a+) | ([^\n]*)") do
		table.insert(out, 1, { day = day, op = op, title = title })
	end
	return out
end

local function wiki_pane(state: any)
	local health = state.views.health or {}
	local log = log_entries((state.views.log or {}).text or "")
	local entries: { Element } = {}
	for index, entry in log do
		if index > 8 then
			break
		end
		table.insert(
			entries,
			ui.row {
				gap = "small",
				ui.text { string.sub(entry.day, 6), class = "mb-muted mb-small", style = { width = 40 } },
				ui.text { entry.op, class = "mb-small", style = { width = 46, color = "accent" } },
				ui.row { grow = true, gap = "none", ui.text { entry.title, class = "mb-small", truncate = true } },
			}
		)
	end
	local dangling: { Element } = {}
	for _, link in health.unresolved or {} do
		table.insert(
			dangling,
			ui.row {
				class = "mb-ref",
				align = "center",
				msg = { create_wiki = link.target },
				ui.row { grow = true, gap = "none", ui.text { link.target, class = "mb-ref-title", truncate = true } },
				ui.text { `{link.count}×`, class = "mb-muted mb-small" },
			}
		)
	end
	local orphans: { Element } = {}
	for _, page in health.orphans or {} do
		table.insert(orphans, ui.row { class = "mb-ref", msg = { open = page.path }, ui.text { page.title, class = "mb-small", truncate = true } })
	end
	return ui.column {
		class = "mb-card",
		grow = true,
		gap = "none",
		ui.row {
			class = "mb-card-head",
			align = "center",
			ui.icon { "book-open" },
			ui.row { grow = true, gap = "none", ui.text { "Wiki", class = "mb-card-title" } },
		},
		ui.column {
			grow = true,
			scroll = true,
			padding = "large",
			gap = "large",
			ui.column { gap = "small", ui.text { "log.md", class = "mb-section-label" }, #entries == 0 and ui.text { "The agent has not run yet.", class = "mb-muted mb-small" }, table.unpack(entries) },
			ui.column { gap = "small", ui.text { "Links to pages that don't exist", class = "mb-section-label" }, #dangling == 0 and ui.text { "None.", class = "mb-muted mb-small" }, table.unpack(dangling) },
			ui.column { gap = "small", ui.text { "Wiki pages nothing links to", class = "mb-section-label" }, #orphans == 0 and ui.text { "None.", class = "mb-muted mb-small" }, table.unpack(orphans) },
		},
	}
end

return component {
	title = "Moonbase Workspace View",
	category = "Moonbase",
	icon = "layout-dashboard",
	description = "Embedded Workspace layout: file tree, tabbed editor, and Wiki health card.",
	props = {
		state = "the mod's state",
	},
	example = { state = { views = {}, tabs = {}, folded = {}, sent = {}, pages = 1, round = 1, query = "", ws_query = "", section = "notes", tab = "links" } },
	build = function(props: any)
		local state = props.state or {}
		return ui.hsplit {
			id = "mb-workspace-split",
			divider = false,
			ui.pane { size = 230, fixed = true, tree_pane(state) },
			ui.pane { class = "mb-pane", editor_pane(state) },
			ui.pane { size = 290, fixed = true, class = "mb-pane-last", wiki_pane(state) },
		}
	end,
}
