-- Crypt-inspired Zen layout shell: four tonal strata (canvas -> tray -> float -> sheet),
-- minimal top band with recessed Split tabs, day-separated one-line rows with snippets,
-- in-place editorial reader, floating bottom ⌘K command dock, and on-demand Folders &
-- Correspondence drawers.

local layout_button = use "layout-button"
local layout_segmented = use "layout-segmented"

local ZEN_ROW_HEIGHT = 36

local function kcap(text)
	return ui.row { height = 19, shrink = false, align = "center", justify = "center", class = "zen-kcap",
		ui.text { text, style = { font_size = 10.5, weight = "medium", color = "muted-foreground" } },
	}
end

local function quiet_btn(icon, label, tip, msg, to, on, disabled)
	return ui.row {
		height = 30, shrink = false, hug = true, align = "center", justify = "center",
		class = "zen-quiet-btn",
		state = if disabled then "disabled" elseif on then "on" else nil,
		cursor = if disabled then nil else "pointer",
		tooltip = tip,
		msg = if disabled then nil else msg,
		to = if disabled then nil else to,
		if icon then ui.icon { name = icon, style = { font_size = 14, color = if on then "foreground" else nil } } else nil,
		if label and label ~= "" then ui.text { label, style = { font_size = 13, weight = "normal" } } else nil,
	}
end

local function zen_time_label(mail)
	local fmt = mail.date_fmt
	if not fmt then
		return string.sub(mail.date_label or "", 6, 16)
	end
	if fmt.full == "Today" then return fmt.time end
	if fmt.full == "Yesterday" then return "Yesterday" end
	return fmt.short
end

