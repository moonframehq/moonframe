-- In-app Keyboard Shortcuts sheet, rendered directly from `mail.keymap.actions`
-- (single source of truth in moonmail-core/src/keymap.rs).

local keymap = use "keymap"
local layout_button = use "layout-button"

local CATEGORY_ORDER = {
	"Navigation",
	"Triage & Filing",
	"Composing",
	"View & Layout",
	"Mailboxes & Sync",
	"Window & Help",
}

local SCOPE_LABELS = {
	global = "Global",
	mail_list = "Mail list",
	reader = "Reader",
	composer = "Composer",
	calendar = "Calendar",
}

local function keycap(label)
	return ui.row {
		shrink = false,
		align = "center",
		justify = "center",
		style = {
			padding = { 2, 7 },
			radius = 5,
			background = "foreground/10",
			border = "all",
			border_color = "foreground/16",
		},
		ui.text { label, size = "small", weight = "semibold" },
	}
end

local function scope_text(scopes)
	local names = {}
	for _, s in scopes or {} do
		table.insert(names, SCOPE_LABELS[s] or s)
	end
	return table.concat(names, " · ")
end

local function build(props)
	local mail = props.mail or {}
	local layout = props.layout or (mail.preferences or {}).layout or "mail"
	local actions = keymap { all = true, mail = mail } or {}
	local grouped = {}
	for _, item in actions do
		local cat = item.category or "Other"
		grouped[cat] = grouped[cat] or {}
		table.insert(grouped[cat], item)
	end

	local sections = {}
	for _, cat in CATEGORY_ORDER do
		local list = grouped[cat]
		if list and #list > 0 then
			local rows = {}
			for _, item in list do
				local caps = {}
				for idx, h in item.hints or {} do
					if idx > 1 then
						table.insert(caps, ui.text { "or", size = "small", tone = "muted" })
					end
					table.insert(caps, keycap(h))
				end
				table.insert(rows, ui.row {
					align = "center",
					shrink = false,
					style = { padding = { 5, 10 }, border = "bottom", border_color = "foreground/6" },
					ui.column {
						grow = true,
						gap = "none",
						ui.text { item.label or item.id, size = "small", weight = "medium" },
						ui.text { scope_text(item.scopes), size = "small", tone = "muted" },
					},
					ui.row { shrink = false, align = "center", gap = "small", table.unpack(caps) },
				})
			end
			table.insert(sections, ui.column {
				shrink = false,
				gap = "none",
				style = {
					background = "settings-card",
					radius = 10,
					border = "all",
					border_color = "foreground/8",
					clip = true,
				},
				ui.row {
					shrink = false,
					align = "center",
					style = { padding = { 7, 10 }, background = "foreground/4", border = "bottom", border_color = "foreground/8" },
					ui.text { cat, size = "small", weight = "semibold" },
				},
				table.unpack(rows),
			})
		end
	end

	local content = ui.column {
		grow = true,
		max_height = 640,
		gap = "none",
		ui.row {
			height = 48,
			shrink = false,
			align = "center",
			style = { padding = { 0, 16 }, border = "bottom", border_color = "foreground/10" },
			ui.icon { name = "keyboard", size = "small", tone = "accent" },
			ui.text { "Keyboard Shortcuts", weight = "bold" },
			ui.spacer {},
			ui.text { (mail.keymap and mail.keymap.platform) or "macOS", size = "small", tone = "muted" },
			layout_button { layout = layout, compact = true, variant = "ghost", label = "Guide", msg = "help-shortcuts-guide" },
			layout_button { layout = layout, compact = true, icon = "close", variant = "ghost", tooltip = "Close", msg = "shortcuts-close" },
		},
		ui.column {
			grow = true,
			scroll = true,
			gap = "normal",
			style = { padding = 16 },
			ui.text { "Single-key triage shortcuts work outside text fields. All shortcuts come from Moonmail's unified keymap.", size = "small", tone = "muted" },
			table.unpack(sections),
		},
	}

	local toggle_key = keymap { key = "help.shortcuts" }
	return ui.overlay {
		open = props.open == true,
		backdrop = true,
		place = "center",
		width = 620,
		dismiss = "shortcuts-close",
		keys = if toggle_key then { [toggle_key] = "shortcuts-close" } else nil,
		style = {
			background = "settings-window",
			padding = 0,
			radius = 14,
			border = "all",
			border_color = "foreground/14",
			shadow = "large",
			clip = true,
		},
		content = content,
	}
end

return component {
	title = "Keyboard Shortcuts Sheet",
	example = { open = true, mail = {} },
	build = build,
}
