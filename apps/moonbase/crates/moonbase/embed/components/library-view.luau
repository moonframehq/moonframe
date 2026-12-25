-- Library layout view for the embedded Moonbase entry: sections and tags,
-- virtualized note list, in-place block editor, and Links / Outline context.

local note_page = use "note-page"
local icon_button = use "icon-button"
local segmented = use "segmented"

local PAGE = 200
local ROW_HEIGHT = 82

local SECTIONS: { any } = {
	{ id = "inbox", label = "Inbox", icon = "inbox", folder = nil },
	{ id = "today", label = "Today", icon = "sun", folder = nil },
	{ id = "all", label = "All notes", icon = "layers", folder = "" },
	{ id = "notes", label = "Notes", icon = "file-text", folder = "notes" },
	{ id = "journal", label = "Journal", icon = "calendar", folder = "journal" },
	{ id = "wiki", label = "Wiki", icon = "book-open", folder = "wiki" },
	{ id = "raw", label = "Sources", icon = "archive", folder = "raw" },
}

local function plain(text: string?): string
	local out = string.gsub(text or "", "[\1\2]", "")
	out = string.gsub(out, "%s+", " ")
	return out
end

local function notice_row(notice: any): Element?
	if not notice then
		return nil
	end
	return ui.row {
		class = "mb-head-notice",
		align = "center",
		max_width = 360,
		msg = if notice.open then { open = notice.open } else nil,
		tooltip = if notice.open then `Open {notice.open}` else notice.text,
		notice.tone and ui.icon { if notice.tone == "danger" then "circle-alert" else "triangle-alert", tone = notice.tone :: any, size = "small" },
		ui.text { notice.text, tone = (notice.tone or "muted") :: any, size = "small", truncate = true },
	}
end

local function sidebar(state: any, notes: any)
	local counts = notes.counts or {}
	local rows: { Element } = {}
	for _, section in SECTIONS do
		local count = if section.folder then counts[if section.folder == "" then "all" else section.folder] else nil
		table.insert(
			rows,
			ui.row {
				class = "mb-nav-row",
				selected = state.section == section.id and not state.tag,
				align = "center",
				msg = { section = section.id },
				ui.icon { section.icon :: any, class = "mb-nav-icon" },
				ui.row { grow = true, gap = "none", ui.text { section.label } },
				count and count > 0 and ui.text { `{count}`, class = "mb-nav-count" },
			}
		)
	end
	local tags: { Element } = {}
	for index, tag in notes.tags or {} do
		if index > 10 then
			break
		end
		table.insert(
			tags,
			ui.row {
				class = "mb-nav-row",
				selected = state.tag == tag.tag,
				align = "center",
				msg = { tag = tag.tag },
				ui.icon { "hash", class = "mb-nav-icon" },
				ui.row { grow = true, gap = "none", ui.text { tag.tag, truncate = true } },
				ui.text { `{tag.count}`, class = "mb-nav-count" },
			}
		)
	end
	local import = notes.import
	local importing = import and import.running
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
					id = "mb-library-search",
					value = state.query,
					placeholder = "Search",
					change = { query = true },
					keys = { escape = { query = true, clear = true } },
					grow = true,
					class = "mb-bare-input",
				},
			},
		},
		ui.column { class = "mb-nav", table.unpack(rows) },
		#tags > 0 and ui.text { "Tags", class = "mb-nav-heading" },
		ui.column { class = "mb-nav", table.unpack(tags) },
		ui.spacer(),
		import and ui.column {
			padding = "normal",
			gap = "small",
			ui.text {
				if importing
					then `{import.phase} {import.done}/{import.total}`
					elseif import.error then import.error
					else `Imported {import.report and import.report.created_count or 0} notes from Notes.app`,
				class = "mb-muted mb-small",
				wrap = true,
			},
		},
	}
end