local function build_splits(state, mail, nav_mail)
	local tabs = {
		{
			id = "inbox",
			label = "Inbox",
			active = state.pane == "mail" and nav_mail.unified_inbox == true and (nav_mail.filter == nil or nav_mail.filter == "all") and not mail.active_saved_search,
			msg = { action = "inbox" },
		},
		{
			id = "unread",
			label = "Unread",
			active = state.pane == "mail" and nav_mail.filter == "unread",
			msg = { action = "filter", value = "unread" },
		},
		{
			id = "flagged",
			label = "Flagged",
			active = state.pane == "mail" and nav_mail.filter == "starred",
			msg = { action = "filter", value = "starred" },
		},
	}
	local smarts = mail.smart_mailboxes or {}
	if #smarts > 0 then
		for index = 1, math.min(3, #smarts) do
			local smart = smarts[index]
			table.insert(tabs, {
				id = "smart-" .. tostring(smart.id),
				label = smart.name,
				active = state.pane == "mail" and mail.active_saved_search == smart.id,
				msg = { action = "search_open", id = smart.id, source = smart.source, name = smart.name, sources = smart.sources },
			})
		end
	else
		table.insert(tabs, {
			id = "all",
			label = "All",
			active = state.pane == "mail" and not nav_mail.unified_inbox and not nav_mail.mailbox and not nav_mail.account and (nav_mail.filter == nil or nav_mail.filter == "all") and not mail.active_saved_search,
			msg = { action = "folder", id = 0 },
		})
	end
	local items = {}
	for _, tab in tabs do
		table.insert(items, ui.row {
			height = 26, shrink = false, hug = true, align = "center", justify = "center",
			class = "zen-tab",
			selected = tab.active,
			cursor = "pointer",
			msg = tab.msg,
			ui.text { tab.label, style = { font_size = 12.5, weight = "medium" } },
		})
	end
	return ui.row { height = 34, shrink = false, align = "center", class = "zen-well", table.unpack(items) }
end

local function zen_rows(items, anchor, key, outgoing, scroll_to, follow_bottom, opt_mut)
	local list = items or {}
	if #list == 0 then
		return ui.column { grow = true, padding = "large", justify = "center", align = "center",
			ui.text { "Nothing here", tone = "muted" },
		}
	end
	return ui.list {
		id = "zen-rows-" .. key,
		count = #list,
		row_height = ZEN_ROW_HEIGHT,
		grow = true,
		follow = follow_bottom,
		scroll_to = scroll_to,
		row = function(i)
			local item = list[i]
			if item.thread_pager then
				return ui.row { key = "zen-pager-" .. tostring(item.id), height = ZEN_ROW_HEIGHT, shrink = false, align = "center", padding = "normal", gap = "normal",
					ui.text { "More replies", tone = "muted", size = "small" },
					if item.thread_more then ui.row { msg = { action = "thread_next", id = item.id, cursor = item.thread_cursor }, to = "provider:mail", ui.text { "Load next 100", tone = "accent", size = "small" } } else nil,
				}
			end
			local row_key = tostring(item.id)
			local unread = item.unread == true
			local starred = item.starred == true
			local hidden = false
			if opt_mut then
				if opt_mut.unread[row_key] ~= nil then unread = opt_mut.unread[row_key] end
				if opt_mut.starred[row_key] ~= nil then starred = opt_mut.starred[row_key] end
				hidden = opt_mut.hidden[row_key] == true
			end
			local is_selected = anchor == item.id
			local prev_day = if i > 1 then (list[i - 1].date_fmt and list[i - 1].date_fmt.full) else nil
			local cur_day = item.date_fmt and item.date_fmt.full
			local day_break = i > 1 and cur_day ~= nil and prev_day ~= nil and cur_day ~= prev_day
			local count_badge = if (item.thread_count or 1) > 1 then tostring(item.thread_count) else nil
			local snippet = item.snippet or ""
			local time_str = zen_time_label(item)
			return ui.column {
				key = row_key,
				height = ZEN_ROW_HEIGHT,
				shrink = false,
				justify = "center",
				class = if day_break then "zen-row-wrap zen-row-day-break" else "zen-row-wrap",
				ui.row {
					height = ZEN_ROW_HEIGHT - 4,
					shrink = false,
					align = "center",
					class = "zen-row",
					selected = is_selected,
					cursor = "pointer",
					msg = if outgoing then { action = "outbox_select", id = item.id } else nil,
					pointer = if outgoing then nil else { zen_row_click = item.id },
					-- Sparing unread dot: only accent on the row.
					ui.row { width = 12, shrink = false, align = "center", justify = "center",
						if unread then ui.row { width = 6, height = 6, shrink = false, style = { background = "zen-accent", radius = 999 } } else nil,
					},
					-- Sender + quiet thread count.
					ui.row { width = 176, shrink = false, align = "center", style = { gap = 6 },
						ui.column { grow = true, shrink = true,
							ui.text { item.sender or "", truncate = true, tone = if hidden then "muted" else nil,
								style = { font_size = 13.5, weight = if unread then "semibold" else "medium" } },
						},
						if count_badge then ui.text { count_badge, style = { font_size = 11.5, color = "muted-foreground" } } else nil,
					},
					-- Subject + inline muted snippet.
					ui.row { grow = true, shrink = true, align = "center", style = { gap = 10 },
						ui.text { item.subject or "(No subject)", truncate = true, tone = if hidden then "muted" else nil,
							style = { font_size = 13.5, weight = if unread then "semibold" else "normal" } },
						if snippet ~= "" then ui.column { grow = true, shrink = true,
							ui.text { snippet, truncate = true, style = { font_size = 13, color = "muted-foreground" } },
						} else ui.spacer {},
					},
					if item.attachments then ui.icon { name = "paperclip", style = { font_size = 12, color = "muted-foreground" } } else nil,
					if starred then ui.icon { name = "app-flag", style = { font_size = 12, color = "flag" } } else nil,
					ui.row { width = 68, shrink = false, justify = "end", align = "center",
						ui.text { time_str, style = { font_size = 12, color = "muted-foreground" } },
					},
				},
			}
		end,
	}
end

local function zen_reader_view(ctx)
	local state, mail = ctx.state, ctx.mail
	local reader_msg = mail.reader_selected or ctx.selected
	if not reader_msg then
		return ui.column { grow = true, align = "center", justify = "center", gap = "small",
			ui.text { "No message selected", tone = "muted" },
			layout_button { layout = "zen", compact = true, label = "Back to list", msg = "zen-back" },
		}
	end
	local summary = reader_msg.summary
	local related_count = ctx.related_count or 0
	local safety = mail.safety
	local show_safety = safety and safety.message == summary.id
	local muted_thread = mail.selected_muted == true
	return ui.column { grow = true, gap = "none",
		-- Calm top reader action bar.
		ui.row { height = 44, shrink = false, align = "center", class = "zen-reader-bar",
			quiet_btn("arrow-left", ctx.title, "Back to list · Esc", "zen-back"),
			if show_safety then
				ui.row {
					class = "safety-pill safety-pill-" .. (safety.verdict or "neutral"),
					shrink = false, align = "center", cursor = "pointer",
					tooltip = (safety.title or "Message Safety") .. " — Click to inspect (⇧⌘I)",
					msg = "open", to = "message-safety",
					ui.icon { name = "shield", size = "small", style = { color = "safety-" .. (safety.verdict or "neutral") } },
					ui.text { safety.badge or "Safety", size = "small", style = { color = "safety-" .. (safety.verdict or "neutral"), weight = "semibold" } },
				}
			else nil,
			if muted_thread then ui.text { "Muted", size = "small", tone = "muted" } else nil,
			ui.spacer {},
			quiet_btn("reply", "Reply", "Reply", "reply"),
			quiet_btn("archive", "Archive", "Archive · ⇧⌘A", { action = "archive_messages" }),
			quiet_btn("trash-2", nil, "Move to Trash", { action = "trash_messages" }),
			quiet_btn("flag", nil, "Toggle flag", { action = "star" }),
			quiet_btn("mail-open", nil, "Mark unread · ⇧⌘U", { action = "unread" }),
			quiet_btn("columns-2", "Correspondence · " .. tostring(related_count), "Toggle Correspondence drawer", "zen-correspondence", nil, state.zen_correspondence == true),
			if reader_msg.html then quiet_btn(nil, if state.rich then "Plain" else "HTML", "Toggle HTML / Plain text", "rich") else nil,
		},
		-- Editorial subject & sender header.
		ui.column { shrink = false, class = "zen-reader-head",
			ui.text { summary.subject ~= "" and summary.subject or "(No subject)", style = { font_size = 19, weight = "semibold" } },
			ui.row { align = "center", shrink = false, style = { gap = 8 },
				ui.text { summary.sender, style = { font_size = 13.5, weight = "semibold" } },
				if summary.address and summary.address ~= "" then ui.text { "<" .. summary.address .. ">", style = { font_size = 12.5, color = "muted-foreground" }, copy = summary.address } else nil,
				ui.spacer {},
				ui.text { summary.date_label or "", style = { font_size = 12, color = "muted-foreground" } },
			},
		},
		ctx.reader_attachments_strip,
		ctx.reader_unsubscribe_row,
		if state.rich and reader_msg.html and mail.remote_images and mail.remote_images.present then
			ui.row { class = "reader-notice", height = 32, shrink = false, align = "center",
				ui.text { mail.remote_images.status, size = "small" }, ui.spacer {},
				if mail.remote_images.can_load then layout_button { layout = "zen", compact = true, label = "Load images", variant = "accent", msg = { action = "reader_remote_images", message = summary.id } } else nil,
			}
		else nil,
		ctx.reader_security_notice,
		-- Clean full-height body.
		ui.column { grow = true,
			if mail.preferences and mail.preferences.reader_renderer == "native" or (mail.security or {}).in_memory then
				ui.view { name = "mail-reader", id = "message-reader-native", props = { revision = mail.reader_revision, rich = state.rich and reader_msg.html } }
			else
				ui.browser { id = "message-reader", url = if state.rich and mail.html_url ~= "" then mail.html_url else mail.plain_url }
		},
	}
end

local function zen_correspondence_drawer(ctx)
	local mail = ctx.mail
	local items = ctx.related_items or {}
	local selected_id = ctx.related_selected
	local sender_name = if ctx.selected and ctx.selected.summary then ctx.selected.summary.sender else nil
	return ui.column { width = 286, shrink = false, gap = "none", class = "zen-corr-drawer",
		ui.row { shrink = false, align = "center", class = "zen-corr-head",
			ui.column { grow = true, gap = "none",
				ui.text { if mail.related_thread then "Reply Thread" else "Correspondence", style = { font_size = 13, weight = "semibold" } },
				ui.text { tostring(ctx.related_count or #items) .. (if sender_name then " · " .. sender_name else " messages"), size = "small", tone = "muted", truncate = true },
			},
			quiet_btn("list", nil, if mail.related_thread then "Show Correspondence" else "Show reply thread", { action = "related_mode", anchor = mail.anchor }, "provider:mail", mail.related_thread == true),
			quiet_btn("x", nil, "Close Correspondence", "zen-correspondence"),
		},
		if #items == 0 then
			ui.column { grow = true, padding = "large", align = "center", justify = "center",
				ui.text { if ctx.related_loading then "Loading…" else "No related messages", tone = "muted", size = "small" },
			}
		else
			ui.list {
				id = "zen-corr-" .. (ctx.related_list_key or "pairs"),
				count = #items,
				row_height = 48,
				grow = true,
				row = function(i)
					local row = items[i]
					local active = selected_id == row.id
					return ui.column {
						key = "zc-" .. tostring(row.id),
						height = 48, shrink = false, justify = "center",
						style = { padding = { 2, 8 } },
						ui.column {
							class = "zen-corr-row",
							selected = active,
							cursor = "pointer",
							gap = "none",
							pointer = { zen_related_click = row.id },
							ui.text { row.subject or "(No subject)", truncate = true, style = { font_size = 12.5, weight = if active then "semibold" else "normal" } },
							ui.row { align = "center", style = { gap = 6 },
								ui.column { grow = true, shrink = true, ui.text { row.sender or "", truncate = true, style = { font_size = 11, color = "muted-foreground" } } },
								ui.text { zen_time_label(row), style = { font_size = 11, color = "muted-foreground" } },
							},
						},
					}
				end,
			},
	}
end

local function zen_folders_overlay(ctx)
	local state, sync, mail = ctx.state, ctx.sync, ctx.mail
	local sync_status = sync.status or mail.status or "Local archive · Idle"
	return ui.overlay {
		open = state.zen_folders == true,
		dismiss = "zen-close-overlays",
		place = "left",
		backdrop = true,
		width = 264,
		keys = { escape = "zen-close-overlays" },
		content = ui.column { grow = true, gap = "none", class = "zen-sheet",
			ui.row { height = 34, shrink = false, align = "center", style = { padding = { 0, 8 } },
				ui.text { "Folders", style = { font_size = 13, weight = "semibold" } },
				ui.spacer {},
				quiet_btn("x", nil, "Close · Esc", "zen-close-overlays"),
			},
			ui.column { grow = true, scroll = true, style = { gap = 1 }, table.unpack(ctx.sidebar) },
			ui.row { height = 36, shrink = false, align = "center", class = "sidebar-footer",
				ui.row { width = 7, height = 7, shrink = false, style = { background = "live", radius = 999 } },
				ui.column { grow = true, shrink = true, ui.text { sync_status, truncate = true, size = "small", tone = "muted" } },
				quiet_btn("settings", nil, "Settings · ⌘,", "settings"),
			},
		},
	}
end

local function zen_palette_overlay(ctx)
	local state = ctx.state
	local q = string.lower(state.query or "")
	local commands = {
		{ label = "Compose New Message", keys = { "⌘N" }, msg = "compose" },
		{ label = "Go to Mailbox…", keys = { "⌘L" }, msg = "mailbox-chooser" },
		{ label = "Toggle Folders Sheet", keys = { "⌥⌘S" }, msg = "zen-folders" },
		{ label = "Toggle Correspondence Drawer", keys = { "C" }, msg = "zen-correspondence" },
		{ label = "Toggle Assistant", keys = { "⌘J" }, msg = "toggle-agent" },
		{ label = "Open Calendars", keys = {}, msg = "calendars" },
		{ label = "Open Drafts", keys = {}, msg = "drafts" },
		{ label = "Open People", keys = {}, msg = "people" },
		{ label = "Open Settings…", keys = { "⌘," }, msg = "settings" },
		{ label = "Switch Layout → MailMate", keys = { "⌘1" }, msg = { action = "layout", value = "mailmate" }, to = "provider:mail" },
		{ label = "Switch Layout → Mail.app", keys = { "⌘2" }, msg = { action = "layout", value = "mail" }, to = "provider:mail" },
		{ label = "Switch Layout → Moonmail", keys = { "⌘3" }, msg = { action = "layout", value = "moonmail" }, to = "provider:mail" },
	}
	local rows = {}
	for _, cmd in commands do
		if q == "" or string.find(string.lower(cmd.label), q, 1, true) then
			local caps = {}
			for _, cap in cmd.keys do table.insert(caps, kcap(cap)) end
			table.insert(rows, ui.row {
				height = 36, shrink = false, align = "center", class = "zen-palette-row", cursor = "pointer",
				msg = cmd.msg, to = cmd.to,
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
					submit = { action = "search" },
					keys = { escape = "zen-close-overlays" },
				},
				kcap("Esc"),
			},
			ui.column { scroll = true, style = { padding = 6, gap = 1, height = 300 },
				if q ~= "" then
					ui.row {
						height = 36, shrink = false, align = "center", class = "zen-palette-row", selected = true, cursor = "pointer",
						msg = { action = "search" },
						ui.icon { name = "search", style = { font_size = 13, color = "accent" } },
						ui.column { grow = true, ui.text { "Search all messages for “" .. state.query .. "”", style = { font_size = 13, weight = "medium" } } },
						kcap("↩"),
					}
				else nil,
				table.unpack(rows),
			},
		},
	}
end

return component {
	example = {},
	title = "Zen mail layout",
	build = function(ctx)
		if not ctx or not ctx.mail then return ui.column {} end
		local state, mail, sync = ctx.state, ctx.mail, ctx.sync
		local linux = ctx.linux
		local outgoing = ctx.outgoing
		local reading = (state.pane == "mail" or outgoing) and state.zen_reading == true
		local scope = mail.scope_count or { unread = 0 }
		local unread_n = scope.unread or 0
		local unread_label = if unread_n > 0 then tostring(unread_n) .. " unread" else "Nothing unread"
		local syncing = if sync.syncing ~= nil then sync.syncing else mail.syncing == true

		-- Minimal Top Band (Tier 0 canvas).
		local top_band
		if ctx.showing_calendar then
			local cal = ctx.cal
			local cal_rev = if cal then (cal.revision or "") else ""
			local pending_mode = if state.calendar_pending and state.calendar_pending.revision == cal_rev then state.calendar_pending.mode else nil
			local active_cal_mode = pending_mode or (if cal then cal.mode else "month")
			top_band = ui.row { height = 46, shrink = false, align = "center", drag = true, class = "zen-band",
				if not linux then ui.row { width = 76, shrink = false } else nil,
				quiet_btn("arrow-left", "Mail", "Back to Mail", "mail"),
				quiet_btn("panel-left", "Sources", "Calendar sources", "calendar-sources", nil, state.calendar_sources),
				ui.spacer {},
				layout_segmented {
					layout = "zen",
					selected = active_cal_mode,
					options = {
						{ id = "day", label = "Day", msg = { calendar_mode = "day", revision = cal_rev } },
						{ id = "week", label = "Week", msg = { calendar_mode = "week", revision = cal_rev } },
						{ id = "month", label = "Month", msg = { calendar_mode = "month", revision = cal_rev } },
						{ id = "year", label = "Year", msg = { calendar_mode = "year", revision = cal_rev } },
					},
				},
				ui.spacer {},
				quiet_btn("bot", nil, "Assistant · ⌘J", "toggle-agent", nil, state.agent_open),
			}
		else
			top_band = ui.row { height = 46, shrink = false, align = "center", drag = true, class = "zen-band",
				ui.row { grow = true, shrink = true, align = "center", style = { gap = 8 },
					if not linux then ui.row { width = 76, shrink = false } else nil,
					quiet_btn("text-align-start", unread_label, "Folders & Accounts · ⌥⌘S", "zen-folders", nil, state.zen_folders == true),
					if state.pane ~= "mail" then ui.text { "· " .. ctx.title, style = { font_size = 12.5, color = "muted-foreground" } } else nil,
					if mail.demo then ui.text { "Demo", size = "small", tone = "muted" } else nil,
				},
				build_splits(state, mail, ctx.nav_mail),
				ui.row { grow = true, shrink = true, justify = "end", align = "center", style = { gap = 4 },
					quiet_btn("columns-2", nil, "Toggle Correspondence drawer", "zen-correspondence", nil, state.zen_correspondence == true),
					quiet_btn("bot", nil, "Assistant · ⌘J", "toggle-agent", nil, state.agent_open),
					ui.row { height = 30, shrink = false, hug = true, align = "center", class = "zen-key-btn", cursor = "pointer", tooltip = "New Message · ⌘N", msg = "compose",
						ui.icon { name = "square-pen", style = { font_size = 13 } },
						ui.text { "Compose", style = { font_size = 12.5, weight = "medium" } },
					},
					ui.mount "feedback",
				},
			}
		end

		-- Main Tier 1 Tray content.
		local m = ctx.list_model
		local tray_body
		if state.pane ~= "mail" and not outgoing then
			tray_body = ui.column { grow = true, gap = "none",
				if not ctx.showing_calendar then
					ui.row { height = 40, shrink = false, align = "center", class = "zen-reader-bar",
						quiet_btn("arrow-left", "Back to Inbox", "Return to mail", "mail"),
						ui.text { ctx.title, style = { font_size = 13, weight = "semibold" } },
					}
				else nil,
				ctx.reader,
			}
		elseif reading then
			tray_body = zen_reader_view(ctx)
		else
			local has_pages = m.has_pages
			tray_body = ui.column { grow = true, gap = "none", style = { padding = { 8, 0, 0, 0 } },
				(not outgoing and ctx.first_sync) or zen_rows(m.items, m.anchor, m.key, outgoing, m.list_scroll_to, not outgoing and m.date_asc, m.opt_mut),
				if has_pages then
					ui.row { height = 34, shrink = false, align = "center", class = "zen-list-footer",
						ui.text { tostring(m.shown) .. " shown", size = "small", tone = "muted" },
						ui.spacer {},
						layout_button { layout = "zen", compact = true, variant = "ghost", label = "First", msg = { action = if outgoing then "outbox_first" else "first" }, to = "provider:mail" },
						layout_button { layout = "zen", compact = true, variant = "ghost", label = "Previous", disabled = not (if outgoing then mail.outbox_previous else mail.previous), msg = { action = if outgoing then "outbox_previous" else "previous" }, to = "provider:mail" },
						layout_button { layout = "zen", compact = true, variant = "ghost", label = "Next", disabled = not (if outgoing then mail.outbox_more else mail.more), msg = { action = if outgoing then "outbox_more" else "next" }, to = "provider:mail" },
					}
				else nil,
			}
		end

		-- Tier 2 Floating Command Dock (shown over list tray when not reading or overlaid).
		local show_dock = (state.pane == "mail" or outgoing) and not reading and not state.zen_folders and not state.zen_palette
		local floating_dock = if show_dock then
			ui.row {
				float = { at = "bottom", inset = 16 },
				justify = "center",
				ui.row { shrink = false, align = "center", class = "zen-dock",
					ui.row { width = 280, height = 32, shrink = false, align = "center", class = "zen-dock-ask", cursor = "pointer",
						tooltip = "Search mail or run a command · ⌘K",
						msg = "zen-palette",
						ui.icon { name = "search", style = { font_size = 13, color = "muted-foreground" } },
						ui.column { grow = true, ui.text { if state.query ~= "" then state.query else "Search or run a command", truncate = true, style = { font_size = 12.5 } } },
						kcap("⌘K"),
					},
					ui.column { width = 1, height = 18, shrink = false, class = "zen-dock-sep" },
					quiet_btn("bot", "Assistant", "Toggle Assistant · ⌘J", "toggle-agent", nil, state.agent_open),
					if syncing then
						quiet_btn("refresh-cw", "Syncing", "Click to stop sync", "stop-sync")
					else
						quiet_btn("refresh-cw", nil, "Sync · ⌘R", { action = "sync" }, "provider:mail", false, mail.demo == true),
				},
			}
		else nil

		local primary_tray = ui.column { grow = true, gap = "none", class = "zen-tray",
			ctx.alerts,
			tray_body,
			floating_dock,
		}

		local workspace_row = ui.row { grow = true, class = "zen-tray-wrap",
			primary_tray,
			if state.zen_correspondence == true and not outgoing and state.pane == "mail" then zen_correspondence_drawer(ctx) else nil,
		}

		local waiting = mail.agent and mail.agent.approvals and #mail.agent.approvals > 0
		if state.agent_open or waiting then
			workspace_row = ui.hsplit { id = "zen-agent-split-v1", divider = false,
				ui.pane { min = 480, workspace_row },
				ui.pane { size = 380, min = 300, max = 640, fixed = true, ui.mount "mail-agent" },
			}
		end

		return ui.column { grow = true, gap = "none", class = "zen-window",
			top_band,
			workspace_row,
			zen_folders_overlay(ctx),
			zen_palette_overlay(ctx),
		}
	end,
}
