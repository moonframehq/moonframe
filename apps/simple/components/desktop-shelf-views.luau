-- The list, inspector and receivers share one guarded message owner.
local icons = {
	audio = "file-music", video = "film", image = "image", note = "sticky-note",
	text = "file-text", document = "file-text", link = "link",
}

local function message(p: any, op: string, choice: any?, receiver: any?): any
	local item = p.selected.item
	return {
		op = op, version = p.version, item = item.id, revision = item.revision, offer = choice and choice.key,
		receiver = receiver and receiver.id, generation = receiver and receiver.generation,
	}
end

local function nav(p: any, id: string, title: string, icon: any): Element
	return ui.row {
		class = "shelf-tab", selected = p.session.tab == id, align = "center", shrink = false,
		accessibility_label = title, tooltip = title, msg = { tab = id, version = p.version },
		ui.icon { name = icon, size = 15 }, (not p.session.narrow or p.session.tab == id) and ui.text { title, size = "small", weight = "medium" },
	}
end

local function header(p: any): Element
	local tabs = { nav(p, "shelf", "Shelf", "layers") }
	if not p.data.scope then
		for _, destination in p.model.destinations do
			table.insert(tabs, nav(p, destination.id, destination.title, destination.icon))
		end
	end
	table.insert(tabs, nav(p, "history", "History", "history"))
	return ui.column {
		shrink = false, gap = "small", style = { padding = { 10, 14 }, border = "bottom", border_color = "border" },
		ui.row {
			align = "center", gap = "small",
			ui.row { grow = true, width = 0, ui.text { p.title, weight = "semibold", size = "large", truncate = true } },
			ui.badge { if not p.data.scope then "Local" elseif p.data.online then "Connected" else "Offline", tone = "muted" },
			p.session.canPick and ui.button {
				"Add files", icon = "plus", small = true, variant = "outline", msg = { op = "pick", version = p.version },
				tooltip = "Add filenames only for this session",
			},
		},
		ui.row { gap = "small", align = "center", scroll = "x", scrollbar = false, table.unpack(tabs) },
		p.data.status and ui.text { p.data.status, size = "small", truncate = true },
		p.session.notice and ui.text { p.session.notice, tone = "muted", size = "small", truncate = true },
	}
end

local function card(p: any, row: any): Element
	local item = row.item
	local label = if item then item.label else "Unavailable item"
	local icon: any = if row.done then "check" elseif item then icons[item.kind] or "file" else "archive"
	local detail = if row.event then row.event.description elseif row.done then "Completed"
		elseif item.state ~= "active" then p.model.states[item.state]
		else `{item.kind}  ·  {item.origin or item.representations[1]}`
	return ui.row {
		align = "center", class = "shelf-card", selected = not row.event and row == p.selected,
		accessibility_label = if row.event then `{label} · {detail}` else label, tooltip = label,
		msg = item and { op = "select", version = p.version, item = item.id, revision = item.revision },
		ui.row {
			align = "center", justify = "center", width = 34, height = 34, shrink = false,
			style = { background = if row.done then "success/12" else "accent/10", radius = 8 },
			ui.icon {
				name = icon,
				size = 17, tone = if row.done then "success" else "accent",
			},
		},
		ui.column {
			width = 0, grow = true, gap = "small",
			ui.text { label, weight = "medium", truncate = true },
			ui.text { detail, size = "small", tone = "muted", truncate = true },
		},
		item and item.pinned and not row.event and ui.icon { name = "pin", size = 14, tone = "accent" },
	}
end

local function list(p: any, full: boolean): Element
	local tab = p.session.tab
	local count = #p.rows
	local empty = if tab == "history" then "No activity yet" elseif tab == "shelf" then "Your shelf is empty"
		elseif tab == "tasks" then "Use Make task on a shelf item."
		elseif tab == "reading" then "Collect notes, documents or links here." else "Collect a shelf item here."
	return ui.column {
		width = if full then nil else 280, grow = full, shrink = false, gap = "none",
		style = { background = "sidebar", border = if full then nil else "right", border_color = "border" },
		ui.row {
			style = { padding = { 12, 14, 6, 14 } }, shrink = false, align = "center",
			ui.text { if tab == "history" then "Recent activity" elseif count == 1 then "1 item" else `{count} items`,
				size = "small", tone = "muted", weight = "semibold" },
		},
		if count == 0 then ui.column {
			grow = true, justify = "center", align = "center", padding = "normal",
			ui.icon { name = "inbox", size = 24, tone = "muted" }, ui.text { empty, tone = "muted", wrap = true },
		} else ui.list {
			id = "shelf-cards", grow = true, count = count, row_height = 62, scroll_to = { row = 1, seq = p.session.scroll },
			row = function(i: number) return card(p, p.rows[i]) end,
		},
		tab == "shelf" and p.session.canPick and ui.row {
			style = { padding = 12, gap = 8, border = "top", border_color = "border" }, shrink = false, align = "center",
			ui.icon { name = "import", tone = "muted", size = 16 },
			ui.text { "Drop files · names only", tone = "muted", size = "small" },
		},
	}
