local scramble_view = use "scramble-view"
local layout_button = use "layout-button"

local function lbtn(layout, opts)
	local props = table.clone(opts)
	props.layout = layout
	if props.compact == nil then props.compact = true end
	return layout_button(props)
end

local function action(layout, label, name, extra, opts)
	local msg = extra or {}
	msg.action = name
	return layout_button {
		layout = layout,
		label = label,
		compact = if opts and opts.compact ~= nil then opts.compact else true,
		variant = opts and opts.variant,
		icon = opts and opts.icon,
		disabled = opts and opts.disabled,
		tooltip = opts and opts.tooltip,
		msg = msg,
		to = "provider:mail",
	}
end

local function first_sync_prompt(mail, sync, layout)
	if not mail.account or #(mail.mailboxes or {}) > 0 then return nil end
	local paused = (mail.preferences or {}).sync_paused
	local schedule = (sync and sync.sync_schedule) or mail.sync_schedule
	if not paused and schedule ~= "Manual" then return nil end
	return ui.column { grow = true, padding = "large", justify = "center", align = "center",
		ui.text { if paused then "Sync is paused" else "Ready for your first sync", tone = "muted" },
		action(layout, if paused then "Resume sync" else "Sync now", "sync", nil, { variant = "primary", icon = "refresh-cw", compact = false }),
	}
end

local ROW = 22
local calendars = use "calendars"
local mail_command_palette = use "mail-command-palette"
local layout_classic = use "layout-classic"
local layout_zen = use "layout-zen"
local mailbox_chooser = use "mailbox-chooser"
local folder_manager = use "folder-manager"
local tags = use "keyword-manager"
local ai_hook_banner = use "ai-hook-banner"
local ai_hooks = use "ai-hooks"
local entry_rules = use "entry-rules"
local search_partitions = use "search-partitions"
local mailbox_views = use "mailbox-views"
local reply_zero_view = use "reply-zero-view"
local toolbar_editor = use "toolbar-editor"
local security_notice = use "security-notice"
local mail_operations = use "mail-operations"
local dry_run = use "dry-run"
local keymap = use "keymap"
local shortcuts_sheet = use "shortcuts-sheet"

-- The Dry Run screen appears while an account is read-only or its log has entries.
local function dry_run_visible(mail)
	if mail.read_only_build or #(mail.dry_runs or {}) > 0 then return true end
	for _, account in mail.account_details or {} do
		if account.read_only then return true end
	end
	return false
end

-- A count from the provider's capped scope counts: "10000+" past the cap.
local function scope_number(count, more)
	return tostring(count or 0) .. (if more then "+" else "")
end

local folder_icons = { INBOX = "inbox", Inbox = "inbox", Sent = "send", ["Sent Mail"] = "send", Archive = "archive", Drafts = "file-text", Junk = "ban", Spam = "ban", Trash = "trash-2" }
local folder_colors = { INBOX = "accent", Inbox = "accent", Sent = "accent", ["Sent Mail"] = "accent", Archive = "muted-foreground", Drafts = "muted-foreground", Junk = "muted-foreground", Spam = "muted-foreground", Trash = "muted-foreground" }
local folder_badges = { INBOX = "#3478f6", Inbox = "#3478f6", Sent = "#3894ef", ["Sent Mail"] = "#3894ef", Archive = "#8b929b", Drafts = "#8b929b", Junk = "#8b929b", Spam = "#8b929b", Trash = "#8b929b" }

-- msgvault mirrors are named "msgvault ADDRESS"; keep the source visible when truncated.
-- An account's description from Internet Accounts, when it has one.
local account_names = {}
local function account_label(account)
	local address = string.match(account, "^msgvault (.+)$")
	return if address then "msgvault · " .. address else account_names[account] or account
end

local function account_icon(account)
	return if string.match(account, "^msgvault ") then "database" else "at-sign"
end

local function mailbox_row(layout, row_height, label, icon, icon_color, badge_bg, count, selected, msg)
	local row_class = if layout == "moonmail" then "mailbox-row-moonmail" elseif layout == "mail" then "mailbox-row-mail" else "mailbox-row"
	local glyph
	if layout == "moonmail" and badge_bg then
		glyph = ui.row { width = 20, height = 20, shrink = false, align = "center", justify = "center", style = { background = badge_bg, radius = 5 },
			ui.icon { name = icon, style = { font_size = 12, color = "#ffffff" } },
		}
	elseif layout == "moonmail" then
		glyph = ui.row { width = 20, height = 20, shrink = false, align = "center", justify = "center",
			ui.icon { name = icon, style = { font_size = 15, color = icon_color or "muted-foreground" } },
		}
	else
		glyph = ui.icon { name = icon, style = { font_size = if layout == "mail" then 15 else 14, color = icon_color or "accent" } }
	end
	return ui.row { height = row_height, shrink = false, align = "center", class = row_class, selected = selected, msg = msg,
		glyph,
		ui.column { grow = true, ui.text { label, truncate = true } },
		if count and count > 0 then ui.text { tostring(count), class = "mailbox-count" } else nil,
	}
end

local function folder_nodes(layout, row_height, children, nodes, state, mail, depth, use_badges)
	local row_class = if layout == "moonmail" then "mailbox-row-moonmail" elseif layout == "mail" then "mailbox-row-mail" else "mailbox-row"
	for _, node in nodes do
		local branch = #(node.children or {}) > 0
		local closed = state.closed[node.key] == true
		local custom = if node.id then (mail.mailbox_styles or {})[tostring(node.id)] else nil
		local icon = (custom and custom.symbol) or node.icon or folder_icons[node.name] or "folder"
		local icon_color = (custom and custom.color) or (if node.icon == "at-sign" or node.icon == "database" then "muted-foreground" else (folder_colors[node.name] or "muted-foreground"))
		local badge_bg = if use_badges and depth == 0 then (custom and custom.color) or folder_badges[node.name] else nil
		local glyph
		if layout == "moonmail" and badge_bg then
			glyph = ui.row { width = 20, height = 20, shrink = false, align = "center", justify = "center", style = { background = badge_bg, radius = 5 },
				ui.icon { name = icon, style = { font_size = 12, color = "#ffffff" } },
			}
		else
			glyph = ui.row { width = 20, height = 20, shrink = false, align = "center", justify = "center",
				ui.icon { name = icon, style = { font_size = if layout == "mailmate" then 14 else 15, color = icon_color } },
			}
		end
		local selected = state.pane == "mail" and ((node.unified_inbox and mail.unified_inbox) or (node.id ~= nil and mail.mailbox == node.id) or (node.account ~= nil and mail.account == node.account and not mail.mailbox))
		local msg = if node.unified_inbox then { action = "inbox" } elseif node.id then { action = "folder", id = node.id } elseif node.account then { action = "account", account = node.account } elseif branch then { folder_toggle = node.key } else nil
		table.insert(children, ui.row { height = row_height, shrink = false, align = "center", gap = "none", class = row_class, selected = selected, msg = msg,
			if depth > 0 or branch then ui.row { width = depth * 14 + 14, shrink = false, justify = "end", align = "center",
				if branch then ui.row { width = 14, height = row_height, align = "center", msg = { folder_toggle = node.key }, ui.icon { name = if closed then "chevron-right" else "chevron-down", style = { font_size = 11, color = "muted-foreground" } } } else nil,
			} else nil,
			ui.row { width = 28, shrink = false, align = "center", glyph },
			ui.column { grow = true, ui.text { if node.account then account_label(node.account) elseif node.name == "INBOX" then "Inbox" else node.name, truncate = true } },
			if node.unread and node.unread > 0 then ui.text { tostring(node.unread), class = "mailbox-count" } else nil,
		})
		if branch and not closed then folder_nodes(layout, row_height, children, node.children, state, mail, depth + 1, false) end
	end
