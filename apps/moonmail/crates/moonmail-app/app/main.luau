local workspace = use "mail-workspace"
local ROW = 22
local DEFAULT_COLUMNS = { { field = "sender", width = 220, visible = true }, { field = "subject", width = 0, visible = true }, { field = "date", width = 156, visible = true } }
local COLUMN_LABELS = { sender = "From", subject = "Subject", date = "Date", recipients = "To", spamsieve_score = "SpamSieve Score" }
local COLUMN_DEFAULTS = { sender = 220, date = 156, recipients = 220, spamsieve_score = 115 }
local RELATED_DATE_DEFAULT = 106
local MIN_COL_WIDTH = 64
local MAX_COL_WIDTH = 520
local MAX_FIXED_TOTAL = 1200
local HANDLE_W = 5

local function effective_col_width(field, base_width, related, state, mail)
	if state and state.col_drag and state.col_drag.related == related and state.col_drag.field == field then
		return state.col_drag.width
	end
	if related then
		return (state and state.related_date_width) or RELATED_DATE_DEFAULT
	end
	if state and state.col_pending and state.col_pending.field == field and state.col_pending.base == mail.columns_key then
		return state.col_pending.width
	end
	return base_width
end

local function columns(mail, related, state)
	if related then
		return {
			{ field = "subject", width = 0 },
			{ field = "date", width = effective_col_width("date", RELATED_DATE_DEFAULT, true, state, mail) },
		}
	end
	local visible = {}
	for _, column in (mail.preferences or {}).columns or DEFAULT_COLUMNS do
		if column.visible then
			local width = if column.field == "subject" then 0 else effective_col_width(column.field, column.width, false, state, mail)
			table.insert(visible, { field = column.field, width = width, visible = true })
		end
	end
	return visible
end

local function cell(text, width, is_heading, tone, last, extra_class, color)
	local cls = if is_heading then (if last then "mail-table-heading-cell mail-table-heading-last" else "mail-table-heading-cell") else "mail-table-cell"
	if extra_class then cls ..= " " .. extra_class end
	return ui.column {
		width = width,
		gap = "none",
		grow = width == nil,
		shrink = width == nil,
		justify = "center",
		class = cls,
		ui.text { text, truncate = true, tone = if color then nil else tone, style = if color then { color = color } else nil, weight = if is_heading then "semibold" else "normal" },
	}
end

local function adaptive_date_parts(mail, width, font_size, related)
	local fmt = mail.date_fmt
	if not fmt then
		return string.sub(mail.date_label or "", 6, if related then 16 else 22), nil
	end
	local w = width or 156
	local em = math.max(font_size or 12, 8)
	local chars = (w - 14) / (em * 0.62)
	if chars >= 25 then
		return fmt.full, fmt.time
	elseif chars >= 19 then
		return fmt.medium, fmt.time
	elseif chars >= 15 then
		return fmt.short, fmt.time
	elseif chars >= 11 then
		if fmt.relative then return fmt.relative, nil end
		if chars >= 12.5 then return fmt.medium, nil end
		return fmt.short, nil
	else
		return fmt.compact, nil
	end
end

local function date_cell(mail, width, font_size, related, color)
	local left, right = adaptive_date_parts(mail, width, font_size, related)
	if not right then
		return cell(left, width, false, nil, nil, nil, color)
	end
	local text_style = if color then { color = color } else nil
	return ui.row {
		width = width,
		shrink = false,
		align = "center",
		gap = "small",
		class = "mail-table-cell",
		ui.column { grow = true, shrink = true, ui.text { left, truncate = true, style = text_style } },
		ui.text { right, style = text_style },
	}
end

local function heading(label, width, field, related, state, mail, extra_class)
	local opt = state and state.optimistic
	local mail_seq = mail.snapshot_seq or 0
	local sort_pending = opt ~= nil and (if related then mail_seq <= (opt.related_sort_seq or -1) else mail_seq <= (opt.sort_seq or -1))
	local sorted = if sort_pending then (if related then opt.related_sort_field else opt.sort_field)
		elseif related then mail.related_sort
		else mail.sort or "date"
	local ascending = if sort_pending then (if related then opt.related_sort_ascending else opt.sort_ascending)
		elseif related then mail.related_ascending
		else mail.ascending
	local cls = "mail-table-heading-cell"
	if extra_class then cls ..= " " .. extra_class end
	return ui.row {
		width = width,
		grow = width == nil,
		shrink = width == nil,
		align = "center",
		gap = "none",
		class = cls,
		msg = if related then { action = "related_sort", field = field, anchor = mail.anchor } else { action = "sort", field = field },
		ui.column { grow = true, shrink = true, ui.text { if sort_pending and sorted == field then label .. " · Sorting…" else label, truncate = true, weight = "semibold" } },
		if sorted == field then ui.icon { name = if ascending then "chevron-up" else "chevron-down", size = "small" } else nil,
	}
end

local function col_handle(field, width, sign, related, active, base, other_fixed)
	return ui.row {
		width = HANDLE_W,
		shrink = false,
		justify = "center",
		class = if active then "mail-col-handle mail-col-handle-active" else "mail-col-handle",
		cursor = "col-resize",
		pointer = {
			col_resize = field,
			start = width,
			sign = sign,
			related = related,
			base = base,
			other_fixed = other_fixed,
		},
		ui.column { width = 1, shrink = false, class = "mail-col-handle-line" },
	}
end

local function table_header(related, state, mail)
	local headings = {}
	local layout = columns(mail, related, state)
	local subject_idx = #layout + 1
	local total_fixed = 0
	for index, column in layout do
		if column.field == "subject" then
			subject_idx = index
		else
			total_fixed += column.width
		end
	end
	local drag = state and state.col_drag
	local base = mail.columns_key or ""
	for index, column in layout do
		local is_subject = column.field == "subject"
		local before_subject = index < subject_idx
		local after_subject = index > subject_idx
		local active = drag ~= nil and drag.related == related and drag.field == column.field
		local other_fixed = total_fixed - column.width
		local inner_width = if is_subject then nil else math.max(1, column.width - HANDLE_W)
		local extra_class = if is_subject then "mail-table-heading-no-border"
			elseif before_subject then "mail-table-heading-trim-right"
			else "mail-table-heading-trim-left"
		local node = if column.field == "recipients" or column.field == "spamsieve_score" then cell(COLUMN_LABELS[column.field], inner_width, true, nil, false, extra_class)
			else heading(COLUMN_LABELS[column.field], inner_width, column.field, related, state, mail, extra_class)
		if after_subject then
			table.insert(headings, col_handle(column.field, column.width, -1, related, active, base, other_fixed))
			table.insert(headings, node)
		elseif before_subject then
			table.insert(headings, node)
			table.insert(headings, col_handle(column.field, column.width, 1, related, active, base, other_fixed))
		else
			table.insert(headings, node)
		end
	end
	return ui.row { height = 25, shrink = false, gap = "none", class = "mail-table-heading",
		if not related then ui.row { width = 24, shrink = false, align = "center", justify = "center", class = "mail-table-heading-cell", style = { padding = 0 }, tooltip = "Checked for bulk actions", ui.icon { name = "square-check", size = "small" } } else nil,
		if not related then cell("●", 24, true) else nil,
		if not related then ui.row { width = 24, shrink = false, align = "center", justify = "center", class = "mail-table-heading-cell", style = { padding = 0 }, tooltip = "Flagged", ui.icon { name = "app-flag", size = "small" } } else nil,
		if not related then ui.row { width = 22, shrink = false, align = "center", justify = "center", class = "mail-table-heading-cell", tooltip = "Attachments", ui.icon { name = "paperclip", size = "small" } } else nil,
		table.unpack(headings),
	}