end

local function chooser(p: any, choice: any): Element
	local rows: { Element } = {}
	for _, receiver in choice.offer.receivers do
		local preferred = receiver == choice.favorite
		table.insert(rows, ui.row {
			align = "center", gap = "small",
			ui.row {
				class = "shelf-receiver", align = "center", grow = true, width = 0,
				msg = message(p, "deliver", choice, receiver), accessibility_label = `Send to {receiver.title}`,
				ui.icon { name = receiver.icon or "app-window", tone = "accent", size = 16 },
				ui.row { grow = true, width = 0, ui.text { receiver.title, weight = "medium", truncate = true } },
				ui.icon { name = "arrow-right", size = "small" },
			},
			ui.button {
				icon = if preferred then "star-off" else "star", variant = "ghost", small = true,
				tooltip = if preferred then "Ask each time" else `Prefer {receiver.title}`,
				msg = message(p, "prefer", choice, receiver),
			},
		})
	end
	return ui.column {
		gap = "small", shrink = false,
		ui.row {
			align = "center", ui.text { "Choose a destination", weight = "semibold" }, ui.spacer(),
			ui.button { "Cancel", small = true, variant = "ghost", msg = message(p, "cancel") },
		},
		ui.text { `{p.model.verbs[choice.offer.action]} · {choice.offer.representation}`, size = "small", tone = "muted" },
		ui.column { gap = "small", table.unpack(rows) },
		ui.text {
			if choice.favorite then `Preferred · {choice.favorite.title}` else "Star a destination to reuse it for this type.",
			size = "small", wrap = true, tone = "muted",
		},
	}
end

local function actions(p: any): Element
	local item = p.selected.item
	if p.session.confirm then
		local remove = p.session.confirm == "remove"
		local warning = if remove then "Remove this reference from the shelf? The original stays in place."
			else "Stop sharing this reference? The card will remain on the shelf."
		return ui.column {
			gap = "small", shrink = false, ui.text { warning, wrap = true, weight = "medium" },
			ui.row {
				gap = "small",
				ui.button { if remove then "Confirm removal" else "Confirm revoke", variant = "primary", msg = message(p, p.session.confirm) },
				ui.button { "Cancel", variant = "ghost", msg = message(p, "cancel") },
			},
		}
	end
	local buttons: { Element } = {}
	for _, choice in p.choices do
		if choice.key == p.session.choose then return chooser(p, choice) end
		local name = p.model.verbs[choice.offer.action]
		local favorite = choice.favorite
		local label = if favorite then `{name} → {favorite.title}` else name
		table.insert(buttons, ui.row {
			gap = "small", align = "center",
			ui.row {
				class = "shelf-receiver", align = "center", width = 0, grow = true,
				accessibility_label = label, msg = message(p, if favorite then "quick" else "choose", choice, favorite),
				ui.icon { name = if favorite then "star" elseif choice.offer.action == "task" then "square-check" else "send", size = 16, tone = "accent" },
				ui.column {
					width = 0, grow = true, gap = "none", ui.text { label, weight = "medium", truncate = true },
					p.data.scope and ui.text { choice.offer.representation, size = "small", tone = "muted", truncate = true },
				},
				ui.icon { name = "chevron-right", size = "small" },
			},
			favorite and ui.button { icon = "ellipsis", tooltip = `Choose another for {name}`,
				small = true, variant = "ghost", msg = message(p, "choose", choice) },
		})
	end
	local explanation = if item.state ~= "active" then "Only active items can be sent."
		elseif not p.data.online then "Reconnect to hand off this item."
		elseif not p.data.allowed.invoke then "Read-only handoff list." else "No compatible receiver."
	return ui.column {
		gap = "normal", shrink = false,
		ui.text { "Actions", weight = "semibold" },
		if #buttons == 0 then ui.text { explanation, tone = "muted", wrap = true }
			else ui.column { gap = "small", table.unpack(buttons) },
		ui.row {
			align = "center", gap = "small",
			p.data.allowed.revoke and item.state == "active" and ui.button {
				"Revoke", icon = "ban", small = true, variant = "ghost", msg = message(p, "revoke"),
			},
			p.data.allowed.remove and ui.button { "Remove", icon = "trash-2", small = true, variant = "ghost", msg = message(p, "remove") },
		},
	}
