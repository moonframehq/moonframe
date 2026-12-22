-- Shared ⌘K Command & Search Palette overlay rendered across all layouts.

local keymap = use "keymap"
local function khint(mail, id) return keymap { hint = id, mail = mail } end

local function kcap(text)
	return ui.row { height = 19, shrink = false, align = "center", justify = "center", class = "zen-kcap",
		ui.text { text, style = { font_size = 10.5, weight = "medium", color = "muted-foreground" } },
	}
end

return component {
	example = {},
	title = "Command palette",
	build = function(ctx)
		if not ctx or not ctx.state or ctx.state.zen_palette ~= true then return ui.column {} end
		local state, mail = ctx.state, ctx.mail
		local layout = ctx.layout or "mail"
		local q = string.lower(state.query or "")
		local commands = {
			{ label = "Compose New Message", keys = { khint(mail, "mail.compose") }, msg = "compose" },
			{ label = "Go to Mailbox…", keys = { khint(mail, "mailbox.go_to") }, msg = "mailbox-chooser" },
			{ label = if layout == "zen" then "Toggle Folders Sheet" else "Toggle Sidebar", keys = { khint(mail, "view.toggle_sidebar") }, msg = "toggle-sidebar" },
		}
		if layout == "zen" then
			table.insert(commands, { label = "Toggle Correspondence Drawer", keys = {}, msg = "zen-correspondence" })
		end
		for _, item in {
			{ label = "Toggle Assistant", keys = { khint(mail, "view.toggle_agent") }, msg = "toggle-agent" },
			{ label = "Open Calendars", keys = {}, msg = "calendars" },
			{ label = "Open Drafts", keys = {}, msg = "drafts" },
			{ label = "Open People", keys = {}, msg = "people" },
			{ label = "Keyboard Shortcuts", keys = { khint(mail, "help.shortcuts") }, msg = "help-shortcuts" },
			{ label = "Open Settings…", keys = { khint(mail, "app.settings") }, msg = "settings" },
		} do
			table.insert(commands, item)
		end
		for _, target in {
			{ id = "mailmate", label = "Switch Layout → MailMate", key = khint(mail, "view.layout_mailmate") },
			{ id = "mail", label = "Switch Layout → Mail.app", key = khint(mail, "view.layout_mail") },
			{ id = "moonmail", label = "Switch Layout → Moonmail", key = khint(mail, "view.layout_moonmail") },
			{ id = "zen", label = "Switch Layout → Zen", key = khint(mail, "view.layout_zen") },
		} do
			if target.id ~= layout then
				table.insert(commands, { label = target.label, keys = { target.key }, msg = { action = "layout", value = target.id } })
			end
		end
		local rows = {}
		for _, cmd in commands do
			if q == "" or string.find(string.lower(cmd.label), q, 1, true) then
				local caps = {}
				for _, cap in cmd.keys do table.insert(caps, kcap(cap)) end
				table.insert(rows, ui.row {
					height = 36, shrink = false, align = "center", class = "zen-palette-row", cursor = "pointer",
					msg = cmd.msg,
					ui.column { grow = true, ui.text { cmd.label, style = { font_size = 13 } } },
					ui.row { shrink = false, align = "center", style = { gap = 4 }, table.unpack(caps) },
				})
			end
		end
		local total_rows = #rows + (if q ~= "" then 1 else 0)
		local list_height = math.min(300, math.max(1, total_rows) * 37 + 12)
		return ui.overlay {
			open = state.zen_palette == true,
			dismiss = "zen-close-overlays",
			place = "top",
			backdrop = true,
			width = 560,
			class = "zen-palette",
			keys = { escape = "zen-close-overlays" },
			content = ui.column { shrink = false, gap = "none",
				ui.row { align = "center", shrink = false, class = "zen-palette-input-row",
					ui.icon { name = "search", style = { font_size = 15, color = "muted-foreground" } },
					ui.input {
						id = "zen-palette-input-" .. tostring(state.zen_palette_gen or 0),
						class = "zen-palette-input",
						grow = true,
						value = state.query,
						placeholder = "Search mail or run a command…",
						focus = true,
						change = "query",
						submit = { action = "search", scope = "all" },
						keys = { escape = "zen-close-overlays" },
					},
					kcap("Esc"),
				},
				ui.column { scroll = true, style = { padding = 6, gap = 1, height = list_height },
					if q ~= "" then
						ui.row {
							height = 36, shrink = false, align = "center", class = "zen-palette-row", selected = true, cursor = "pointer",
							msg = { action = "search", value = state.query, scope = "all" },
							ui.icon { name = "search", style = { font_size = 13, color = "accent" } },
							ui.column { grow = true, ui.text { "Search all messages for “" .. state.query .. "”", style = { font_size = 13, weight = "medium" } } },
							kcap("↩"),
						}
					else nil,
					table.unpack(rows),
				},
			},
		}
	end,
}