end

local function thread_disclosure(mail, on_bright)
	if not mail.branch and (mail.thread_count or 1) <= 1 then return nil end
	return ui.row { width = 20, height = ROW, align = "center", justify = "center", tooltip = if mail.expanded then "Collapse replies" else "Expand replies",
		cursor = "pointer",
		pointer = { row_disclosure = { action = if mail.branch then "thread_branch" else "expand", group = mail.group, id = mail.id } },
		ui.icon { name = if mail.expanded then "chevron-down" else "chevron-right", size = "small", style = if on_bright then { color = "#ffffffc8" } else nil } }
end

local function rows(messages, selected_id, multi_selected, related, key, threaded, layout, outgoing, font_size, scroll_to, follow_bottom, loading, opt_mut)
	local items = messages or {}
	if #items == 0 then
		return ui.column { grow = true, padding = "large", justify = "center", align = "center",
			ui.text { if loading then "Loading…" elseif related then "No related messages" else "No messages", tone = "muted" },
		}
	end
	local disclosure = "subject"
	for _, column in layout do if column.field == "sender" then disclosure = "sender" end end
	return ui.list {
		id = (if related then "related-" else "messages-") .. key,
		count = #items, row_height = ROW, grow = true,
		follow = follow_bottom,
		scrollbar = "always",
		scroll_to = scroll_to,
		row = function(i)
			local mail = items[i]
			if mail.thread_pager then
				return ui.row { key = "pager-" .. tostring(mail.id), height = ROW, shrink = false, gap = "normal", align = "center", padding = "none", class = "mail-table-row",
					ui.column { width = 74 }, ui.text { "Replies", tone = "muted" },
					ui.row { height = ROW, msg = { action = "thread_first", id = mail.id, cursor = mail.thread_cursor }, to = "provider:mail", ui.text { "First", tone = "accent" } },
					if mail.thread_more then ui.row { height = ROW, msg = { action = "thread_next", id = mail.id, cursor = mail.thread_cursor }, to = "provider:mail", ui.text { "Next 100", tone = "accent" } } else ui.text { "End of thread", tone = "muted" },
				}
			end
			local row_key = tostring(mail.id)
			local unread = mail.unread
			local starred = mail.starred
			local hidden = false
			if opt_mut then
				if opt_mut.unread[row_key] ~= nil then unread = opt_mut.unread[row_key] end
				if opt_mut.starred[row_key] ~= nil then starred = opt_mut.starred[row_key] end
				hidden = opt_mut.hidden[row_key] == true
			end
			local is_selected = if multi_selected then mail.checked == true else selected_id == mail.id
			local bright = is_selected and not related
			local text_color = if bright then (if hidden then "#ffffffa8" else "#ffffff") else nil
			local cells = {}
			for _, column in layout do
				local width = if column.width == 0 then nil else column.width
				if column.field == "date" then
					table.insert(cells, date_cell(mail, width, font_size, related, text_color))
				else
					local value = mail[column.field] or ""
					if column.field == "subject" and threaded and (mail.thread_count or 1) > 1 then value ..= "  (" .. tostring(mail.thread_count) .. ")" end
					if not related and threaded and column.field == disclosure then
						table.insert(cells, ui.row {
							width = width,
							grow = width == nil,
							shrink = width == nil,
							align = "center",
							gap = "none",
							class = "mail-table-cell",
							style = { padding = 0 },
							ui.row { width = 20 + math.min(mail.depth or 0, 5) * 14, shrink = false, justify = "end", align = "center",
								thread_disclosure(mail, bright),
							},
							cell(value, nil, false, if hidden then "muted" else nil, nil, nil, text_color),
						})
					else
						table.insert(cells, cell(value, width, false, if hidden then "muted" else nil, nil, nil, text_color))
					end
				end
			end
			local row_class = if bright then "mail-table-row-primary-selected" elseif i % 2 == 0 then "mail-table-row mail-table-row-even" else "mail-table-row"
			return ui.row {
				key = row_key,
				height = ROW, shrink = false, gap = "none", padding = "none",
				class = row_class,
				selected = is_selected,
				cursor = if outgoing then nil else "pointer",
				msg = if outgoing then { action = "outbox_select", id = mail.id } else nil,
				pointer = if outgoing then nil else { row_click = mail.id, related = related },
				if not related and not outgoing then ui.row { width = 24, shrink = false, align = "center", justify = "center", cursor = "pointer", pointer = { row_checkbox = mail.id }, tooltip = "Select this message for a bulk move (a thread row selects only its representative)", ui.icon { name = if mail.checked then "square-check" else "square", size = "small", tone = if bright then nil elseif mail.checked then "accent" else "muted", style = if bright then { color = if mail.checked then "#ffffff" else "#ffffffc8" } else nil } } else nil,
				if not related and not outgoing then cell(if unread then "●" else "", 24, false, if bright then nil else "accent", nil, nil, if bright then "#ffffff" else nil) else nil,
				if not related and not outgoing then ui.row { width = 24, shrink = false, align = "center", justify = "center", if starred then ui.icon { name = "app-flag", style = { font_size = 13, color = if bright then "flag-selected" else "flag" } } else nil } else nil,
				if not related and not outgoing then ui.row { width = 22, shrink = false, align = "center", justify = "center", if mail.attachments then ui.icon { name = "paperclip", size = "small", tone = if bright then nil else "muted", style = if bright then { color = "#ffffffc8" } else nil } else nil } else nil,
				table.unpack(cells),
			}
		end,
	}
end