local function list(state: any)
	local view = state.views.list or {}
	local searching = state.query ~= "" or state.tag ~= nil
	local rows: { any } = view.rows or {}
	local offset: number = view.offset or 0
	local count: number = view.total or (offset + #rows + (if #rows >= PAGE then 1 else 0))
	local title = if state.tag then `#{state.tag}` elseif searching then "Search" else "Notes"
	for _, section in SECTIONS do
		if section.id == state.section and not searching then
			title = section.label
		end
	end
	return ui.column {
		class = "mb-card",
		grow = true,
		gap = "none",
		ui.row {
			class = "mb-card-head",
			align = "center",
			ui.row { grow = true, gap = "none", ui.text { title, class = "mb-card-title" } },
			view.total and ui.text { `{view.total}`, class = "mb-muted mb-small" },
			icon_button { icon = "square-pen", tooltip = "New note", size = "small", msg = "new" },
		},
		count == 0 and ui.column { padding = "large", ui.text { if searching then "Nothing found." else "No notes here yet.", class = "mb-muted" } },
		count > 0 and ui.list {
			id = "mb-notes",
			count = count,
			row_height = ROW_HEIGHT,
			grow = true,
			range = { page = true },
			row = function(i)
				local note = rows[i - offset]
				if not note then
					return ui.column { class = "mb-note-row", height = ROW_HEIGHT - 6, ui.text { "…", class = "mb-muted" } }
				end
				return ui.column {
					class = "mb-note-row",
					selected = note.path == state.open,
					msg = { open = note.path },
					height = ROW_HEIGHT - 6,
					ui.text { note.title, class = "mb-note-row-title", truncate = true },
					ui.text { plain(note.excerpt or note.snippet), class = "mb-note-row-excerpt", truncate = true },
					ui.text { note.path, class = "mb-muted mb-small", truncate = true },
				}
			end,
		},
	}
end

local function editor(state: any)
	local note = state.views.note
	return ui.column {
		class = "mb-card",
		grow = true,
		gap = "none",
		ui.row {
			class = "mb-card-head",
			align = "center",
			ui.row { grow = true, gap = "none", ui.text { state.open or "", class = "mb-muted mb-small", truncate = true } },
			notice_row(state.notice),
			state.open and ui.row {
				class = "mb-head-action",
				align = "center",
				msg = if state.enhancing then nil else "enhance",
				tooltip = "Fetch page titles and site icons for this note's links",
				ui.icon { name = if state.enhancing then "loader-circle" else "sparkles", spin = state.enhancing == true, size = "small" },
				ui.text { if state.enhancing then "Enhancing…" else "Enhance", class = "mb-small" },
			},
			state.open and icon_button { icon = "trash-2", tooltip = "Move to the trash", size = "small", msg = "trash" },
		},
		if note and note.text
			then ui.column { grow = true, scroll = true, note_page { id = "mb-library", note = note } }
			else ui.column { grow = true, align = "center", justify = "center", ui.text { if state.open then "Opening…" else "Pick a note.", class = "mb-muted" } },
	}
end

local function context(state: any)
	local view = state.views.context or {}
	local refs: { Element } = {}
	for _, ref in view.backlinks or {} do
		table.insert(refs, ui.column { class = "mb-ref", msg = { open = ref.path }, ui.text { ref.title, class = "mb-ref-title" }, ui.text { ref.context, class = "mb-ref-context", lines = 2 } })
	end
	local mentions: { Element } = {}
	for _, ref in view.mentions or {} do
		table.insert(mentions, ui.column { class = "mb-ref", msg = { open = ref.path }, ui.text { ref.title, class = "mb-ref-title" }, ui.text { plain(ref.snippet), class = "mb-ref-context", lines = 2 } })
	end
	local heads: { Element } = {}
	local info = view.info or {}
	for _, head in info.headings or {} do
		table.insert(heads, ui.text { head[2], class = "mb-small", style = { padding = { 0, 0, 0, (head[1] - 1) * 12 } } })
	end
	local body
	if state.tab == "outline" then
		body = ui.column { gap = "small", #heads == 0 and ui.text { "No headings.", class = "mb-muted mb-small" }, table.unpack(heads) }
	else
		body = ui.column {
			gap = "large",
			ui.column { gap = "small", ui.text { "Backlinks", class = "mb-section-label" }, #refs == 0 and ui.text { "Nothing links here yet.", class = "mb-muted mb-small" }, table.unpack(refs) },
			#mentions > 0 and ui.column { gap = "small", ui.text { "Unlinked mentions", class = "mb-section-label" }, table.unpack(mentions) },
		}
	end
	return ui.column {
		class = "mb-card",
		grow = true,
		gap = "none",
		ui.row {
			class = "mb-card-head",
			segmented {
				small = true,
				grow = true,
				event = "tab",
				selected = state.tab,
				options = { { id = "links", label = "Links", count = #refs }, { id = "outline", label = "Outline", count = nil } } :: { any },
			},
		},
		ui.column { grow = true, scroll = true, padding = "large", body },
	}
end

return component {
	title = "Moonbase Library View",
	category = "Moonbase",
	icon = "layers",
	description = "Embedded Library layout: sections, tags, note list, block editor, and backlinks.",
	props = {
		state = "the mod's state",
		notes = "the notes provider's published summary",
	},
	example = { state = { views = {}, tabs = {}, folded = {}, sent = {}, pages = 1, round = 1, query = "", ws_query = "", section = "notes", tab = "links" }, notes = {} },
	build = function(props: any)
		local state = props.state or {}
		local notes = props.notes or {}
		return ui.hsplit {
			id = "mb-library-split",
			divider = false,
			ui.pane { size = 216, fixed = true, sidebar(state, notes) },
			ui.pane { size = 280, fixed = true, class = "mb-pane", list(state) },
			ui.pane { class = "mb-pane", editor(state) },
			ui.pane { size = 264, fixed = true, class = "mb-pane-last", context(state) },
		}
	end,
}