end

local function receipt(p: any): Element
	local tab, done = p.session.tab, p.selected.done
	local title = if tab == "tasks" then "Task" elseif tab == "reading" then "Reading list" else "Board"
	return ui.column {
		gap = "normal", shrink = false,
		ui.text { `{title} · linked from Shelf`, weight = "semibold" },
		ui.row {
			gap = "small",
			tab == "tasks" and ui.button { if done then "Reopen task" else "Complete task", icon = "check", msg = message(p, "toggle") },
			tab == "reading" and ui.button { if done then "Mark unread" else "Mark read", icon = "book-open", msg = message(p, "toggle") },
		},
		ui.row {
			gap = "small",
			ui.button { "View source", small = true, variant = "outline", msg = message(p, "source") },
			ui.button { "Clear here", small = true, variant = "ghost", msg = message(p, "dismiss") },
		},
	}
end

local function inspector(p: any): Element
	local item = p.selected.item
	local source = p.session.tab == "shelf"
	return ui.column {
		grow = true, width = 0, gap = "normal", scroll = "y", style = { padding = 18 },
		p.session.narrow and ui.row {
			ui.button { "All items", icon = "arrow-left", variant = "ghost", small = true, msg = message(p, "back") },
		},
		ui.column {
			shrink = false, gap = "normal", style = { padding = 16, radius = 12, background = "card", border = true, border_color = "border" },
			ui.row {
				align = "center", gap = "small",
				ui.icon { name = icons[item.kind] or "file", size = 22, tone = "accent" },
				ui.text { item.kind, weight = "medium", truncate = true },
				ui.badge { p.model.states[item.state], tone = if item.state == "active" then "success" else "warning" },
				ui.spacer(),
				source and p.data.allowed.pin and ui.button {
					icon = if item.pinned then "pin-off" else "pin", tooltip = if item.pinned then "Unpin" else "Pin",
					small = true, variant = "ghost", msg = message(p, "pin"),
				},
			},
			ui.text { item.label, size = "large", weight = "semibold", wrap = true },
			item.state == "active" and item.text and ui.text { item.text, wrap = true },
			item.private and ui.text { "Filename only · private to this session", wrap = true, tone = "muted", size = "small" },
			ui.text { table.concat(item.representations, "  ·  "), tone = "muted", size = "small", wrap = true },
			ui.text { `{item.origin or "Shelf"}  ·  Revision {item.revision}`, size = "small", tone = "muted", truncate = true },
		},
		if source then actions(p) else receipt(p),
	}
end

return component {
	example = { preview = true },
	styles = {
		[".shelf-tab"] = { padding = { 6, 9 }, radius = 7, gap = 6 },
		[".shelf-tab:hover"] = { background = "list-hover" },
		[".shelf-tab:selected"] = { background = "accent/12", color = "accent" },
		[".shelf-card"] = { padding = { 10, 14 }, gap = 10, border = "left", border_color = "sidebar" },
		[".shelf-card:hover"] = { background = "list-hover" },
		[".shelf-card:selected"] = { background = "accent/10", border_color = "accent" },
		[".shelf-receiver"] = { padding = 12, gap = 10, radius = 9, border = true, border_color = "border" },
		[".shelf-receiver:hover"] = { background = "accent/8", border_color = "accent/50" },
	},
	build = function(p: any): Element
		if p.preview then return ui.text "Shelf views" end
		local detail = p.selected ~= nil
		return ui.column {
			grow = true, gap = "none", drop = if p.session.canPick then { dropped = true } else nil,
			header(p),
			ui.row {
				grow = true, gap = "none", align = "stretch",
				(not detail or not p.session.narrow) and list(p, not detail),
				detail and inspector(p),
			},
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
		}
	end,
}