local function mail_app_rows(messages, selected_id, multi_selected, key, threaded, outgoing, list_font_size, scroll_to, follow_bottom, opt_mut)
	local items = messages or {}
	if #items == 0 then
		return ui.column { grow = true, padding = "large", justify = "center", align = "center",
			ui.text { "No messages", tone = "muted" },
		}
	end
	local font_size = list_font_size or 12
	local card_height = math.max(50, font_size * 4 + 2)
	local sender_size = font_size + 1
	local meta_size = math.max(10, font_size - 1)
	return ui.list {
		id = "mail-cards-" .. key,
		count = #items, row_height = card_height, grow = true,
		follow = follow_bottom,
		scrollbar = "always",
		scroll_to = scroll_to,
		row = function(i)
			local mail = items[i]
			if mail.thread_pager then
				return ui.row { key = "pager-" .. tostring(mail.id), height = card_height, shrink = false, gap = "normal", align = "center", class = "mail-card-row",
					ui.text { "Replies", tone = "muted" },
					ui.row { msg = { action = "thread_first", id = mail.id, cursor = mail.thread_cursor }, to = "provider:mail", ui.text { "First", tone = "accent" } },
					if mail.thread_more then ui.row { msg = { action = "thread_next", id = mail.id, cursor = mail.thread_cursor }, to = "provider:mail", ui.text { "Next 100", tone = "accent" } } else ui.text { "End of thread", tone = "muted" },
				}
			end
			local row_key = tostring(mail.id)
			local unread = mail.unread
			local starred = mail.starred
			if opt_mut then
				if opt_mut.unread[row_key] ~= nil then unread = opt_mut.unread[row_key] end
				if opt_mut.starred[row_key] ~= nil then starred = opt_mut.starred[row_key] end
			end
			local subject = mail.subject or ""
			if threaded and (mail.thread_count or 1) > 1 then subject ..= "  (" .. tostring(mail.thread_count) .. ")" end
			local date = if mail.date_fmt then mail.date_fmt.compact else string.sub(mail.date_label or "", 6, 16)
			local thread_width = if threaded then 20 + math.min(mail.depth or 0, 5) * 12 else 0
			local marker_width = if mail.checked then 14 else 7
			local subject_pad = marker_width + 6 + (if threaded then thread_width + 6 else 0)
			local is_selected = if multi_selected then mail.checked == true else selected_id == mail.id
			return ui.column { key = row_key, height = card_height, shrink = false, justify = "center", class = if is_selected then "mail-card-row-selected" else "mail-card-row", selected = is_selected,
				cursor = if outgoing then nil else "pointer",
				msg = if outgoing then { action = "outbox_select", id = mail.id } else nil,
				pointer = if outgoing then nil else { row_click = mail.id, related = false },
				ui.row { align = "center", shrink = false, style = { gap = 6 },
					if threaded then ui.row { width = thread_width, shrink = false, justify = "end", align = "center", thread_disclosure(mail, is_selected) } else nil,
					if mail.checked then ui.row { width = marker_width, shrink = false, align = "center", justify = "center", cursor = "pointer", pointer = { row_checkbox = mail.id }, tooltip = "Uncheck message", ui.icon { name = "square-check", tone = if is_selected then nil else "accent", style = { font_size = meta_size, color = if is_selected then "#ffffff" else nil } } }
					elseif unread then ui.row { width = marker_width, height = 7, shrink = false, style = { background = if is_selected then "#ffffff" else "accent", radius = 999 } }
					else ui.row { width = marker_width, shrink = false },
					ui.column { grow = true, ui.text { mail.sender or "", truncate = true, style = { font_size = sender_size, weight = if unread then "bold" else "semibold", color = if is_selected then "#ffffff" else nil } } },
					if mail.attachments then ui.icon { name = "paperclip", style = { font_size = meta_size, color = if is_selected then "#ffffffd8" else "muted-foreground" } } else nil,
					if starred then ui.icon { name = "app-flag", style = { font_size = meta_size, color = if is_selected then "flag-selected" else "flag" } } else nil,
					if outgoing then ui.text { mail.delivery, size = "small", tone = if is_selected then nil else "muted", style = if is_selected then { color = "#ffffffd8" } else nil } else nil,
					ui.text { date, style = { font_size = meta_size, color = if is_selected then "#ffffffd8" else "muted-foreground" } },
				},
				ui.row { align = "center", shrink = false, style = { gap = 6, padding = { 0, 0, 0, subject_pad } },
					ui.column { grow = true, ui.text { subject, truncate = true, style = { font_size = font_size, color = if is_selected then "#ffffffe6" elseif unread then "foreground" else "muted-foreground" } } },
					if mail.spamsieve_score then ui.text { "Score " .. mail.spamsieve_score, size = "small", tone = if is_selected then nil else "muted", style = if is_selected then { color = "#ffffffd8" } else nil } else nil,
				},
			}
		end,
	}
end

local function left_list_header(state, mail, outgoing)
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

-- Last observed committed mail snapshot metadata for Frame-0 optimistic state
-- reconciliation when `update` runs before `provider:mail` publishes.
local observed = {
	seq = 0,
	write_gen = 0,
	selected_id = nil,
	selected_starred = false,
	selected_unread = false,
	move_selection = {},
	mark_read = true,
	in_folder_or_inbox = false,
	in_trash = false,
	layout = "mail",
}

local function new_optimistic()
	return {
		nav_seq = -1,
		clear_checked_seq = -1,
		selected_id = nil,
		scope = nil,
		sort_seq = -1,
		sort_field = nil,
		sort_ascending = false,
		related_sort_seq = -1,
		related_sort_field = nil,
		related_sort_ascending = false,
		mut_seq = -1,
		mut_write_gen = -1,
		unread = {},
		starred = {},
		hidden = {},
	}
end

local function reset_stale_mutations(opt)
	if observed.seq > (opt.mut_seq or -1) or observed.write_gen > (opt.mut_write_gen or -1) then
		opt.unread = {}
		opt.starred = {}
		opt.hidden = {}
	end
end