end

local function delivery_label(item)
	local state = item.state
	if state == "sent" and item.sent_copy_state ~= "verified" and item.sent_status ~= "visible" then return "Submitted" end
	return ({ queued = "Queued", sending = "Sending", sent = "Sent", failed = "Failed", unknown = "Delivery unknown", cancelled = "Cancelled" })[state] or state
end

local function security_notice_visible(mail, selected)
	local security = mail.security or {}
	return security.message == selected.summary.id and ((security.label or "") ~= "" or security.checking or security.decrypting or (security.error or "") ~= "")
end

local function header_field(label, value, width)
	return ui.row { height = 19, shrink = false, gap = "small",
		ui.row { width = width or 52, shrink = false, justify = "end", ui.text { label .. ":", tone = "muted" } },
		ui.column { grow = true, ui.text { value, truncate = true, copy = value } },
	}
end

local function file_size(bytes)
	return if bytes < 1024 then tostring(bytes) .. " B" elseif bytes < 1048576 then string.format("%.1f KiB", bytes / 1024) else string.format("%.1f MiB", bytes / 1048576)
end

local function reader_fields(mail, selected)
	local fields = {}
	for _, field in mail.reader_fields or {} do
		table.insert(fields, header_field(field.label, field.value))
	end
	if #fields == 0 and selected.summary.recipients ~= "" then table.insert(fields, header_field("To", selected.summary.recipients)) end
	return fields
end

-- Elsewhere than macOS, which has Quick Look, the file opens in its usual app.
local function preview_label(mail) return if (mail.platform or "macos") ~= "macos" then "Open" else "Quick Look" end

