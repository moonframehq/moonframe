local prose = use "prose-editor"
local graph: any = use "knowledge-index" {}

local function form(p: any): Element
	local state = p.state
	local draft = state.form
	local renaming = draft.kind == "rename"
	local vault = draft.kind == "vault"
	local label = if renaming then "Rename note" elseif vault then "New vault" else "New note"
	return ui.row {
		grow = true, padding = "large", justify = "center", align = "center",
		ui.column {
			max_width = 420, grow = true, style = { gap = 14 },
			ui.text { label, weight = "semibold", size = "title" },
			ui.input {
				id = `title-{state.session}`, value = draft.text, placeholder = if vault then "Vault name" else "Note title",
				change = { name = true, session = state.session }, submit = { name = true, session = state.session, submit = true },
				focus = true, keys = { escape = "cancel" },
			},
			ui.text {
				if renaming then "Links to this note will be updated across this vault."
					elseif vault then "Notes and saved views stay separate in each vault."
					else `In {p.vault.name}`,
				size = "small", tone = "muted", wrap = true,
			},
			ui.row {
				align = "center", ui.spacer(),
				ui.button { "Cancel", variant = "ghost", msg = "cancel" },
				ui.button { if renaming then "Rename" else "Create", variant = "primary", msg = "commit" },
			},
		},
	}
end

