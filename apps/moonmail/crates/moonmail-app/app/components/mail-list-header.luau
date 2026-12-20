local function left_list_header(state, mail, outgoing)
	mail = mail or {}
	if outgoing then
		return ui.row { height = 25, shrink = false, align = "center", class = "mail-list-header",
			ui.text { "Queued & Sent", size = "small", weight = "semibold", tone = "muted" },
		}
	end
	local opt = state and state.optimistic
	local mail_seq = mail.snapshot_seq or 0
	local sort_pending = opt ~= nil and mail_seq <= (opt.sort_seq or -1)
	local sorted = if sort_pending then opt.sort_field else mail.sort or "date"
	local ascending = if sort_pending then opt.sort_ascending == true else mail.ascending == true
	local buttons = {}
	for _, option in { { "date", "Date" }, { "sender", "From" }, { "subject", "Subject" } } do
		local active = sorted == option[1]
		table.insert(buttons, ui.row {
			height = 19, shrink = false, align = "center", class = "mail-sort-pill", selected = active,
			tooltip = "Sort by " .. option[2] .. (if active then " (click to reverse)" else ""),
			msg = { action = "sort", field = option[1] },
			ui.text { if sort_pending and active then option[2] .. "…" else option[2], size = "small", weight = if active then "semibold" else "normal" },
			if active then ui.icon { name = if ascending then "chevron-up" else "chevron-down", style = { font_size = 11 } } else nil,
		})
	end
	return ui.row { height = 25, shrink = false, align = "center", class = "mail-list-header",
		ui.text { "Sort", size = "small", tone = "muted" },
		ui.row { shrink = false, align = "center", style = { gap = 3 }, table.unpack(buttons) },
	}
end

return component { title = "Message list header", example = {}, build = left_list_header }