local function reader_strip(mail, layout)
	local files = mail.reader_attachments or {}
	if #files == 0 then return nil end
	local chips = {}
	for index, item in files do
		if index > 12 then
			table.insert(chips, lbtn(layout, { label = tostring(#files - 12) .. " more…", variant = "ghost", msg = { action = "attachments", message = mail.attachment_message } }))
			break
		end
		table.insert(chips, ui.row { class = "reader-attachment", align = "center", shrink = false, gap = "small", tooltip = item.media_type,
			ui.icon { name = "paperclip", size = "small" },
			ui.text { item.name, truncate = true, size = "small", weight = "semibold" },
			ui.text { file_size(item.bytes), size = "small", tone = "muted" },
			lbtn(layout, { label = preview_label(mail), variant = "ghost", msg = { action = "attachment_preview", message = mail.attachment_message, part = item.id }, to = "provider:mail" }),
			lbtn(layout, { label = "Save…", variant = "ghost", msg = { save_attachment = item.id, message = mail.attachment_message, name = item.name } }),
		})
	end
	return ui.row { class = "reader-attachments", wrap = true, shrink = false, align = "center", gap = "small", padding = "small", table.unpack(chips) }
end

local function unsubscribe_row(state, mail, selected, layout)
	local unsubscribe = mail.unsubscribe or {}
	if not unsubscribe.available then return nil end
	local id = selected.summary.id
	if state.unsubscribe_open ~= id then
		if unsubscribe.status and unsubscribe.status ~= "" then
			return ui.row { class = "reader-notice", height = 27, shrink = false, align = "center", ui.text { unsubscribe.status, size = "small" } }
		end
		return nil
	end
	return ui.row { class = "reader-notice", height = 32, shrink = false, align = "center", gap = "small",
		ui.text { if unsubscribe.one_click then "Send a one-click unsubscribe request to " .. unsubscribe.host .. "? Moonmail cannot verify that the sender signed this header." else "Unsubscribe from this list:", size = "small", truncate = true },
		ui.spacer {},
		if unsubscribe.one_click then lbtn(layout, { label = if unsubscribe.running then "Sending…" else "Unsubscribe", variant = "primary", disabled = unsubscribe.running, msg = { action = "reader_unsubscribe", method = "one_click", confirmed = true, message = id }, to = "provider:mail" }) else nil,
		if unsubscribe.mail then lbtn(layout, { label = "Write unsubscribe email…", variant = "ghost", tooltip = "Opens a draft; nothing is sent until you send it", msg = { action = "reader_unsubscribe", method = "mail", message = id }, to = "provider:mail" }) else nil,
		if unsubscribe.web then lbtn(layout, { label = "Open page", variant = "ghost", tooltip = "Open the list's unsubscribe page in your browser", msg = { action = "reader_unsubscribe", method = "web", message = id }, to = "provider:mail" }) else nil,
		lbtn(layout, { label = "Cancel", variant = "ghost", msg = { unsubscribe_cancel = true } }),
	}
end

local function identities_view(state, mail, layout)
	local items = { ui.text { "Sending identities & signatures", class = "title" },
		ui.text { "Configure addresses authorized by your mail provider. Credentials stay with the account. Existing drafts retain their saved sender and signature text.", tone = "muted" },
		ui.text { "Account: " .. (mail.identity_account or ""), tone = "muted" },
		ui.row { lbtn(layout, { label = "New identity", variant = "primary", disabled = not mail.identity_new_id or mail.identity_account == "", msg = { edit_identity = { id = mail.identity_new_id, account = mail.identity_account, name = "", address = "", reply_to = "", signature = "" } } }), lbtn(layout, { label = "Back to mail", msg = "mail" }), if mail.draft then lbtn(layout, { label = "Back to draft", msg = { action = "draft_open", id = mail.draft.id } }) else nil },
	}
	for _, account in mail.accounts or {} do
		table.insert(items, lbtn(layout, { label = account, variant = if account == mail.identity_account then "primary" else "ghost", msg = { action = "identity_account", account = account } }))
	end
	if mail.draft and mail.draft.account == mail.identity_account then
		table.insert(items, lbtn(layout, { label = "Use account address for this draft", msg = { action = "draft_identity", id = mail.draft.id, identity = "" } }))
	end
	for _, identity in mail.identities or {} do
		table.insert(items, ui.row { shrink = false, align = "center", padding = "small",
			ui.column { grow = true, ui.text { identity.name .. " <" .. identity.address .. ">" .. (if identity.is_default then " · default" else ""), truncate = true }, ui.text { if identity.reply_to ~= "" then "Reply-To: " .. identity.reply_to else "Replies go to the sending address", tone = "muted" } },
			lbtn(layout, { label = "Edit", msg = { edit_identity = identity } }),
			action(layout, "Make default", "identity_default", { account = identity.account, id = identity.id }),
			action(layout, "Remove", "identity_delete", { account = identity.account, id = identity.id }, { variant = "danger" }),
			if mail.draft and mail.draft.account == identity.account then lbtn(layout, { label = "Use for draft", msg = { action = "draft_identity", id = mail.draft.id, identity = identity.id } }) else nil,
		})
	end
	local edit = state.identity_edit
	if edit then
		table.insert(items, ui.text { "Edit identity", weight = "bold" })
		for _, field in { { "Display name", "name" }, { "Sending address", "address" }, { "Reply-To (optional)", "reply_to" }, { "Signature", "signature" } } do
			table.insert(items, ui.text { field[1], tone = "muted" })
			table.insert(items, ui.input { id = "identity-" .. edit.id .. "-" .. field[2], value = edit[field[2]] or "", multiline = field[2] == "signature", rows = if field[2] == "signature" then 4 else nil, change = { identity_field = field[2] } })
		end
		table.insert(items, action(layout, "Save identity", "identity_save", { id = edit.id, account = edit.account, name = edit.name, address = edit.address, reply_to = edit.reply_to, signature = edit.signature }, { variant = "primary" }))
	end
	return ui.column { class = "form", grow = true, scroll = true, table.unpack(items) }
end

return component {
	example = {},
	title = "Mail workspace",
	build = function(props)
		if not props.app then return ui.column {} end
		local state, app = props.state, props.app
		local observed = props.observed
		local columns = props.list.columns
		local cell = props.list.cell
		local heading = props.list.heading
		local table_header = props.list.table_header
		local rows = props.list.rows
		local mail_app_rows = props.list.mail_app_rows
		local left_list_header = props.list.left_list_header
		local mail = app.mail or {}
		local sync = app.sync or mail
		local cal_state = app.calendar or {}
		local cal = cal_state.view or mail.calendar
		local mail_seq = mail.snapshot_seq or 0
		local mail_write_gen = mail.write_generation or 0
		local opt = props.optimistic
		local nav_active = mail_seq <= (opt.nav_seq or -1)
		local mut_active = mail_write_gen <= (opt.mut_write_gen or -1) and mail_seq <= (opt.mut_seq or -1)

		local in_trash = false
		for _, folder in mail.mailboxes or {} do
			if mail.mailbox == folder.id and folder.role == "trash" then in_trash = true end
		end
		observed.seq = mail_seq
		observed.write_gen = mail_write_gen
		observed.selected_id = if mail.selected and mail.selected.summary then mail.selected.summary.id else nil
		observed.selected_starred = if mail.selected and mail.selected.summary then mail.selected.summary.starred == true else false
		observed.selected_unread = if mail.selected and mail.selected.summary then mail.selected.summary.unread == true else false
		observed.move_selection = mail.move_selection or {}
		observed.mark_read = (mail.preferences or {}).mark_read ~= false
		observed.in_folder_or_inbox = mail.unified_inbox == true or mail.mailbox ~= nil
		observed.in_trash = in_trash
		observed.sort = mail.sort or "date"
		observed.ascending = mail.ascending == true
		observed.related_sort = mail.related_sort or "date"
		observed.related_ascending = mail.related_ascending == true

		local nav_mail = mail
		if nav_active and opt.scope then
			nav_mail = table.clone(mail)
			local s = opt.scope
			if s.kind == "inbox" then
				nav_mail.unified_inbox = true; nav_mail.mailbox = nil; nav_mail.account = nil; nav_mail.filter = "all"
			elseif s.kind == "folder" then
				nav_mail.unified_inbox = false; nav_mail.mailbox = if s.id and s.id ~= 0 then s.id else nil; nav_mail.account = nil; nav_mail.filter = "all"
			elseif s.kind == "account" then
				nav_mail.unified_inbox = false; nav_mail.mailbox = nil; nav_mail.account = s.account; nav_mail.filter = "all"
			end
		end
		account_names = {}
		for _, account in mail.account_details or {} do if account.label and account.label ~= "" then account_names[account.email] = account.label end end
		ROW = math.max(22, ((mail.preferences or {}).font_size or 12) + 10)
		local outgoing = state.pane == "outbox"
		local selected = if outgoing then nil else mail.selected
		local title = "All Messages"
		local total_unread = 0
		for _, folder in mail.mailboxes or {} do
			total_unread += folder.unread
			if nav_mail.mailbox == folder.id then title = if folder.name == "INBOX" then "Inbox" else folder.name end
		end
		if nav_mail.unified_inbox then title = "Inbox" end
		if nav_mail.account and not nav_mail.mailbox then title = account_label(nav_mail.account) end
		for _, saved in mail.saved_searches or {} do
			if saved.id == mail.active_saved_search then title = saved.name .. (if mail.partition_value then " · " .. mail.partition_value else "") end
		end
		if outgoing then title = "Outbox"
		elseif state.pane == "operations" then title = "Mail Operations"
		elseif state.pane == "dry-run" then title = "Dry Run"
		elseif state.pane == "drafts" then title = "Drafts"
		elseif state.pane == "people" then title = "Contacts"
		elseif state.pane == "reply-zero" then title = "Reply Zero" end
		local layout = (mail.preferences or {}).layout or "mail"
		local is_zen = layout == "zen"
		observed.layout = layout
		local row_height = (mail.preferences or {}).folder_row_height or 20
		local label_class = if layout == "mailmate" then "sidebar-label" else "sidebar-label-mail"
		local showing_calendar = state.pane == "calendars"
		local sidebar = {}
		local need_sidebar = if is_zen then state.zen_folders == true else (not showing_calendar or layout == "moonmail")
		if need_sidebar then
			sidebar = {
				ui.text { if layout == "mail" then "Favorites" else "Mailboxes", class = label_class },
				mailbox_row(layout, row_height, "All Messages", "mails", "accent", "#5856d6", if mail.all_count then mail.all_count.unread else total_unread, not nav_mail.unified_inbox and not nav_mail.mailbox and not nav_mail.account and state.pane == "mail" and nav_mail.filter == "all", { action = "folder", id = 0 }),
			}
			for _, name in { "INBOX", "Archive", "Sent", "Junk", "Trash" } do
				local children = {}
				local unread = 0
				for _, folder in mail.mailboxes or {} do
					if folder.role == string.lower(name) and folder.selectable then
						table.insert(children, { key = "shortcut:" .. tostring(folder.id), name = account_label(folder.account), id = folder.id, unread = folder.unread, icon = account_icon(folder.account) })
						unread += folder.unread
					end
				end
				local inbox = name == "INBOX"
				if inbox or #children > 0 then
					folder_nodes(layout, row_height, sidebar, { { key = "role:" .. name, name = name, unified_inbox = inbox, id = if not inbox and #children == 1 then children[1].id else nil, unread = if inbox then mail.inbox_unread or 0 else unread, children = children } }, state, nav_mail, 0, layout == "moonmail")
				end
			end
			if layout == "moonmail" or layout == "zen" then table.insert(sidebar, mailbox_row(layout, row_height, "Calendars", "calendar", "muted-foreground", nil, nil, state.pane == "calendars", "calendars")) end
			table.insert(sidebar, mailbox_row(layout, row_height, "Drafts", "file-text", "muted-foreground", "#8b929b", mail.draft_count or 0, state.pane == "drafts", "drafts"))
			table.insert(sidebar, mailbox_row(layout, row_height, "Outbox", "upload", "muted-foreground", "#8b929b", mail.outbox_pending_count or 0, state.pane == "outbox", "outbox"))
			if layout == "moonmail" or layout == "zen" then
				table.insert(sidebar, mailbox_row(layout, row_height, "People", "users", "muted-foreground", "#8b5cf6", nil, state.pane == "people", "people"))
			end
			table.insert(sidebar, ui.text { "Views", class = label_class })
			table.insert(sidebar, mailbox_row(layout, row_height, "Unread", "mail", "accent", nil, nil, state.pane == "mail" and nav_mail.filter == "unread", { action = "filter", value = "unread" }))
			table.insert(sidebar, mailbox_row(layout, row_height, "Flagged", "flag", "#f59e0b", "#f28b35", nil, state.pane == "mail" and nav_mail.filter == "starred", { action = "filter", value = "starred" }))
			local rz_counts = (mail.reply_zero or {}).counts or {}
			table.insert(sidebar, mailbox_row(layout, row_height, "Reply Zero", "reply", "accent", "#0ea5e9", (rz_counts.to_reply or 0) + (rz_counts.awaiting_reply or 0), state.pane == "reply-zero", "reply-zero"))
			table.insert(sidebar, mailbox_row(layout, row_height, "Mailing Lists", "list", "muted-foreground", nil, nil, state.pane == "lists", "lists"))
			if #(mail.smart_mailboxes or {}) > 0 then
				table.insert(sidebar, ui.text { "Smart Mailboxes", class = label_class })
				for _, smart in mail.smart_mailboxes do
					local unread = if smart.count then smart.count.unread else nil
					table.insert(sidebar, mailbox_row(layout, row_height, smart.name, "search", "accent", "#8b5cf6", unread, state.pane == "mail" and mail.active_saved_search == smart.id,
						{ action = "search_open", id = smart.id, source = smart.source, name = smart.name, sources = smart.sources }))
				end
			end
			table.insert(sidebar, mailbox_row(layout, row_height, "Mail Operations", "list-checks", "muted-foreground", nil, mail.unresolved_operations or 0, state.pane == "operations", "operations"))
			if dry_run_visible(mail) then
				table.insert(sidebar, mailbox_row(layout, row_height, "Dry Run", "bug", "muted-foreground", nil, #(mail.dry_runs or {}), state.pane == "dry-run", "dry-run"))
			end
			table.insert(sidebar, mailbox_row(layout, row_height, "Move & Folders", "folder-open", "muted-foreground", nil, nil, state.pane == "organize", "organize"))
			table.insert(sidebar, ui.text { if layout == "mailmate" then "Sources" else "Accounts", class = label_class })
			local sources = {}
			for _, source in mail.folder_tree or {} do
				local copy = table.clone(source)
				copy.icon = account_icon(source.name)
				table.insert(sources, copy)
			end
			folder_nodes(layout, row_height, sidebar, sources, state, nav_mail, 0, false)
			if #sources == 0 then table.insert(sidebar, mailbox_row(layout, row_height, "Connect an account…", "at-sign", "muted-foreground", nil, nil, state.pane == "settings", "connect-first-account")) end
		end
		local reader
		if state.pane == "settings" then
			-- The capture harness can mount the same window body for layout checks.
			reader = ui.mount "settings"
		elseif state.pane == "mailbox-chooser" or state.pane == "move-chooser" or state.pane == "copy-chooser" then
			reader = mailbox_chooser { state = state, mail = mail, layout = layout }
		elseif state.pane == "calendars" then
			reader = calendars { mail = mail, calendar = cal_state, state = state, layout = layout }
		elseif state.pane == "folders" then
			reader = folder_manager { state = state, mail = mail, layout = layout }
		elseif state.pane == "tags" then
			reader = tags { state = state, mail = mail, layout = layout }
		elseif state.pane == "toolbar" then
			reader = toolbar_editor { state = state, mail = mail, layout = layout }
		elseif state.pane == "rules" then
			reader = entry_rules { state = state, mail = mail, layout = layout }
		elseif state.pane == "hooks" then
			reader = ai_hooks { state = state, mail = mail, layout = layout }
		elseif state.pane == "partitions" then
			reader = search_partitions { mail = mail, layout = layout }
		elseif state.pane == "lists" then
			reader = mailbox_views { view = "lists", mail = mail, state = state, row_height = ROW, layout = layout }
		elseif state.pane == "reply-zero" then
			reader = reply_zero_view { mode = "list", mail = mail, layout = layout }
		elseif state.pane == "mailbox-style" then
			reader = mailbox_views { view = "style", mail = mail, state = state, layout = layout }
		elseif state.pane == "confirm-empty" and state.empty then
			reader = mailbox_views { view = "empty", mail = mail, state = state, layout = layout }
		elseif state.pane == "export" then
			reader = ui.column { class = "form", grow = true,
				ui.text { "Export original messages", class = "title" },
				ui.text { tostring(#(mail.move_selection or {})) .. " selected messages", weight = "semibold" },
				ui.text { "Choose a destination folder. Moonmail creates a new private subfolder containing exact, hash-verified .eml files and a completion manifest. Existing files are preserved.", tone = "muted" },
				ui.text { "Exports include the selected message on each checked row, not hidden replies. Import the resulting folder to recover message contents. Folder membership, flags, drafts, settings and credentials are not part of this export.", tone = "muted" },
				ui.row { lbtn(layout, { label = "Choose destination…", variant = "primary", compact = false, disabled = #(mail.move_selection or {}) == 0, msg = { export_messages = mail.move_selection, scope = mail.action_scope } }), lbtn(layout, { label = "Back to mail", compact = false, msg = "mail" }) },
			}
		elseif state.pane == "confirm-expunge" and state.expunge then
			local item = state.expunge
			reader = ui.column { class = "form", grow = true,
				ui.text { "Confirm permanent deletion", class = "title" },
				ui.text { if item.message then "Permanently delete “" .. item.subject .. "” from " .. item.name .. "?" else "Permanently delete all messages from the last synced inventory of " .. item.name .. "?" },
				ui.text { item.account .. (if item.epoch == 0 then " · Messages filed elsewhere stay in those folders. Messages filed only here are deleted permanently." else " · This removes the server copies and cannot be undone.") },
				ui.row { lbtn(layout, { label = "Cancel", variant = "ghost", compact = false, msg = "organize" }), lbtn(layout, { label = "Confirm permanent deletion", variant = "danger", icon = "trash-2", compact = false, msg = { confirm_expunge = true } }) },
			}
		elseif state.pane == "organize" then
			local items = { ui.text { "Move & folders", class = "title" },
				ui.text { "Move the selected message or checked rows. Remote moves upload while sync is active.", class = "muted" },
				ui.text { "Archive and Trash use server folder roles. Assign an override below if a role is missing or ambiguous.", class = "muted" },
				ui.row { action(layout, "Archive", "archive_messages", nil, { icon = "archive" }), action(layout, "Trash", "trash_messages", nil, { variant = "danger", icon = "trash-2" }), lbtn(layout, { label = "Manage folders…", msg = "folders" }), lbtn(layout, { label = "Mail operations", msg = "operations" }), lbtn(layout, { label = "Back to mail", msg = "mail" }) },
				ui.row {
					action(layout, "Mark selected read", "selection_flag", { messages = mail.move_selection, scope = mail.action_scope, kind = "seen", value = true }),
					action(layout, "Mark selected unread", "selection_flag", { messages = mail.move_selection, scope = mail.action_scope, kind = "seen", value = false }),
					action(layout, "Flag selected", "selection_flag", { messages = mail.move_selection, scope = mail.action_scope, kind = "flagged", value = true }),
					action(layout, "Unflag selected", "selection_flag", { messages = mail.move_selection, scope = mail.action_scope, kind = "flagged", value = false }),
				},
				lbtn(layout, { label = "Tags & keywords…", msg = "tags" }),
				ui.row {
					action(layout, "Mark All as Read", "mark_mailbox_read"),
					lbtn(layout, { label = "Color & symbol…", disabled = not mail.mailbox, msg = "mailbox-style" }),
					if mail.empty_folder then lbtn(layout, { label = "Empty “" .. mail.empty_folder.name .. "”…", variant = "danger", msg = { empty_prompt = mail.empty_folder } }) else nil,
				},
			}
			for _, folder in mail.deletion_folders or {} do
				table.insert(items, ui.row { align = "center", ui.text { folder.account .. " · " .. folder.name },
					lbtn(layout, { label = if folder.role == "trash" then "Empty Trash…" else "Empty Junk…", variant = "danger", msg = { expunge_prompt = folder } }),
					if selected and folder.id == mail.mailbox and folder.selected_uid then lbtn(layout, { label = "Delete Permanently…", variant = "danger", msg = { expunge_prompt = folder, message = selected.summary.id, subject = selected.summary.subject } }) else nil,
				})
			end
			for _, folder in mail.mailboxes or {} do
				if folder.selectable then table.insert(items, ui.row { padding = "small", align = "center",
					ui.column { grow = true, ui.text { folder.name, weight = "semibold" }, ui.text { folder.account .. (if folder.role then " · " .. folder.role else ""), tone = "muted", size = "small" } },
					action(layout, "Move here", "move_messages", { id = folder.id }),
					action(layout, "Copy here", "copy_messages", { id = folder.id }),
					action(layout, "Use as Archive", "folder_role", { id = folder.id, role = "archive" }),
					action(layout, "Use as Trash", "folder_role", { id = folder.id, role = "trash" }),
					action(layout, "Use as Drafts", "folder_role", { id = folder.id, role = "drafts" }),
					action(layout, "Use as Sent", "folder_role", { id = folder.id, role = "sent" }),
					action(layout, "Use as Junk", "folder_role", { id = folder.id, role = "junk" }),
					action(layout, "Server default", "folder_role", { id = folder.id, role = "default" }, { variant = "ghost" }),
				}) end
			end
			reader = ui.column { class = "form", grow = true, scroll = true, table.unpack(items) }
		elseif state.pane == "operations" then
			reader = mail_operations { mail = mail, state = state, row_height = math.max(24, ROW), layout = layout }
		elseif state.pane == "dry-run" then
			reader = dry_run { mail = mail, state = state, row_height = math.max(24, ROW), layout = layout }
		elseif outgoing then
			local preview = mail.outbox_reader or {}
			local item
			for _, row in mail.outbox or {} do if row.id == preview.id then item = row; break end end
			if item then
				reader = ui.column { grow = true, gap = "none",
					ui.column { class = "reader-head", gap = "none", shrink = false,
						header_field("From", item.sender, 68),
						header_field("Subject", if item.subject == "" then "(No subject)" else item.subject, 68),
						header_field("Queued", item.date_label, 68),
						header_field("Recipients", table.concat(item.recipients, ", "), 68),
					},
					ui.column { class = "reader-notice", padding = "small", gap = "small", shrink = false,
						ui.text { delivery_label(item) .. (if item.detail ~= "" then " · " .. item.detail else ""), weight = "medium" },
						if item.state == "unknown" and item.detail == "" then ui.text { "Check Sent before composing a replacement.", tone = "muted" } else nil,
						if item.sent_copy_state == "verified" or item.sent_status == "visible" then ui.text { "Copy verified in Sent", tone = "muted" }
						elseif item.state == "sent" or item.state == "unknown" then ui.text {
							if item.sent_copy_state == "unknown" then "Sent filing outcome unknown. Check for an existing copy."
							elseif item.sent_copy_state == "confirm" or item.sent_copy_state == "saved" then "Sent copy filed. Awaiting verification."
							elseif item.sent_status == "ambiguous" then "Multiple matching messages in Sent."
							elseif item.sent_status == "untracked" then "This older message has no tracked Message-ID."
							else "Sent copy unverified.", tone = "muted" } else nil,
						if (item.state == "queued" or item.state == "failed") and not item.editable then ui.text { "Older entry: no saved draft snapshot available for editing.", tone = "muted" } else nil,
						ui.row {
							if item.can_verify and item.sent_copy_state ~= "verified" and item.sent_status ~= "visible" then lbtn(layout, { label = if item.sent_copy_state == "unknown" or item.sent_copy_state == "confirm" or item.sent_copy_state == "saved" then "Check Sent copy" else "Check and file Sent copy", disabled = mail.demo or mail.busy, msg = { action = "outbox_verify", id = item.id } }) else nil,
							if item.sent_message then lbtn(layout, { label = "Show Sent copy", msg = { action = "outbox_sent", id = item.id } }) else nil,
							if item.state == "queued" then lbtn(layout, { label = "Send queued message", variant = "primary", disabled = mail.demo or mail.busy, msg = { action = "send", id = item.id }, to = "provider:mail" }) else nil,
							if item.state == "failed" then lbtn(layout, { label = "Retry submission", variant = "primary", disabled = mail.demo or mail.busy, msg = { action = "outbox_retry", id = item.id }, to = "provider:mail" }) else nil,
							if item.editable then lbtn(layout, { label = "Return to drafts", msg = { action = "outbox_edit", id = item.id } }) else nil,
							if item.state == "queued" or item.state == "failed" then action(layout, "Cancel", "outbox_cancel", { id = item.id }, { variant = "ghost" }) else nil,
						},
					},
					if preview.unavailable then ui.column { grow = true, padding = "normal", ui.text { "Message content unavailable", tone = "muted" } }
					elseif (mail.preferences or {}).reader_renderer == "native" then
						ui.column { grow = true, ui.view { name = "outbox-reader", id = "outbox-native", props = { revision = preview.revision } } }
					else ui.column { grow = true, ui.browser { id = "outbox-body", url = preview.url } },
				}
			else
				reader = ui.column { grow = true, justify = "center", align = "center", ui.text { if #(mail.outbox or {}) > 0 then "Select a message" elseif mail.outbox_show_history then "Outbox is empty" else "Outbox is empty. Verified messages are in sent history.", tone = "muted" } }
			end
		elseif state.pane == "links" then
			local links = mail.reader_links or { items = {} }
			local items = { ui.text { "Message links", class = "title" }, ui.text { "Open an HTTP(S) link in your system browser. The email reader stays local.", tone = "muted" }, ui.row { lbtn(layout, { label = "Back to mail", msg = "mail" }) } }
			for index, url in links.items or {} do
				table.insert(items, ui.row { align = "center", shrink = false, padding = "normal", ui.column { grow = true, ui.text { url, truncate = true, copy = url, tooltip = url } }, lbtn(layout, { label = "Open in browser", msg = { action = "reader_link", message = if selected then selected.summary.id else 0, index = index - 1 }, to = "provider:mail" }) })
			end
			if links.truncated then table.insert(items, ui.text { "Showing up to 100 links from the first 512 KiB of each message alternative.", tone = "muted" }) end
			if #(links.items or {}) == 0 then table.insert(items, ui.text { "No supported links found.", tone = "muted" }) end
			reader = ui.column { class = "form", grow = true, scroll = true, table.unpack(items) }
		elseif state.pane == "attachments" then
			local items = { ui.text { "Attachments", class = "title" },
				ui.text { if selected then selected.summary.subject else "Select a message", tone = "muted" },
				ui.text { "Save decoded files locally. Choose a new filename; existing files are not replaced.", tone = "muted" },
				lbtn(layout, { label = "Back to mail", msg = "mail" }),
			}
			for _, item in mail.attachments or {} do
				table.insert(items, ui.row { padding = "normal", align = "center", shrink = false,
					ui.column { grow = true, gap = "small", ui.text { item.name, weight = "semibold", truncate = true }, ui.text { item.media_type .. " · " .. file_size(item.bytes) .. (if item.inline then " · inline" else ""), tone = "muted", truncate = true } },
					lbtn(layout, { label = preview_label(mail), msg = { action = "attachment_preview", message = mail.attachment_message, part = item.id }, to = "provider:mail" }),
					lbtn(layout, { label = "Save As…", msg = { save_attachment = item.id, message = mail.attachment_message, name = item.name } }),
				})
			end
			if mail.attachment_message and #(mail.attachments or {}) == 0 then table.insert(items, ui.text { "This message has no attachments.", tone = "muted" }) end
			reader = ui.column { class = "form", grow = true, scroll = true, table.unpack(items) }
		elseif state.pane == "drafts" then
			local page = mail.drafts or { rows = {} }
			local items = page.rows or {}
			reader = ui.column { grow = true, gap = "none",
				ui.row { class = "drafts-heading", height = 48, shrink = false, align = "center",
					ui.text { "Drafts", class = "title" }, ui.text { tostring(mail.draft_count or 0) .. " saved", tone = "muted", size = "small" }, ui.spacer {},
					lbtn(layout, { label = "New message", icon = "square-pen", variant = "primary", compact = false, msg = "compose" }),
				},
				ui.row { height = 25, shrink = false, gap = "none", class = "mail-table-heading", cell("To", 240, true), cell("Subject", nil, true), cell("Account", 200, true), cell("Modified · UTC ↓", 180, true, nil, true) },
				if #items > 0 then ui.list { id = "drafts-list", count = #items, row_height = ROW, grow = true,
					row = function(i)
						local draft = items[i]
						return ui.row { height = ROW, shrink = false, align = "center", gap = "none", class = if i % 2 == 0 then "mail-table-row mail-table-row-even" else "mail-table-row",
							selected = mail.draft ~= nil and mail.draft.id == draft.id, tooltip = "Open in the composer window", msg = { action = "draft_open", id = draft.id },
							cell(if draft.recipients ~= "" then draft.recipients else "No recipients", 240, false), cell(if draft.subject ~= "" then draft.subject else "(No subject)", nil, false), cell(draft.account, 200, false, "muted"), cell(string.sub(draft.updated_label or "", 6, 22), 180, false, "muted"),
						}
					end,
				} else ui.column { grow = true, padding = "large", align = "center", justify = "center", ui.text { "No drafts on this page", tone = "muted" } },
				ui.row { class = "mail-table-footer", height = 30, shrink = false, align = "center", ui.text { "Newest edits first · click a draft to continue writing", size = "small", tone = "muted" }, ui.spacer {}, action(layout, "First", "drafts_first"), lbtn(layout, { label = "Next", disabled = not page.next, msg = { action = "drafts_next" }, to = "provider:mail" }) },
			}
		elseif state.pane == "people" then
			local people = mail.people or {}
			reader = ui.column { grow = true, gap = "none",
				ui.row { class = "drafts-heading", height = 48, shrink = false, align = "center",
					ui.text { "People", class = "title" }, ui.text { tostring(#people) .. " you write to most", tone = "muted", size = "small" }, ui.row { grow = true },
					lbtn(layout, { label = "Refresh", icon = "refresh-cw", compact = false, msg = { action = "people" }, to = "provider:mail" }),
				},
				ui.row { height = 25, shrink = false, gap = "none", class = "mail-table-heading", cell("Name", 220, true), cell("Address", nil, true), cell("Sent", 70, true), cell("Received", 80, true), cell("Total ↓", 80, true, nil, true) },
				if #people > 0 then ui.list { id = "people-list", count = #people, row_height = ROW, grow = true,
					row = function(i)
						local person = people[i]
						local query = "sender-address:" .. person.address .. " OR recipient-address:" .. person.address
						return ui.row { height = ROW, shrink = false, align = "center", gap = "none", class = if i % 2 == 0 then "mail-table-row mail-table-row-even" else "mail-table-row",
							tooltip = "Show all mail with " .. person.name, msg = { action = "search", value = query, person = true },
							cell(person.name, 220, false), cell(person.address, nil, false, "muted"), cell(tostring(person.sent), 70, false), cell(tostring(person.received), 80, false), cell(tostring(person.sent + person.received), 80, false),
						}
					end,
				} else ui.column { grow = true, padding = "large", align = "center", justify = "center", ui.text { "No one yet: people appear once you have written to them and they have written back", tone = "muted" } },
				ui.row { class = "mail-table-footer", height = 30, shrink = false, align = "center", ui.text { "Ranked by messages exchanged both ways · Junk and Trash ignored · click a person to see your mail with them", size = "small", tone = "muted" } },
			}
		elseif state.pane == "identities" then
			reader = identities_view(state, mail, layout)
		elseif not is_zen then
			local reader_msg = mail.reader_selected or selected
			reader = if reader_msg then ui.column { grow = true, gap = "none",
				ui.column { class = "reader-head", gap = "none", shrink = false,
					header_field("From", reader_msg.summary.sender .. " <" .. reader_msg.summary.address .. ">"),
					header_field("Subject", reader_msg.summary.subject),
					if mail.spamsieve_score ~= nil then header_field("SpamSieve score", tostring(mail.spamsieve_score)) else nil,
					header_field(if mail.date_header then "Date" else "Sort date", reader_msg.summary.date_label),
					if mail.received_date and mail.received_date ~= "" then header_field("Received", mail.received_date) else nil,
					table.unpack(reader_fields(mail, reader_msg)),
				},
				reader_strip(mail, layout),
				if (mail.reply_zero or {}).banner then reply_zero_view { mode = "banner", mail = mail, layout = layout } else nil,
				if mail.selected_hook_runs and #mail.selected_hook_runs > 0 then ai_hook_banner { runs = mail.selected_hook_runs, layout = layout } else nil,
				ui.row { class = "reader-notice", height = 32, shrink = false, align = "center",
					if mail.safety and mail.safety.message == reader_msg.summary.id then
						ui.row {
							class = "safety-pill safety-pill-" .. (mail.safety.verdict or "neutral"),
							shrink = false, align = "center",
							tooltip = (mail.safety.title or "Message Safety") .. " — Click to inspect DMARC, DKIM, SPF & route gates (" .. keymap { hint = "reader.message_safety", mail = mail } .. ")",
							msg = "open", to = "message-safety",
							ui.icon { name = "shield", size = "small", style = { color = "safety-" .. (mail.safety.verdict or "neutral") } },
							ui.text { mail.safety.badge or "Safety", size = "small", style = { color = "safety-" .. (mail.safety.verdict or "neutral"), weight = "semibold" } },
						}
					else ui.icon { name = "shield", size = "small" },
					ui.text { if mail.reader_source == "raw" then "Raw message · read-only" elseif mail.reader_source == "html" then "HTML source · read-only" elseif reader_msg.html and state.rich then "HTML" else "Plain text", size = "small" },
					if mail.selected_muted then ui.icon { name = "bell-off", size = "small" } else nil,
					if mail.selected_muted then ui.text { "Muted thread", size = "small", tone = "muted" } else nil,
					if mail.selected_muted and mail.mute_account then lbtn(layout, { label = if mail.mute_archive then "New replies: read + archived" else "New replies: read", variant = "ghost",
						tooltip = "Toggle whether this account's muted replies that reach the Inbox also move to its Archive folder",
						msg = { action = "mute_archive", account = mail.mute_account, value = not mail.mute_archive }, to = "provider:mail" }) else nil,
					ui.spacer {},
					if (mail.unsubscribe or {}).available then lbtn(layout, { label = "Unsubscribe…", variant = "ghost", msg = { unsubscribe_prompt = reader_msg.summary.id } }) else nil,
					lbtn(layout, { label = "Save .eml…", variant = "ghost", msg = { save_message = reader_msg.summary.id } }), lbtn(layout, { label = "Links…", variant = "ghost", msg = "links" }), lbtn(layout, { label = "Attachments…", variant = "ghost", msg = { action = "attachments", message = reader_msg.summary.id } }),
					lbtn(layout, { label = "Raw", variant = "ghost", on = mail.reader_source == "raw", tooltip = "Show Raw Message (verified original, read-only)", msg = { action = "reader_source", value = "raw", message = reader_msg.summary.id }, to = "provider:mail" }),
					lbtn(layout, { label = "Source", variant = "ghost", on = mail.reader_source == "html", tooltip = "Show HTML Source (read-only)", msg = { action = "reader_source", value = "html", message = reader_msg.summary.id }, to = "provider:mail", disabled = not reader_msg.html }),
					lbtn(layout, { icon = "zoom-out", variant = "ghost", tooltip = "Zoom Out", msg = { action = "reader_zoom", value = "out" }, to = "provider:mail" }),
					lbtn(layout, { label = tostring(mail.reader_zoom or 100) .. "%", variant = "ghost", tooltip = "Actual Size", msg = { action = "reader_zoom", value = "actual" }, to = "provider:mail" }),
					lbtn(layout, { icon = "zoom-in", variant = "ghost", tooltip = "Zoom In", msg = { action = "reader_zoom", value = "in" }, to = "provider:mail" }),
					lbtn(layout, { label = if state.rich and reader_msg.html then "Plain text" else "HTML", variant = "ghost", msg = "rich", disabled = not reader_msg.html or mail.reader_source ~= nil }),
				},
				unsubscribe_row(state, mail, reader_msg, layout),
				if mail.invitation_organizer then ui.row { class = "reader-notice", height = 32, shrink = false, align = "center",
					lbtn(layout, { label = "Email acceptance to " .. mail.invitation_organizer, icon = "calendar", disabled = mail.demo or mail.busy, msg = { action = "calendar_mail_accept", message = reader_msg.summary.id }, to = "provider:mail" }),
				} else nil,
				if mail.reader_notice and mail.reader_notice ~= "" then ui.text { mail.reader_notice, size = "small", tone = "muted" } else nil,
				if state.rich and reader_msg.html and mail.remote_images and mail.remote_images.present then
					ui.row { class = "reader-notice", height = 32, shrink = false, align = "center",
						ui.text { mail.remote_images.status, size = "small" }, ui.spacer {},
						if mail.remote_images.can_load then lbtn(layout, { label = "Load images", variant = "accent",
							msg = { action = "reader_remote_images", message = reader_msg.summary.id } }) else nil,
					} else nil,
				if security_notice_visible(mail, reader_msg) then security_notice { mail = mail, selected = reader_msg, layout = layout } else nil,
				if mail.reader_images and mail.reader_images ~= "" then ui.text { mail.reader_images, size = "small", tone = "muted" } else nil,
				if #(mail.thread_warnings or {}) > 0 then ui.text { table.concat(mail.thread_warnings, "\n"), size = "small", tone = "muted" } else nil,
				ui.column { grow = true, if mail.preferences and mail.preferences.reader_renderer == "native" or (mail.security or {}).in_memory then
					ui.view { name = "mail-reader", id = "message-reader-native", props = { revision = mail.reader_revision, rich = state.rich and reader_msg.html } }
				elseif (mail.html_url or "") == "" and (mail.plain_url or "") == "" then
					ui.view { name = "mail-webkit-reader", id = "message-reader-webkit", props = { revision = mail.reader_revision, rich = state.rich and reader_msg.html } }
				else ui.browser { id = "message-reader", url = if state.rich and mail.html_url ~= "" then mail.html_url else mail.plain_url } },
			} else ui.column { class = "form", ui.text { "No message selected", tone = "muted" } }
		end
		local checked_cleared = mail_seq <= (opt.clear_checked_seq or -1)
		local effective_checked_count = if checked_cleared then 0 else (mail.checked_count or 0)
		local no_action = not selected or mail.selected_moving
		local no_bulk = outgoing or not selected and effective_checked_count == 0
		local count = if outgoing then (if mail.outbox_show_history then mail.outbox_count else mail.outbox_pending_count) or 0 else mail.page_count or 0
		-- True totals for every page of this list (scope_count), never the loaded page.
		local scope = mail.scope_count or { total = mail.page_count or 0, unread = 0 }
		local scope_unread = scope.unread or 0
		if not outgoing then count = scope.total or 0 end
		local count_label = if outgoing then tostring(count) else scope_number(scope.total, scope.total_more)
		local count_summary = if state.pane == "operations" then tostring(mail.unresolved_operations or 0) .. " unresolved"
			elseif state.pane == "dry-run" then tostring(#(mail.dry_runs or {})) .. " held back"
			elseif outgoing then count_label .. (if count == 1 then " message" else " messages")
			else count_label .. (if mail.threaded then (if count == 1 then " thread" else " threads") elseif count == 1 then " message" else " messages") .. (if scope_unread > 0 then " · " .. scope_number(scope_unread, scope.unread_more) .. " unread" else "")
		-- Panes own one inset border each. Split handles still resize, but
		-- their overlay hairlines would double borders and disappear behind WebKit.
		local position = (mail.preferences or {}).list_position or "automatic"
		local effective_position = if position == "left" or (position == "automatic" and layout == "mail") then "left" else "top"
		local list_model, list_footer, correspondence_pane
		local related_items, related_count, related_loading, related_selected, related_list_key = nil, 0, false, nil, "pairs"
		if state.pane == "mail" or outgoing then
			local related_asc = (mail.related_sort == "date" or mail.related_sort == nil) and mail.related_ascending == true
			local related = mail.related_rows
			if not related then
				related = table.clone((mail.related or {}).rows or {})
				if mail.related and mail.related.anchor then
					if related_asc then table.insert(related, mail.related.anchor) else table.insert(related, 1, mail.related.anchor) end
				end
			end
			local items = mail.rows
			local anchor = if selected then mail.anchor else nil
			local key = mail.list_key or "initial"
			local threaded = mail.threaded
			local date_asc = (mail.sort == "date" or mail.sort == nil) and mail.ascending == true
			if not outgoing and nav_active and opt.selected_id then
				anchor = opt.selected_id
			end
			local opt_mut = if not outgoing and mut_active then opt else nil
			local item_count = #(items or {})
			local p_row = mail.scroll_to_row
			local p_seq = mail.scroll_seq or 0
			local list_scroll_to = nil
			if not outgoing and item_count > 0 then
				if p_row and p_seq > 0 then
					list_scroll_to = { row = math.clamp(p_row, 1, item_count), seq = p_seq }
				elseif date_asc then
					list_scroll_to = { row = item_count, seq = 1 }
				end
			end
			local list_font_size = (mail.preferences or {}).font_size or 12
			local list_columns = if is_zen then nil else columns(mail, false, state)
			local list_header = if is_zen then nil else table_header(false, state, mail)
			if outgoing then
				items = {}
				for _, entry in mail.outbox or {} do
					table.insert(items, { id = entry.id, sender = table.concat(entry.recipients, ", "), subject = if entry.subject == "" then "(No subject)" else entry.subject,
						date_label = entry.date_label, date_fmt = entry.date_fmt, delivery = delivery_label(entry) })
				end
				anchor = (mail.outbox_reader or {}).id
				key = "outbox-" .. tostring(if items[1] then items[1].id else 0)
				threaded = false
				if not is_zen then
					list_columns = { { field = "sender", width = 200 }, { field = "subject", width = 0 }, { field = "delivery", width = 145 }, { field = "date", width = 156 } }
					list_header = ui.row { height = 25, shrink = false, gap = "none", class = "mail-table-heading",
						cell("Recipients", 200, true), cell("Subject", nil, true), cell("Delivery", 145, true), cell("Queued", 156, true, nil, true) }
				end
			end
			local shown = if outgoing then #items else mail.page_count or item_count
			local has_pages = outgoing or mail.previous or mail.more
			if not is_zen then
				list_footer = ui.row { height = 30, class = "mail-table-footer", shrink = false, align = "center",
					-- The Outbox footer trades the shown count for its history toggle.
					if outgoing then action(layout, if mail.outbox_show_history then "Hide sent history" else "Show sent history", "outbox_history")
					else ui.text { tostring(shown) .. (if threaded then " threads" elseif shown == 1 then " message" else " messages") .. " shown", class = "muted" },
					ui.spacer {},
					if has_pages then action(layout, if not outgoing and date_asc then "Latest" else "First", if outgoing then "outbox_first" else "first", nil, { variant = "ghost" }) else nil,
					if has_pages then lbtn(layout, { label = if not outgoing and date_asc then "Older" else "Previous", variant = "ghost", disabled = not (if outgoing then mail.outbox_previous else mail.previous), msg = { action = if outgoing then "outbox_previous" else "previous" }, to = "provider:mail" }) else nil,
					if has_pages then lbtn(layout, { label = if not outgoing and date_asc then "Newer" else "Next", variant = "ghost", disabled = not (if outgoing then mail.outbox_more else mail.more), msg = { action = if outgoing then "outbox_more" else "next" }, to = "provider:mail" }) else nil,
				}
			end
			related_items = related
			related_count = if mail.related_count ~= nil then mail.related_count else #related
			related_loading = if mail.related_loading ~= nil then mail.related_loading == true else (mail.related == nil and mail.anchor ~= nil)
			local related_more = if mail.related_more ~= nil then mail.related_more == true else (mail.related ~= nil and mail.related.next ~= nil)
			local related_ver = mail.related_version or 0
			local related_scroll = if #related > 0 then (if related_ver > 0 then { row = if related_asc then #related else 1, seq = related_ver } elseif related_asc then { row = #related, seq = 1 } else nil) else nil
			related_list_key = (if mail.related_thread then "thread" else "pairs") .. "-" .. (mail.related_sort or "date") .. "-" .. tostring(mail.related_ascending == true)
			related_selected = if nav_active and opt.selected_id then opt.selected_id elseif selected then selected.summary.id else nil
			local main_multi = not outgoing and not mail.related_focus and effective_checked_count > 0
			local related_multi = mail.related_focus == true and effective_checked_count > 0
			correspondence_pane = if outgoing or is_zen then nil else ui.column { grow = true, gap = "none",
				ui.row { height = 30, class = "correspondence-title", shrink = false, align = "center",
					ui.text { if mail.related_thread then "Reply Thread" else "Correspondence", weight = "medium" },
					ui.spacer {}, ui.text { tostring(related_count) .. " · anchor pinned", class = "muted" },
					lbtn(layout, { icon = "list", variant = "ghost", on = mail.related_thread == true, tooltip = if mail.related_thread then "Show Correspondence" else "Show reply thread", msg = { action = "related_mode", anchor = mail.anchor }, to = "provider:mail" }),
				},
				table_header(true, state, mail),
				rows(related, related_selected, related_multi, true, related_list_key, false, columns(mail, true, state), false, list_font_size, related_scroll, related_asc, related_loading, opt_mut),
				if related_more or mail.related_previous then ui.row { height = 30, class = "mail-table-footer", shrink = false, align = "center", action(layout, "First", "related_first", { anchor = mail.anchor }, { variant = "ghost" }), lbtn(layout, { label = "Next", variant = "ghost", disabled = not related_more, msg = { action = "related_next", anchor = mail.anchor }, to = "provider:mail" }) } else nil,
			}
			list_model = {
				items = items, anchor = anchor, key = key, threaded = threaded, date_asc = date_asc,
				opt_mut = opt_mut, list_scroll_to = list_scroll_to, list_font_size = list_font_size,
				list_columns = list_columns, list_header = list_header, shown = shown,
				has_pages = has_pages, main_multi = main_multi,
			}
		end

		local alerts = ui.column { gap = "none", shrink = false,
			if showing_calendar and cal_state.error and cal_state.error ~= "" then ui.text { cal_state.error, class = "error" } elseif mail.error and mail.error ~= "" then ui.text { mail.error, class = "error" } elseif mail.spamsieve_error and (mail.spamsieve or {}).enabled then ui.text { "SpamSieve paused · see Settings → Junk Mail", class = "error" } else nil,
			if state.pane ~= "calendars" and not outgoing and effective_checked_count > 0 then ui.row { height = 34, shrink = false, padding = "small", align = "center", class = "reader-notice",
				ui.text { tostring(effective_checked_count) .. (if effective_checked_count == 1 then " message selected" else " messages selected") .. (if mail.threaded and not mail.related_focus then " · thread rows select only their representative" else ""), tone = "accent" },
				ui.spacer {}, action(layout, "Clear selection", "clear_selection", nil, { variant = "ghost" }),
			} else nil,
		}
		local sync_status = sync.status or mail.status or "Opening local archive…"
		local sync_schedule = sync.sync_schedule or mail.sync_schedule or ""
		local status_bar = if is_zen then nil else ui.row { class = "status", height = 22, shrink = false, align = "center", ui.text { sync_status }, ui.spacer {}, ui.text { sync_schedule, tone = "muted" } }
		local linux = app.window and (app.window.platform == "linux" or app.window.platform == "windows")
		local zen_reading_mail = is_zen and state.pane == "mail" and state.zen_reading == true
		local reader_msg = if zen_reading_mail then (mail.reader_selected or selected) else nil
		local ctx = {
			state = state, mail = mail, nav_mail = nav_mail, sync = sync, cal = cal, layout = layout,
			linux = linux, outgoing = outgoing, showing_calendar = showing_calendar,
			title = title, count_summary = count_summary, total_unread = total_unread,
			selected = selected, no_action = no_action, no_bulk = no_bulk,
			sidebar = sidebar, reader = reader, list = props.list, list_model = list_model,
			list_footer = list_footer, correspondence_pane = correspondence_pane,
			related_items = related_items, related_count = related_count, related_loading = related_loading,
			related_selected = related_selected, related_list_key = related_list_key,
			effective_position = effective_position, alerts = alerts, status_bar = status_bar,
			first_sync = first_sync_prompt(mail, sync, layout), dry_run_visible = dry_run_visible(mail),
			reader_attachments_strip = if reader_msg then reader_strip(mail, layout) else nil,
			reader_unsubscribe_row = if reader_msg then unsubscribe_row(state, mail, reader_msg, layout) else nil,
			reader_security_notice = if reader_msg and security_notice_visible(mail, reader_msg) then security_notice { mail = mail, selected = reader_msg, layout = layout } else nil,
		}
		local window = if is_zen then layout_zen(ctx) else layout_classic(ctx)
		local with_palette = if state.zen_palette == true then ui.column { grow = true, gap = "none", window, mail_command_palette(ctx) } else window
		local content = scramble_view { tree = with_palette, enabled = mail.scrambled }
		local sheet = if state.shortcuts_open == true then shortcuts_sheet { open = true, mail = mail, layout = layout } else nil
		if not linux and not sheet then return content end
		return ui.column { grow = true, gap = "none", if linux then props.linux_menu_bar(app.window) else nil, content, sheet }
	end,
}
