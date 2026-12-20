-- Shared ⌘K Command & Search Palette overlay rendered across all layouts.

local hint = use "shortcut-hint"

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
		local state = ctx.state
		local layout = ctx.layout or "mail"
		local q = string.lower(state.query or "")
		local commands = {
			{ label = "Compose New Message", keys = { "⌘N" }, msg = "compose" },
			{ label = "Go to Mailbox…", keys = { "⌘L" }, msg = "mailbox-chooser" },
			{ label = if layout == "zen" then "Toggle Folders Sheet" else "Toggle Sidebar", keys = { "⌥⌘S" }, msg = "toggle-sidebar" },
		}
		if layout == "zen" then
			table.insert(commands, { label = "Toggle Correspondence Drawer", keys = {}, msg = "zen-correspondence" })
		end
		for _, item in {
			{ label = "Toggle Assistant", keys = { "⌘J" }, msg = "toggle-agent" },
			{ label = "Open Calendars", keys = {}, msg = "calendars" },
			{ label = "Open Drafts", keys = {}, msg = "drafts" },
			{ label = "Open People", keys = {}, msg = "people" },
			{ label = "Open Settings…", keys = { "⌘," }, msg = "settings" },
		} do
			table.insert(commands, item)
		end
		for _, target in {
			{ id = "mailmate", label = "Switch Layout → MailMate", key = "⌘1" },
			{ id = "mail", label = "Switch Layout → Mail.app", key = "⌘2" },
			{ id = "moonmail", label = "Switch Layout → Moonmail", key = "⌘3" },
			{ id = "zen", label = "Switch Layout → Zen", key = "⌘4" },
		} do
			if target.id ~= layout then
				table.insert(commands, { label = target.label, keys = { target.key }, msg = { action = "layout", value = target.id } })
			end
		end
		local rows = {}
		for _, cmd in commands do
			if q == "" or string.find(string.lower(cmd.label), q, 1, true) then
				local caps = {}
				for _, cap in cmd.keys do table.insert(caps, kcap(hint { cap, mail = ctx.mail })) end
				table.insert(rows, ui.row {
					height = 36, shrink = false, align = "center", class = "zen-palette-row", cursor = "pointer",
					msg = cmd.msg,
					ui.column { grow = true, ui.text { cmd.label, style = { font_size = 13 } } },
					ui.row { shrink = false, align = "center", style = { gap = 4 }, table.unpack(caps) },
				})
			end
		end
		return ui.overlay {
			open = state.zen_palette == true,
			dismiss = "zen-close-overlays",
			place = "top",
			backdrop = true,
			width = 560,
			keys = { escape = "zen-close-overlays" },
			content = ui.column { shrink = false, gap = "none", class = "zen-palette", style = { margin = { 72, 0, 0, 0 } },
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
				ui.column { scroll = true, style = { padding = 6, gap = 1, height = 300 },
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