-- Keep dense link graphs and long task lists bounded even in the editor.
local function section(p: any, name: string, items: { any }, row: (any, number) -> Element, compact: boolean?): Element?
	if #items == 0 then return nil end
	local size = if compact then 4 else 6
	local pages = math.ceil(#items / size)
	local page = math.clamp(p.state.pages[name] or 1, 1, pages)
	local rows: { Element } = {}
	for i = (page - 1) * size + 1, math.min(page * size, #items) do
		table.insert(rows, row(items[i], i))
	end
	local head = ui.row {
		align = "center", gap = "small", shrink = false,
		ui.text { `{name} · {#items}`, size = "small", tone = "muted", weight = "medium" },
		pages > 1 and ui.button { icon = "chevron-left", small = true, variant = "ghost",
			tooltip = `Previous {name}`, disabled = page == 1, msg = { page = name, at = page - 1 } },
		pages > 1 and ui.button { icon = "chevron-right", small = true, variant = "ghost",
			tooltip = `Next {name}`, disabled = page == pages, msg = { page = name, at = page + 1 } },
	}
	if compact then
		return ui.row { align = "center", scroll = "x", shrink = false, gap = "small", head, table.unpack(rows) }
	end
	return ui.column { shrink = false, gap = "small", head, table.unpack(rows) }
end

local function entry(label: string, icon: any, msg: any, hint: string?): Element
	return ui.row {
		align = "center", class = "knowledge-entry", accessibility_label = label, tooltip = label, msg = msg,
		ui.icon { name = icon, size = "small" },
		ui.row { grow = true, width = 0, ui.text { label, truncate = true } },
		hint and ui.text { hint, tone = "muted", size = "small", truncate = true },
	}
end

local function brief(p: any): Element
	local index, vault = p.index, p.vault
	local recent = {}
	for i = 1, math.min(4, #vault.notes) do table.insert(recent, vault.notes[i]) end
	return ui.row {
		grow = true, justify = "center",
		ui.column {
			max_width = 728, grow = true, scroll = "y", padding = "large", style = { gap = 20 },
			ui.column {
				gap = "small",
				ui.text { p.today or vault.name, size = "small", tone = "muted" },
				ui.text { "Briefing", size = 26, weight = "semibold" },
				ui.text { `{#vault.notes} notes     ·     {index.linked} links     ·     {#index.tags} tags`, tone = "muted" },
			},
			ui.row {
				wrap = true,
				ui.button { "New note", icon = "plus", variant = "primary", small = true, msg = "new" },
				p.today and ui.button { "Today's journal", icon = "calendar-days", variant = "outline", small = true, msg = "today" },
			},
			#recent == 0 and ui.text {
				"Connect notes with [[titles]], group them with #tags and add tasks with - [ ]. Open tasks and missing links will appear here.",
				wrap = true, tone = "muted",
			},
			section(p, "Open tasks", index.tasks, function(task, i)
				return ui.row {
					align = "center", gap = "small",
					ui.button { icon = "square", variant = "ghost", small = true, tooltip = "Complete task",
						msg = { complete = i, version = vault.version, vaultId = p.state.active } },
					ui.column {
						grow = true, width = 0, gap = "none", class = "knowledge-entry", msg = { open = task.note.id },
						ui.text { task.text, truncate = true }, ui.text { task.note.title, tone = "muted", size = "small", truncate = true },
					},
				}
			end),
			section(p, "Missing notes", index.missing, function(title)
				return entry(title, "plus", { missing = title }, "Create")
			end),
			section(p, "Most referenced", index.hubs, function(note)
				local count = #index.incoming[note.id]
				return entry(note.title, "link", { open = note.id }, if count == 1 then "1 backlink" else `{count} backlinks`)
			end),
			section(p, "Recently edited", recent, function(note)
				return entry(note.title, "file-text", { open = note.id }, note.day)
			end),
		},
	}
end

local function context(p: any, meta: any): Element
	local index, note = p.index, p.note
	local backlinks = index.incoming[note.id] or {}
	return ui.column {
		shrink = false, class = "knowledge-context",
		section(p, "Tags", meta.labels, function(tag)
			return ui.button { tag, small = true, variant = "ghost", msg = { filter = tag } }
		end, true),
		section(p, "Links", meta.links, function(key)
			local target = index.byTitle[key]
			if target then
				return ui.button { target.title, small = true, variant = "ghost", icon = "arrow-up-right", msg = { open = target.id } }
			end
			local title = meta.targets[key]
			return ui.button { title, small = true, variant = "outline", icon = "plus", msg = { missing = title } }
		end, true),
		section(p, "Backlinks", backlinks, function(source)
			return ui.button { source.title, small = true, variant = "ghost", icon = "corner-down-left", msg = { open = source.id } }
		end, true),
		#meta.links == 0 and #meta.labels == 0 and #backlinks == 0 and ui.text {
			"Link with [[Note title]] or add a #tag", size = "small", tone = "muted", truncate = true,
		},
	}
end

local function noteView(p: any): Element
	local state, note = p.state, p.note
	local meta = p.index.meta[note.id]
	local content
	if state.preview then
		local text = ui.memo("preview", { meta }, function() return graph.rewrite(meta) end)
		content = ui.row {
			grow = true, justify = "center",
			ui.column {
				max_width = 728, grow = true, scroll = "y", padding = "large",
				if text == "" then ui.text { "Empty note", tone = "muted" }
				else ui.markdown { text, size = "large", link = { link = note.id }, images = false },
			},
		}
	else
		content = prose {
			-- Keep the writing surface usable on builds without the optional prose renderer.
			markdown = false, focus = state.writing,
			id = `body-{note.id}-{state.session}`, value = note.body, placeholder = "Write in Markdown…",
			change = { body = note.id, session = state.session },
		}
	end
	return ui.column {
		grow = true, gap = "none",
		ui.column {
			shrink = false, class = "knowledge-header",
			ui.row {
				align = "center", gap = "small",
				ui.row { width = 0, grow = true, ui.text { note.title, size = "title", weight = "semibold", truncate = true, tooltip = note.title } },
				ui.button { icon = "pencil", variant = "ghost", small = true, tooltip = "Rename note", msg = "rename" },
				ui.button { icon = if note.starred then "star-off" else "star", variant = "ghost", small = true,
					tooltip = if note.starred then "Unstar note" else "Star note", msg = "star" },
				ui.button { icon = "trash-2", small = true, variant = "ghost", tooltip = "Delete note", msg = "delete" },
			},
			ui.row {
				align = "center", gap = "small",
				ui.text { if note.day then `Journal · {note.day}` else `Markdown · {meta.words} {if meta.words == 1 then "word" else "words"}`, size = "small", tone = "muted", truncate = true },
				ui.spacer(),
				ui.button { if state.preview then "Edit" else "Preview", small = true, variant = "outline",
					icon = if state.preview then "pencil" else "book-open", msg = "preview" },
			},
			state.confirm and ui.row {
				wrap = true, align = "center",
				ui.button { "Keep", small = true, variant = "ghost", msg = "keep" },
				ui.button { "Delete permanently", small = true, variant = "danger", asks = "Delete this note?",
					msg = { remove = note.id } },
			},
			state.overflow and ui.row {
				wrap = true, align = "center",
				ui.text { `{state.overflow}. Unsaved. Shorten the text or revert.`, wrap = true, tone = "danger" },
				ui.button { "Revert", small = true, variant = "outline", msg = "revert" },
			},
		},
		content,
		context(p, meta),
	}
end

return component {
	title = "Knowledge Reader", category = "Simple", icon = "book-open",
	description = "Markdown editor, local links and a computed vault briefing.",
	when = "Internal to knowledge-base.",
	props = {}, example = { preview = true },
	styles = {
		[".knowledge-header"] = { padding = { 12, 20 }, gap = 8, border = "bottom", border_color = "border" },
		[".knowledge-context"] = { padding = { 10, 20 }, gap = 4, border = "top", border_color = "border" },
		[".knowledge-entry"] = { padding = { 6, 8 }, radius = 6, gap = 8 },
		[".knowledge-entry:hover"] = { background = "list-hover" },
	},
	build = function(p: any): Element
		if p.preview then return ui.text "Linked notes" end
		if p.state.form then return form(p) end
		return ui.column {
			grow = true, width = 0, gap = "none",
			p.state.narrow and ui.row {
				shrink = false, padding = "small", align = "center",
				ui.button { "Library", icon = "panel-left", small = true, variant = "ghost", msg = "browse" },
				ui.text { p.vault.name, tone = "muted", size = "small", truncate = true },
				ui.spacer(), ui.button { icon = "square-pen", small = true, variant = "ghost", tooltip = "New note", msg = "new" },
			},
			if p.note then noteView(p) else brief(p),
		}
	end,
}