local function apply_optimistic_action(state, msg)
	local opt = state.optimistic
	if not opt then
		opt = new_optimistic()
		state.optimistic = opt
	end
	local act = msg.action
	if act == "select" and msg.id then
		if msg.shift or msg.secondary then
			opt.clear_checked_seq = -1
			return
		end
		opt.selected_id = msg.id
		opt.nav_seq = observed.seq
		opt.clear_checked_seq = observed.seq
		if observed.mark_read then
			reset_stale_mutations(opt)
			opt.unread[tostring(msg.id)] = false
			opt.mut_seq = observed.seq
			opt.mut_write_gen = observed.write_gen
		end
	elseif act == "related" then
		if msg.shift or msg.secondary then
			opt.clear_checked_seq = -1
		else
			opt.clear_checked_seq = observed.seq
		end
	elseif act == "select_all" or act == "toggle_selection" then
		opt.clear_checked_seq = -1
	elseif act == "clear_selection" then
		opt.clear_checked_seq = observed.seq
	elseif act == "inbox" or act == "folder" or act == "account" then
		opt.scope = { kind = act, id = msg.id, account = msg.account }
		opt.selected_id = nil
		opt.nav_seq = observed.seq
		opt.clear_checked_seq = observed.seq
	elseif act == "sort" and msg.field then
		local cur_field = if observed.seq <= (opt.sort_seq or -1) and opt.sort_field then opt.sort_field else (observed.sort or "date")
		local cur_asc = if observed.seq <= (opt.sort_seq or -1) and opt.sort_field then opt.sort_ascending else (observed.ascending == true)
		opt.sort_field = msg.field
		opt.sort_ascending = if msg.field == cur_field then not cur_asc else msg.field ~= "date"
		opt.sort_seq = observed.seq
	elseif act == "related_sort" and msg.field then
		local cur_field = if observed.seq <= (opt.related_sort_seq or -1) and opt.related_sort_field then opt.related_sort_field else (observed.related_sort or "date")
		local cur_asc = if observed.seq <= (opt.related_sort_seq or -1) and opt.related_sort_field then opt.related_sort_ascending else (observed.related_ascending == true)
		opt.related_sort_field = msg.field
		opt.related_sort_ascending = if msg.field == cur_field then not cur_asc else msg.field ~= "date"
		opt.related_sort_seq = observed.seq
	elseif act == "star" and observed.selected_id then
		reset_stale_mutations(opt)
		local key = tostring(observed.selected_id)
		local current = if opt.starred[key] ~= nil then opt.starred[key] else observed.selected_starred
		opt.starred[key] = not current
		opt.mut_seq = observed.seq
		opt.mut_write_gen = observed.write_gen
	elseif act == "unread" and observed.selected_id then
		reset_stale_mutations(opt)
		local key = tostring(observed.selected_id)
		local current = if opt.unread[key] ~= nil then opt.unread[key] else observed.selected_unread
		opt.unread[key] = not current
		opt.mut_seq = observed.seq
		opt.mut_write_gen = observed.write_gen
	elseif act == "selection_flag" then
		reset_stale_mutations(opt)
		local targets = msg.messages or observed.move_selection or {}
		for _, id in targets do
			local key = tostring(id)
			if msg.kind == "seen" then
				opt.unread[key] = not msg.value
			elseif msg.kind == "flagged" then
				opt.starred[key] = msg.value == true
			end
		end
		opt.mut_seq = observed.seq
		opt.mut_write_gen = observed.write_gen
	elseif act == "archive_messages" and observed.in_folder_or_inbox then
		reset_stale_mutations(opt)
		local targets = observed.move_selection
		if #targets == 0 and observed.selected_id then targets = { observed.selected_id } end
		for _, id in targets do opt.hidden[tostring(id)] = true end
		opt.mut_seq = observed.seq
		opt.mut_write_gen = observed.write_gen
	elseif act == "trash_messages" and not observed.in_trash then
		reset_stale_mutations(opt)
		local targets = observed.move_selection
		if #targets == 0 and observed.selected_id then targets = { observed.selected_id } end
		for _, id in targets do opt.hidden[tostring(id)] = true end
		opt.mut_seq = observed.seq
		opt.mut_write_gen = observed.write_gen
	end
end

-- Menu commands that start a draft (or a redirect) from the selected message.
local COMPOSE_FROM_MESSAGE = { reply = true, reply_all = true, reply_list = true, forward = true, forward_text = true, forward_attachment = true, redirect = true }
local GUIDE = "https://github.com/moonframehq/moonmail/blob/main/docs/guide.md"
local HELP_LINKS = { ["help-guide"] = GUIDE, ["help-shortcuts"] = GUIDE .. "#keyboard-shortcuts", ["help-issue"] = "https://github.com/moonframehq/moonmail/issues" }

-- Moonframe binds shell shortcuts separately from click actions. Give the
-- Linux bar their labels from the same declarations, without binding again.
local shortcuts = {}
local function app_menus(menus)
	for _, menu in menus do
		local keys = {}
		for _, item in menu.items do
			if type(item) == "table" and item.shortcut then keys[item.label] = item.shortcut end
		end
		if next(keys) then shortcuts[menu.title] = keys end
	end
	return menus
end

local function linux_menu_bar(window)
	local function control(icon, label, command)
		return ui.row { class = "menu-window-control", width = 28, height = 28,
			align = "center", justify = "center", tooltip = label, command = command,
			ui.icon { name = icon },
		}
	end
	return ui.row { class = "application-bar", height = 34, shrink = false, align = "center", drag = true,
		ui.row { grow = true, height = 32,
			ui.view { name = "application-menu", id = "application-menu", props = shortcuts },
		},
		if window.titlebar == "hidden" then ui.row { style = { gap = 4 }, shrink = false,
			control("window-minimize", "Minimize", "minimize"),
			if window.maximized then control("window-restore", "Restore", "maximize")
			else control("window-maximize", "Maximize", "maximize"),
			control("window-close", "Close", "close-window"),
		} else nil,
	}
end

local list = { columns = columns, cell = cell, heading = heading, table_header = table_header, rows = rows, mail_app_rows = mail_app_rows, left_list_header = left_list_header }

return mod {
	window = { size = { width = 1500, height = 940 }, titlebar = "hidden", traffic_lights = { x = 20, y = 20 } },
	about = { version = "0.1", description = "Local-first mail, with Correspondence." },
	keys = { escape = "zen-back" },
	-- MailMate's order: File, Edit, View, Mailbox, Message, Window, Help.
	-- Moonframe adds the standard Edit items and its View items; macOS lists
	-- the open windows in Window.
	menus = app_menus {
		{ title = "File", items = {
			{ label = "New Message", msg = "compose", shortcut = "secondary-n" },
			{ label = "Drafts", msg = "drafts" },
			"-",
			{ label = "Import Mail File…", msg = "import-file" },
			{ label = "Import Mail Folder…", msg = "import-folder" },
			{ label = "Connect Live Maildir…", msg = "connect-maildir" },
			{ label = "Export Selected Originals…", msg = "export-selected" },
			"-",
			{ label = "Identities & Signatures…", msg = "identities" },
			{ label = "Settings…", msg = "open", to = "settings", shortcut = "secondary-," },
		} },
		{ title = "Edit", items = {
			{ label = "Find…", msg = "focus-search", shortcut = "secondary-f" },
			"-",
			-- Text fields keep ⌘A for their own text: only an unfocused list takes it.
			{ label = "Select All Messages", msg = { action = "select_all" }, shortcut = "secondary-a" },
		} },
		{ title = "View", items = {
			{ label = "Message List on Left", msg = { action = "list_position", value = "left" }, to = "provider:mail" },
			{ label = "Message List on Top", msg = { action = "list_position", value = "top" }, to = "provider:mail" },
			{ label = "Toggle Message List Layout", msg = { action = "list_position", value = "toggle" }, to = "provider:mail", shortcut = "secondary-shift-l" },
			{ label = "Use Layout’s Default List Position", msg = { action = "list_position", value = "automatic" }, to = "provider:mail" },
			"-",
			{ label = "MailMate Layout", msg = { action = "layout", value = "mailmate" }, shortcut = "secondary-1" },
			{ label = "Mail.app Layout", msg = { action = "layout", value = "mail" }, shortcut = "secondary-2" },
			{ label = "Moonmail Layout", msg = { action = "layout", value = "moonmail" }, shortcut = "secondary-3" },
			{ label = "Zen Layout", msg = { action = "layout", value = "zen" }, shortcut = "secondary-4" },
			"-",
			{ label = "Command Palette…", msg = "zen-palette", shortcut = "secondary-k" },
			"-",
			{ label = "First Message Page", msg = { action = "first" } },
			{ label = "Previous Message Page", msg = { action = "previous" } },
			{ label = "Next Message Page", msg = { action = "next" } },
			"-",
			{ label = "Toggle Scramble Mode", msg = { action = "toggle_scramble" }, to = "provider:mail" },
			{ label = "Toggle Sidebar", msg = "toggle-sidebar", shortcut = "secondary-alt-s" },
			{ label = "Toggle Assistant", msg = "toggle-agent", shortcut = "secondary-j" },
			"-",
			{ label = "Actual Size", msg = { action = "reader_zoom", value = "actual" }, to = "provider:mail", shortcut = "secondary-0" },
			{ label = "Zoom In", msg = { action = "reader_zoom", value = "in" }, to = "provider:mail", shortcut = "secondary-=" },
			{ label = "Zoom Out", msg = { action = "reader_zoom", value = "out" }, to = "provider:mail", shortcut = "secondary--" },
			{ label = "Show Raw Message", msg = { action = "reader_source", value = "raw" }, to = "provider:mail", shortcut = "secondary-alt-u" },
			{ label = "Show HTML Source", msg = { action = "reader_source", value = "html" }, to = "provider:mail" },
			{ label = "Message Safety…", msg = "open", to = "message-safety", shortcut = "secondary-shift-i" },
			"-",
			{ label = "Back", msg = { action = "history_back" }, shortcut = "secondary-[" },
			{ label = "Forward", msg = { action = "history_forward" }, shortcut = "secondary-]" },
			{ label = "Customize Toolbar…", msg = "customize-toolbar" },
		} },
		{ title = "Mailbox", items = {
			{ label = "Go to Mailbox…", msg = "mailbox-chooser", shortcut = "secondary-l" },
			{ label = "Mark All as Read", msg = { action = "mark_mailbox_read" }, to = "provider:mail" },
			"-",
			{ label = "Sync", msg = { action = "sync" }, to = "provider:mail", shortcut = "secondary-r" },
			{ label = "Stop Sync", msg = { action = "cancel_sync" }, to = "provider:mail" },
			"-",
			{ label = "Mailing Lists", msg = "lists" },
			{ label = "Manage Folders…", msg = "folders" },
			{ label = "Tags & Keywords…", msg = "tags" },
			{ label = "Folder-Entry Rules…", msg = "rules" },
			{ label = "AI Hooks…", msg = "hooks" },
		} },
		{ title = "Message", items = {
			{ label = "Reply", msg = "reply" },
			{ label = "Reply All", msg = "reply_all" },
			{ label = "Reply to List", msg = "reply_list" },
			{ label = "Forward", msg = "forward", shortcut = "secondary-shift-f" },
			{ label = "Forward Text Only", msg = "forward_text" },
			{ label = "Forward as Attachment", msg = "forward_attachment" },
			{ label = "Redirect…", msg = "redirect" },
			"-",
			{ label = "Move to Mailbox…", msg = "move-chooser", shortcut = "secondary-shift-m" },
			{ label = "Copy to Mailbox…", msg = "copy-chooser", shortcut = "secondary-alt-m" },
			{ label = "Archive", msg = { action = "archive_messages" }, shortcut = "secondary-shift-a" },
			{ label = "Move to Trash", msg = { action = "trash_messages" }, shortcut = "backspace" },
			"-",
			{ label = "Mark as Unread", msg = { action = "unread" }, shortcut = "secondary-shift-u" },
			{ label = "Mark Entire Thread Read", msg = { action = "thread_read" } },
			{ label = "Mark Entire Thread Unread", msg = { action = "thread_unread" } },
			"-",
			{ label = "Report Junk", msg = { action = "junk_messages" }, shortcut = "secondary-shift-j" },
			{ label = "Mark as Not Junk (Move Out of Junk)", msg = { action = "not_junk_messages" }, shortcut = "secondary-alt-shift-j" },
			{ label = "Evaluate with SpamSieve", msg = { action = "spamsieve_evaluate" } },
			{ label = "Recompute SpamSieve Score", msg = { action = "spamsieve_rescore" } },
			{ label = "Mute Thread", msg = { action = "mute_thread" }, shortcut = "secondary-ctrl-m" },
			{ label = "Unmute Thread", msg = { action = "unmute_thread" } },
			"-",
			{ label = "Decrypt Message", msg = { action = "reader_decrypt" }, to = "provider:mail" },
			"-",
			{ label = "Next Message", msg = { action = "move", value = "down" }, shortcut = "secondary-down" },
			{ label = "Previous Message", msg = { action = "move", value = "up" }, shortcut = "secondary-up" },
			{ label = "Next Unread", msg = { action = "seek_unread", value = "down" }, shortcut = "secondary-alt-down" },
			{ label = "Previous Unread", msg = { action = "seek_unread", value = "up" }, shortcut = "secondary-alt-up" },
			{ label = "Next Thread", msg = { action = "seek_thread", value = "down" }, shortcut = "secondary-shift-down" },
			{ label = "Previous Thread", msg = { action = "seek_thread", value = "up" }, shortcut = "secondary-shift-up" },
		} },
		{ title = "Window", items = {
			{ label = "Minimize", command = "minimize", shortcut = "secondary-m" },
			{ label = "Zoom", command = "maximize" },
		} },
		{ title = "Help", items = {
			{ label = "Moonmail Guide", msg = "help-guide" },
			{ label = "Keyboard Shortcuts", msg = "help-shortcuts" },
			{ label = "Report an Issue…", msg = "help-issue" },
		} },
	},
	init = function(previous) return { query = "", email = "", pane = "mail", rich = true, thread = false, focus = false, sidebar_hidden = false, zen_reading = false, zen_folders = false, zen_palette = false, zen_palette_gen = 0, zen_correspondence = false, closed = if previous then previous.closed or {} else {}, related_sort = "date", related_ascending = false, related_date_width = if previous and type(previous.related_date_width) == "number" then previous.related_date_width else RELATED_DATE_DEFAULT, agent_open = if previous then previous.agent_open == true else false, optimistic = new_optimistic() } end,
	update = function(state, msg)
		local old_pane, old_event, old_agent = state.pane, state.calendar_event, state.agent_open
		local function apply(state, msg)
			if type(msg) == "table" and msg.unread_badges then
			local badges = msg.unread_badges
			return state, { { to = "app:dock", msg = { badge = badges.dock } }, { to = "app:status-item", msg = badges.status } }
		end
		if state.pane == "outbox" then
			if type(msg) == "table" and msg.action then
				local mapped = ({ move = "outbox_move", first = "outbox_first", previous = "outbox_previous", next = "outbox_next" })[msg.action]
				if mapped then return state, { { to = "provider:mail", msg = { action = mapped, value = msg.value } } } end
				if ({ archive_messages = true, trash_messages = true, select_all = true, star = true, unread = true, seek_unread = true, seek_thread = true, thread_read = true, thread_unread = true, junk_messages = true, not_junk_messages = true, spamsieve_evaluate = true, spamsieve_rescore = true, mute_thread = true, unmute_thread = true })[msg.action] then return state end
			elseif COMPOSE_FROM_MESSAGE[msg] or msg == "move-chooser" or msg == "copy-chooser" or msg == "export-selected" then return state end
		end
		if msg == "compose" or COMPOSE_FROM_MESSAGE[msg] then
			state.zen_folders = false; state.zen_palette = false
			return state, { { to = "provider:mail", msg = { action = msg } } }
		elseif HELP_LINKS[msg] then return state, { { to = "app:open", msg = HELP_LINKS[msg] } }
		elseif msg == "settings" then state.zen_folders = false; state.zen_palette = false; return state, { { to = "settings", msg = "open" } }
		elseif msg == "connect-first-account" then state.zen_folders = false; state.zen_palette = false; return state, { { to = "settings", msg = "connect-first-account" } }
		elseif msg == "toggle-sidebar" then
			state.zen_palette = false
			if observed.layout == "zen" then
				state.zen_folders = not state.zen_folders
			else
				state.sidebar_hidden = not state.sidebar_hidden
			end
		elseif msg == "toggle-agent" then state.agent_open = not state.agent_open; state.zen_palette = false
		elseif msg == "zen-back" then
			if state.zen_folders or state.zen_palette then state.zen_folders = false; state.zen_palette = false
			else state.zen_reading = false end
		elseif msg == "zen-folders" then state.zen_folders = not state.zen_folders; state.zen_palette = false
		elseif msg == "zen-palette" then state.zen_palette = not state.zen_palette; state.zen_folders = false; state.zen_palette_gen = (state.zen_palette_gen or 0) + 1
		elseif msg == "zen-correspondence" then state.zen_correspondence = not state.zen_correspondence; state.zen_palette = false
		elseif msg == "zen-close-overlays" then state.zen_folders = false; state.zen_palette = false
		elseif msg == "calendars" then
			state.pane = "calendars"; state.zen_folders = false; state.zen_palette = false
			return state, { { to = "provider:calendar", msg = { action = "calendar_open" } } }
		elseif msg == "calendar-sources" then state.calendar_sources = not state.calendar_sources
		elseif msg == "calendar-folder-picker" then
			return state, { { to = "app:pick", msg = { kind = "folder", prompt = "Choose a folder of iCalendar files", reply = { action = "calendar_attach" } } } }
		elseif msg == "calendar-details-close" then state.calendar_event = nil
		elseif msg == "calendar-compose" then state.calendar_compose = nil
		elseif msg == "outbox" then
			state.pane = "outbox"; state.zen_reading = false; state.zen_folders = false; state.zen_palette = false
			return state, { { to = "provider:mail", msg = { action = "outbox_open" } } }
		elseif msg == "mail" or msg == "organize" or msg == "operations" or msg == "dry-run" or msg == "drafts" or msg == "links" or msg == "identities" or msg == "folders" then
			state.pane = msg; state.zen_folders = false; state.zen_palette = false
			return state, { { to = "provider:mail", msg = { action = "partition_close" } } }
		elseif msg == "lists" then
			state.pane = msg; state.zen_folders = false; state.zen_palette = false
			return state, { { to = "provider:mail", msg = { action = "partition_close" } }, { to = "provider:mail", msg = { action = "mailing_lists" } } }
		elseif msg == "mailbox-style" then state.pane = msg
		elseif msg == "ops-clear-checked" then state.ops_checked = {}
		elseif msg == "people" then
			state.pane = msg; state.zen_folders = false; state.zen_palette = false
			return state, { { to = "provider:mail", msg = { action = "partition_close" } }, { to = "provider:mail", msg = { action = "people" } } }
		elseif msg == "rich" then state.rich = not state.rich
		elseif msg == "focus-search" then
			if observed.layout == "zen" then
				state.zen_palette = true; state.zen_folders = false; state.zen_palette_gen = (state.zen_palette_gen or 0) + 1
			else
				state.focus = not state.focus
			end
		elseif msg == "mailbox-chooser" or msg == "move-chooser" or msg == "copy-chooser" then
			state.zen_folders = false; state.zen_palette = false
			if state.pane ~= "mailbox-chooser" and state.pane ~= "move-chooser" and state.pane ~= "copy-chooser" then
				state.chooser_return = state.pane
			end
			state.pane = msg; state.chooser_query = ""; state.chooser_index = 1; state.chooser_generation = (state.chooser_generation or 0) + 1
		elseif msg == "chooser-cancel" then state.pane = state.chooser_return or "mail"
		elseif msg == "connect-maildir" then
			return state, { { to = "app:pick", msg = { kind = "folder", prompt = "Connect a shared Maildir", reply = { action = "maildir_attach" } } } }
		elseif msg == "import-file" or msg == "import-folder" then
			return state, { { to = "app:pick", msg = { kind = if msg == "import-folder" then "folder" else "open", prompt = if msg == "import-folder" then "Import Maildir or message folder" else "Import mbox or EML file", reply = { action = "mail_import" } } } }
		elseif msg == "export-selected" then state.pane = "export"
		elseif msg == "tags" then state.pane = "tags"
		elseif msg == "customize-toolbar" then state.pane = "toolbar"
		elseif msg == "rules" then state.pane = "rules"
		elseif msg == "hooks" then
			state.pane = "hooks"
			return state, { { to = "provider:mail", msg = { action = "hook_open" } } }
		elseif msg == "stop-sync" then
			state.sync_hovered = false
			return state, { { to = "provider:mail", msg = { action = "cancel_sync" } } }
		elseif type(msg) == "table" then
			if msg.cancelled then return state
			elseif msg.zen_outbox_click then
				if msg.phase == "down" and (msg.button == nil or msg.button == "left") then
					state.pane = "outbox"; state.zen_reading = true; state.zen_folders = false; state.zen_palette = false
					return state, { { to = "provider:mail", msg = { action = "outbox_select", id = msg.zen_outbox_click } } }
				end
				return state
			elseif msg.zen_row_click or msg.zen_related_click then
				if msg.phase == "down" and (msg.button == nil or msg.button == "left") then
					local action_msg = { action = if msg.zen_related_click then "related" else "select", id = msg.zen_related_click or msg.zen_row_click }
					state.pane = "mail"; state.zen_reading = true; state.zen_folders = false; state.zen_palette = false
					apply_optimistic_action(state, action_msg)
					return state, { { to = "provider:mail", msg = action_msg } }
				end
				return state
			elseif msg.row_click then
				if msg.phase == "down" and (msg.button == nil or msg.button == "left") then
					local action_msg = {
						action = if msg.related then "related" else "select",
						id = msg.row_click,
						shift = msg.shift == true,
						secondary = (msg.secondary == true) or (msg.cmd == true),
					}
					state.pane = "mail"
					apply_optimistic_action(state, action_msg)
					return state, { { to = "provider:mail", msg = action_msg } }
				end
				return state
			elseif msg.row_checkbox then
				if msg.phase == "down" and (msg.button == nil or msg.button == "left") then
					local action_msg = if msg.shift then
						{ action = "select", id = msg.row_checkbox, shift = true, secondary = (msg.secondary == true) or (msg.cmd == true) }
					else
						{ action = "toggle_selection", id = msg.row_checkbox }
					state.pane = "mail"
					apply_optimistic_action(state, action_msg)
					return state, { { to = "provider:mail", msg = action_msg } }
				end
				return state
			elseif msg.row_disclosure then
				if msg.phase == "down" and (msg.button == nil or msg.button == "left") then
					return state, { { to = "provider:mail", msg = msg.row_disclosure } }
				end
				return state
			elseif msg.sync_hover then
				if msg.phase == "hover" or msg.phase == "leave" then
					state.sync_hovered = msg.phase == "hover"
				end
				return state
			elseif msg.col_resize then
				local phase = msg.phase
				if phase == "down" then
					if msg.button and msg.button ~= "left" then return state end
					local is_related = msg.related == true
					local other_fixed = msg.other_fixed or 0
					local max_w = if is_related then 360 else math.max(MIN_COL_WIDTH, math.min(MAX_COL_WIDTH, MAX_FIXED_TOTAL - other_fixed))
					if (msg.clicks or 1) >= 2 then
						state.col_drag = nil
						if is_related then
							state.related_date_width = RELATED_DATE_DEFAULT
							return state
						end
						local target_w = math.clamp(COLUMN_DEFAULTS[msg.col_resize] or 156, MIN_COL_WIDTH, max_w)
						state.col_pending = { field = msg.col_resize, width = target_w, base = msg.base or "" }
						return state, { { to = "provider:mail", msg = { action = "columns_edit", base = msg.base or "", operation = "width", field = msg.col_resize, width = target_w } } }
					end
					local start_w = math.clamp(math.floor((msg.start or 156) + 0.5), MIN_COL_WIDTH, max_w)
					state.col_drag = {
						field = msg.col_resize,
						start = start_w,
						width = start_w,
						sign = if msg.sign == -1 then -1 else 1,
						related = is_related,
						min = MIN_COL_WIDTH,
						max = max_w,
						base = msg.base or "",
					}
					return state
				elseif phase == "move" then
					local drag = state.col_drag
					if drag then
						drag.width = math.clamp(math.floor(drag.start + drag.sign * (msg.dx or 0) + 0.5), drag.min, drag.max)
					end
					return state
				elseif phase == "up" then
					local drag = state.col_drag
					state.col_drag = nil
					if drag then
						local final_w = math.clamp(math.floor(drag.start + drag.sign * (msg.dx or 0) + 0.5), drag.min, drag.max)
						if drag.related then
							state.related_date_width = final_w
							return state
						elseif final_w ~= drag.start then
							state.col_pending = { field = drag.field, width = final_w, base = drag.base }
							return state, { { to = "provider:mail", msg = { action = "columns_edit", base = drag.base, operation = "width", field = drag.field, width = final_w } } }
						end
					end
					return state
				end
				return state
			elseif msg.expunge_prompt then
				state.expunge = table.clone(msg.expunge_prompt)
				state.expunge.message = msg.message
				state.expunge.subject = msg.subject
				state.pane = "confirm-expunge"
			elseif msg.empty_prompt then
				state.empty = table.clone(msg.empty_prompt); state.empty_confirm = ""; state.pane = "confirm-empty"
			elseif msg.msg == "empty-confirm" then state.empty_confirm = msg.value
			elseif msg.confirm_empty_mailbox and state.empty then
				local request = state.empty
				request.action = "confirm_empty_mailbox"; request.confirmed = true; request.confirm = state.empty_confirm or ""
				state.empty = nil; state.empty_confirm = nil; state.pane = "operations"
				return state, { { to = "provider:mail", msg = request } }
			elseif msg.confirm_expunge and state.expunge then
				local request = state.expunge
				state.expunge = nil
				state.pane = "operations"
				request.confirmed = true
				request.action = if request.message then "confirm_delete_message" else "confirm_empty_folder"
				return state, { { to = "provider:mail", msg = request } }
			elseif msg.calendar_measure then
				local w, h = math.floor(msg.width or 0), math.floor(msg.height or 0)
				if state.calendar_width ~= w or state.calendar_height ~= h then
					state.calendar_width = w; state.calendar_height = h
				end
			elseif msg.ops_measure then
				local w = math.floor(msg.width or 0)
				if w > 0 and state.ops_table_width ~= w then
					state.ops_table_width = w
				end
			elseif msg.calendar_mode then
				state.calendar_pending = { mode = msg.calendar_mode, revision = msg.revision or "" }
				return state, { { to = "provider:calendar", msg = { action = "calendar_jump", mode = msg.calendar_mode } } }
			elseif msg.calendar_compose then state.calendar_compose = { id = msg.calendar_compose, start = msg.day .. " 09:00", ["end"] = msg.day .. " 10:00" }
			elseif msg.calendar_day then
				state.calendar_pending = { mode = "day", revision = msg.revision or "" }
				return state, { { to = "provider:calendar", msg = { action = "calendar_jump", mode = "day", anchor = msg.calendar_day } } }
			elseif msg.calendar_event then state.calendar_event = msg.calendar_event
			elseif msg.calendar_field and state.calendar_compose then state.calendar_compose[msg.calendar_field] = msg.value
			elseif msg.rule_edit then state.rule_edit = table.clone(msg.rule_edit)
			elseif msg.rule_folder and state.rule_edit then state.rule_edit.mailbox = msg.rule_folder; state.rule_edit.destination = nil
			elseif msg.rule_destination and state.rule_edit then state.rule_edit.destination = if msg.rule_destination > 0 then msg.rule_destination else nil
			elseif msg.rule_field and state.rule_edit then state.rule_edit[msg.rule_field] = msg.value
			elseif msg.rule_toggle and state.rule_edit then state.rule_edit[msg.rule_toggle] = not state.rule_edit[msg.rule_toggle]
			elseif msg.hook_edit then state.hook_edit = table.clone(msg.hook_edit)
			elseif msg.hook_saved then state.hook_edit = table.clone(msg.hook_saved)
			elseif msg.hook_field and state.hook_edit then state.hook_edit[msg.hook_field] = msg.value
			elseif msg.hook_choice and state.hook_edit then state.hook_edit[msg.hook_choice] = msg.value
			elseif msg.hook_toggle and state.hook_edit then state.hook_edit[msg.hook_toggle] = not state.hook_edit[msg.hook_toggle]
			elseif msg.hook_scope_folder and state.hook_edit then state.hook_edit.mailbox = if msg.hook_scope_folder > 0 then msg.hook_scope_folder else nil; state.hook_edit.smart_mailbox = nil
			elseif msg.hook_scope_smart and state.hook_edit then state.hook_edit.smart_mailbox = msg.hook_scope_smart; state.hook_edit.mailbox = nil
			elseif msg.msg == "tag-keyword" then state.tag_keyword = msg.value
			elseif msg.msg == "tag-label" then state.tag_label = msg.value
			elseif msg.tag_edit then state.tag_keyword = msg.tag_edit.keyword; state.tag_label = msg.tag_edit.label
			elseif msg.folder_account then state.folder_account = msg.folder_account; state.folder_edit = nil
			elseif msg.folder_edit then state.folder_edit = table.clone(msg.folder_edit); state.folder_edit.mode = msg.mode; state.folder_value = if msg.mode == "rename" then msg.folder_edit.name else ""
			elseif msg.folder_edit_cancel then state.folder_edit = nil
			elseif msg.msg == "folder-name" then state.folder_name = msg.value
			elseif msg.msg == "folder-value" then state.folder_value = msg.value
			elseif msg.msg == "chooser-query" then state.chooser_query = msg.value; state.chooser_index = 1
			elseif msg.chooser_step then state.chooser_index = math.clamp((state.chooser_index or 1) + msg.chooser_step, 1, math.max(msg.count or 0, 1))
			elseif msg.ops_select then state.ops_selected = msg.ops_select
			elseif msg.dry_run_select then state.dry_run_selected = msg.dry_run_select
			elseif msg.ops_filter then state.ops_filter = msg.ops_filter
			elseif msg.ops_sort then
				if (state.ops_sort or "severity") == msg.ops_sort then
					state.ops_asc = not (state.ops_asc ~= false)
				else
					state.ops_sort = msg.ops_sort; state.ops_asc = true
				end
			elseif msg.msg == "ops-query" then state.ops_query = msg.value
			elseif msg.ops_toggle then
				state.ops_checked = state.ops_checked or {}
				state.ops_checked[msg.ops_toggle] = if state.ops_checked[msg.ops_toggle] then nil else true
			elseif msg.ops_toggle_all then
				state.ops_checked = state.ops_checked or {}
				for _, key in msg.ops_toggle_all do
					state.ops_checked[key] = if msg.value then true else nil
				end
			elseif msg.ops_bulk_cancel then
				state.ops_checked = {}
				local cmds = {}
				for _, item in msg.ops_bulk_cancel do
					table.insert(cmds, { to = "provider:mail", msg = item })
				end
				return state, cmds
			elseif msg.edit_identity then state.identity_edit = table.clone(msg.edit_identity)
			elseif msg.identity_field and state.identity_edit then state.identity_edit[msg.identity_field] = msg.value
			elseif msg.attach_draft then
				return state, { { to = "app:pick", msg = { kind = "open", multiple = true, prompt = "Attach files", reply = { action = "draft_attach", id = msg.attach_draft } } } }
			elseif msg.save_attachment then
				return state, { { to = "app:pick", msg = { kind = "save", name = msg.name, reply = { action = "attachment_save", message = msg.message, part = msg.save_attachment } } } }
			elseif msg.unsubscribe_prompt then state.unsubscribe_open = msg.unsubscribe_prompt
			elseif msg.unsubscribe_cancel then state.unsubscribe_open = nil
			elseif msg.save_message then
				return state, { { to = "app:pick", msg = { kind = "save", name = "message-" .. tostring(msg.save_message) .. ".eml", reply = { action = "message_save", message = msg.save_message } } } }
			elseif msg.export_messages then
				return state, { { to = "app:pick", msg = { kind = "folder", prompt = "Export original messages", reply = { action = "messages_save", messages = msg.export_messages, scope = msg.scope } } } }
			elseif msg.folder_toggle then state.closed[msg.folder_toggle] = not state.closed[msg.folder_toggle]
			elseif msg.action then
				if msg.action == "identity_account" then state.identity_edit = nil end
				if msg.action == "partition_open" then state.pane = "partitions" end
				if msg.action == "partition_choose" then state.pane = "mail" end
				if msg.action == "choose_move" or msg.action == "choose_copy" then state.pane = "mail" end
				if msg.action == "search_open" then
					state.pane = "mail"
					state.query = msg.source or ""
				end
				if msg.action == "outbox_sent" then state.pane = "mail" end
				if msg.action == "reader_images" or msg.action == "reader_remote_images" then state.rich = true end
				if msg.action == "attachments" then state.pane = "attachments" end
				if msg.action == "reader_unsubscribe" and msg.method ~= "one_click" then state.unsubscribe_open = nil end
				if msg.action == "draft_discard" then state.pane = "drafts" end
				if msg.action == "layout" then
					state.zen_folders = false; state.zen_palette = false
					if type(msg.value) == "string" then observed.layout = msg.value end
				end
				if msg.action == "inbox" or msg.action == "folder" or msg.action == "account" then state.query = "" end
				if msg.action == "inbox" or msg.action == "folder" or msg.action == "account" or msg.action == "filter" or msg.action == "search_open" or msg.action == "search" or msg.action == "archive_messages" or msg.action == "trash_messages" then
					state.zen_reading = false; state.zen_folders = false; state.zen_palette = false
				end
				if msg.action == "search" and (msg.person or msg.scope) then state.query = msg.value end
				-- Outbox, Drafts and the other non-list views have no mail
				-- scope of their own: a search from one searches All Messages.
				if msg.action == "search" and state.pane ~= "mail" and not msg.scope then msg.scope = "all" end
				if msg.action == "history_back" or msg.action == "history_forward" then state.pane = "mail"; state.query = "" end
				if msg.action == "inbox" or msg.action == "folder" or msg.action == "account" or msg.action == "filter" or msg.action == "select" or msg.action == "related" or msg.action == "search" then state.pane = "mail" end
				local target = if msg.action == "calendar_open" or msg.action == "calendar_attach" or msg.action == "calendar_folder" or msg.action == "calendar_load" or msg.action == "calendar_connect" or msg.action == "calendar_invite" or msg.action == "calendar_accept" or msg.action == "calendar_jump" then "provider:calendar" else "provider:mail"
				if target == "provider:mail" then
					apply_optimistic_action(state, msg)
				end
				return state, { { to = target, msg = msg } }
			elseif msg.msg == "query" then state.query = msg.value
			elseif msg.msg == "email" then state.email = msg.value end
		end
		end
		local next_state, cmds = apply(state, msg)
		next_state = next_state or state
		local out = nil
		if old_pane == "calendars" and next_state.pane ~= "calendars" then
			out = if cmds then table.clone(cmds) else {}
			table.insert(out, { to = "provider:calendar", msg = { action = "calendar_leave" } })
		end
		if next_state.pane ~= old_pane or next_state.calendar_event ~= old_event or (next_state.agent_open and not old_agent) then
			out = out or (if cmds then table.clone(cmds) else {})
			table.insert(out, { to = "mail-agent", msg = { shell_context = { pane = next_state.pane, calendar_event = next_state.calendar_event } } })
		end
		if out then return next_state, out end
		return next_state, cmds
	end,
	view = function(state, app)
		local mail = app.mail or {}
		ROW = math.max(22, ((mail.preferences or {}).font_size or 12) + 10)
		return workspace {
			state = state, app = app, list = list, observed = observed,
			linux_menu_bar = linux_menu_bar, optimistic = state.optimistic or new_optimistic(),
		}
	end,
}
