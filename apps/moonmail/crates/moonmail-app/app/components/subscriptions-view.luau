-- Bulk Unsubscriber with Read-Rate Scoring.
-- Shows newsletters & mailing lists grouped by sender/list, highlights
-- rarely-read senders, supports quick keep / auto-archive / unsubscribe
-- actions, and requires explicit host confirmation before one-click POSTs.

local layout_button = use "layout-button"
local layout_segmented = use "layout-segmented"

local METHOD_META = {
	one_click = { label = "1-Click", class = "ops-pill ops-pill-accent" },
	web = { label = "Web", class = "ops-pill ops-pill-warn" },
	mailto = { label = "Mailto", class = "ops-pill ops-pill-muted" },
	none = { label = "List", class = "ops-pill ops-pill-muted" },
}

local STATUS_META = {
	approved = { label = "Kept", class = "ops-pill ops-pill-ok" },
	unsubscribed = { label = "Unsubscribed", class = "ops-pill ops-pill-accent" },
	auto_archived = { label = "Auto-archived", class = "ops-pill ops-pill-muted" },
}

local function resolve_layout(props)
	return props.layout or ((props.mail or {}).preferences or {}).layout or "mail"
end

local function heading_cell(text, width, last)
	return ui.column {
		width = width,
		height = 25,
		gap = "none",
		grow = width == nil,
		shrink = width == nil,
		justify = "center",
		class = if last then "mail-table-heading-cell mail-table-heading-last" else "mail-table-heading-cell",
		ui.text { text, truncate = true, weight = "semibold" },
	}
end

local function pill(label, cls)
	return ui.row {
		height = 20,
		shrink = false,
		hug = true,
		align = "center",
		justify = "center",
		class = cls,
		ui.text { label, size = "small", weight = "medium" },
	}
end

local function contains_key(list, key)
	for _, value in list or {} do
		if value == key then return true end
	end
	return false
end

local function confirmation_view(pending, layout, subs)
	local hosts = pending.hosts or {}
	local one_click = pending.one_click or {}
	local web = pending.web or {}
	local mailto = pending.mailto or {}
	local no_method = pending.no_method or {}
	local archive_existing = pending.archive_existing == true
	local existing_count = pending.existing_inbox_count or 0
	local demo = subs.demo == true

	local host_pills = {}
	for _, host in hosts do
		table.insert(host_pills, pill(host, "ops-pill ops-pill-warn"))
	end

	local one_click_rows = {}
	for _, target in one_click do
		table.insert(one_click_rows, ui.row {
			height = 26,
			shrink = false,
			align = "center",
			gap = "small",
			ui.icon { name = "send", size = "small", tone = "accent" },
			ui.text { target.display_name or target.sender_key, weight = "medium", truncate = true },
			ui.text { "→ " .. (target.host or ""), size = "small", tone = "muted", truncate = true },
		})
	end

	local manual_rows = {}
	for _, target in web do
		table.insert(manual_rows, ui.row {
			height = 28,
			shrink = false,
			align = "center",
			gap = "small",
			pill("Web", "ops-pill ops-pill-warn"),
			ui.column { grow = true, shrink = true, ui.text { target.display_name or target.sender_key, truncate = true } },
			layout_button {
				layout = layout,
				compact = true,
				label = "Open page",
				icon = "external-link",
				msg = { action = "subscriptions_open_web", sender_key = target.sender_key },
				to = "provider:mail",
			},
		})
	end
	for _, target in mailto do
		table.insert(manual_rows, ui.row {
			height = 28,
			shrink = false,
			align = "center",
			gap = "small",
			pill("Mailto", "ops-pill ops-pill-muted"),
			ui.column { grow = true, shrink = true, ui.text { target.display_name or target.sender_key, truncate = true } },
			layout_button {
				layout = layout,
				compact = true,
				label = "Open draft",
				icon = "mail",
				msg = { action = "subscriptions_open_mailto", sender_key = target.sender_key },
				to = "provider:mail",
			},
		})
	end
	for _, target in no_method do
		table.insert(manual_rows, ui.row {
			height = 28,
			shrink = false,
			align = "center",
			gap = "small",
			pill("List", "ops-pill ops-pill-muted"),
			ui.column { grow = true, shrink = true, ui.text { target.display_name or target.sender_key, truncate = true } },
			layout_button {
				layout = layout,
				compact = true,
				label = "Auto-archive",
				icon = "archive",
				msg = { action = "subscriptions_auto_archive", sender_keys = { target.sender_key }, archive_existing = archive_existing },
				to = "provider:mail",
			},
		})
	end

	return ui.column {
		class = "form",
		grow = true,
		scroll = true,
		ui.text { "Confirm One-Click Unsubscribe", class = "title" },
		if #one_click > 0 then
			ui.column {
				gap = "small",
				ui.text {
					"Moonmail will send an RFC 8058 POST (List-Unsubscribe=One-Click) without cookies, redirects, or credentials to "
						.. tostring(#one_click) .. (if #one_click == 1 then " sender" else " senders") .. " across these hosts:",
				},
				ui.row { wrap = true, gap = "small", table.unpack(host_pills) },
				ui.text { "Moonmail does not verify DKIM coverage of unsubscribe headers. Confirm the target hosts above look expected.", tone = "muted", size = "small" },
				ui.column { gap = "none", table.unpack(one_click_rows) },
			}
		else
			ui.text { "None of the selected senders support automated RFC 8058 one-click unsubscribe. Use the manual options below or Auto-archive instead.", tone = "muted" },
		if #manual_rows > 0 then
			ui.column {
				gap = "small",
				ui.text { "Manual or headerless senders (" .. tostring(#manual_rows) .. ")", weight = "semibold" },
				ui.column { gap = "small", table.unpack(manual_rows) },
			}
		else nil,
		if #one_click > 0 and existing_count > 0 then
			ui.row {
				height = 28,
				shrink = false,
				align = "center",
				gap = "small",
				cursor = "pointer",
				msg = { action = "subscriptions_confirm_toggle_archive" },
				to = "provider:mail",
				ui.icon {
					name = if archive_existing then "square-check" else "square",
					size = "small",
					tone = if archive_existing then "accent" else "muted",
				},
				ui.text { "Also archive " .. tostring(existing_count) .. (if existing_count == 1 then " existing Inbox message" else " existing Inbox messages") },
			}
		else nil,
		if demo and #one_click > 0 then
			ui.text { "The demo keeps the network offline; one-click POST requests are disabled.", tone = "muted", size = "small" }
		else nil,
		ui.row {
			gap = "small",
			layout_button {
				layout = layout,
				variant = "ghost",
				label = "Cancel",
				msg = { action = "subscriptions_cancel_unsubscribe" },
				to = "provider:mail",
			},
			if #one_click > 0 then
				layout_button {
					layout = layout,
					variant = "danger",
					icon = "send",
					label = "Confirm & Unsubscribe (" .. tostring(#one_click) .. ")",
					disabled = demo or subs.running == true,
					msg = { action = "subscriptions_confirm_unsubscribe", hosts = hosts },
					to = "provider:mail",
				}
			else nil,
		},
	}
end

local function row_actions(item, layout)
	if item.status ~= nil then
		local meta = STATUS_META[item.status] or { label = item.status, class = "ops-pill ops-pill-muted" }
		return ui.row {
			width = 250,
			shrink = false,
			align = "center",
			justify = "end",
			gap = "small",
			class = "mail-table-cell",
			pill(meta.label, meta.class),
			layout_button {
				layout = layout,
				compact = true,
				variant = "ghost",
				label = "Restore",
				msg = { action = "subscriptions_restore", sender_keys = { item.sender_key } },
				to = "provider:mail",
			},
		}
	end

	local unsub_msg = if item.method == "one_click" then
		{ action = "subscriptions_prepare_unsubscribe", sender_keys = { item.sender_key } }
	elseif item.method == "web" then
		{ action = "subscriptions_open_web", sender_key = item.sender_key }
	elseif item.method == "mailto" then
		{ action = "subscriptions_open_mailto", sender_key = item.sender_key }
	else nil

	return ui.row {
		width = 250,
		shrink = false,
		align = "center",
		justify = "end",
		gap = "small",
		class = "mail-table-cell",
		if unsub_msg then
			layout_button {
				layout = layout,
				compact = true,
				variant = if item.method == "one_click" then "danger" else "default",
				label = "Unsubscribe",
				msg = unsub_msg,
				to = "provider:mail",
			}
		else nil,
		layout_button {
			layout = layout,
			compact = true,
			variant = "default",
			label = "Auto-archive",
			tooltip = "Create a folder-entry rule to archive future mail",
			msg = { action = "subscriptions_auto_archive", sender_keys = { item.sender_key } },
			to = "provider:mail",
		},
		layout_button {
			layout = layout,
			compact = true,
			variant = "ghost",
			label = "Keep",
			tooltip = "Keep this sender and mark handled",
			msg = { action = "subscriptions_approve", sender_keys = { item.sender_key } },
			to = "provider:mail",
		},
	}
end

local function build(props)
	local mail = props.mail or {}
	local subs = mail.subscriptions or {}
	local layout = resolve_layout(props)
	local items = subs.items or {}
	local counts = subs.counts or {}
	local selected = subs.selected or {}
	local selected_count = subs.selected_count or #selected
	local filter = subs.filter or "unhandled"
	local sort = subs.sort or "volume"
	local rarely_count = counts.rarely_read or 0
	local row_height = math.max(props.row_height or 22, 34)

	if subs.pending_confirmation then
		return confirmation_view(subs.pending_confirmation, layout, subs)
	end

	local filter_options = {
		{ id = "unhandled", label = "Unhandled", count = counts.unhandled or 0, msg = { action = "subscriptions_filter", value = "unhandled" } },
		{ id = "rarely_read", label = "Rarely read", count = rarely_count, count_tone = if rarely_count > 0 then "warning" else "muted", msg = { action = "subscriptions_filter", value = "rarely_read" } },
		{ id = "all", label = "All", count = counts.all or 0, msg = { action = "subscriptions_filter", value = "all" } },
		{ id = "done", label = "Done", count = counts.done or 0, msg = { action = "subscriptions_filter", value = "done" } },
	}

	local sort_options = {
		{ id = "volume", label = "Volume", msg = { action = "subscriptions_sort", value = "volume" } },
		{ id = "lowest_read_rate", label = "Lowest read rate", msg = { action = "subscriptions_sort", value = "lowest_read_rate" } },
		{ id = "most_recent", label = "Recent", msg = { action = "subscriptions_sort", value = "most_recent" } },
	}

	local bar_class = if layout == "moonmail" then "ops-bar-moonmail" else "ops-bar"
	local outcomes = subs.outcomes or {}

	return ui.column {
		grow = true,
		gap = "none",
		-- Top filter, sort, and quick-select controls.
		ui.row {
			height = 42,
			shrink = false,
			align = "center",
			class = bar_class,
			layout_segmented {
				layout = layout,
				compact = true,
				selected = filter,
				options = filter_options,
				to = "provider:mail",
			},
			ui.row { grow = true },
			layout_segmented {
				layout = layout,
				compact = true,
				selected = sort,
				options = sort_options,
				to = "provider:mail",
			},
			layout_button {
				layout = layout,
				compact = true,
				variant = if rarely_count > 0 then "warn" else "default",
				icon = "square-check",
				label = "Select " .. tostring(rarely_count) .. " rarely read",
				disabled = rarely_count == 0,
				msg = { action = "subscriptions_select_rarely_read" },
				to = "provider:mail",
			},
			layout_button {
				layout = layout,
				compact = true,
				label = "Refresh",
				icon = "refresh-cw",
				msg = { action = "subscriptions_refresh" },
				to = "provider:mail",
			},
		},
		-- Bulk action bar when rows are checked.
		if selected_count > 0 then
			ui.row {
				height = 38,
				shrink = false,
				align = "center",
				class = "ops-bulk-bar",
				ui.text { tostring(selected_count) .. " selected", weight = "semibold" },
				ui.row { grow = true },
				layout_button {
					layout = layout,
					compact = true,
					variant = "danger",
					icon = "send",
					label = "Unsubscribe",
					msg = { action = "subscriptions_prepare_unsubscribe" },
					to = "provider:mail",
				},
				layout_button {
					layout = layout,
					compact = true,
					variant = "default",
					icon = "archive",
					label = "Auto-archive",
					msg = { action = "subscriptions_auto_archive", archive_existing = true },
					to = "provider:mail",
				},
				layout_button {
					layout = layout,
					compact = true,
					variant = "default",
					icon = "check",
					label = "Keep",
					msg = { action = "subscriptions_approve" },
					to = "provider:mail",
				},
				layout_button {
					layout = layout,
					compact = true,
					variant = "ghost",
					label = "Clear",
					msg = { action = "subscriptions_clear_selection" },
					to = "provider:mail",
				},
			}
		else nil,
		-- Error or running / status notice.
		if subs.error and subs.error ~= "" then
			ui.row {
				class = "ops-notice ops-notice-danger",
				shrink = false,
				align = "center",
				gap = "small",
				ui.icon { name = "octagon-alert", size = "small" },
				ui.text { subs.error, size = "small", truncate = true },
			}
		elseif subs.running == true then
			ui.row {
				class = "ops-notice ops-notice-accent",
				shrink = false,
				align = "center",
				gap = "small",
				ui.icon { name = "loader", size = "small" },
				ui.text { subs.status or "Sending unsubscribe requests…", size = "small" },
			}
		elseif subs.status and subs.status ~= "" then
			ui.row {
				class = "ops-notice ops-notice-muted",
				shrink = false,
				align = "center",
				gap = "small",
				ui.text { subs.status, size = "small", truncate = true },
				if #outcomes > 0 then
					ui.text { " · " .. tostring(#outcomes) .. " completed", size = "small", tone = "muted" }
				else nil,
			}
		else nil,
		-- Table heading.
		ui.row {
			height = 25,
			shrink = false,
			gap = "none",
			class = "mail-table-heading",
			heading_cell("", 32, false),
			heading_cell("Sender / List", nil, false),
			heading_cell("Method", 88, false),
			heading_cell("Messages", 82, false),
			heading_cell("Read rate", 112, false),
			heading_cell("Actions", 250, true),
		},
		-- Virtualized sender list.
		if #items > 0 then
			ui.list {
				id = "subscriptions-list-" .. filter .. "-" .. sort,
				count = #items,
				row_height = row_height,
				grow = true,
				row = function(i)
					local item = items[i]
					local checked = contains_key(selected, item.sender_key)
					local method_meta = METHOD_META[item.method] or METHOD_META.none
					local rate_text = tostring(item.read_rate_pct or 0) .. "% · "
						.. tostring(item.read_count or 0) .. "/" .. tostring(item.total or 0)
					local search_query = if item.sender_kind == "list" then
						'list:"' .. item.sender_key .. '"'
					else
						"from:" .. item.sender_key
					local row_cls = if i % 2 == 0 then "mail-table-row mail-table-row-even" else "mail-table-row"
					return ui.row {
						height = row_height,
						shrink = false,
						align = "center",
						gap = "none",
						class = row_cls,
						selected = checked,
						-- Checkbox
						ui.row {
							width = 32,
							height = row_height,
							shrink = false,
							align = "center",
							justify = "center",
							cursor = "pointer",
							msg = { action = "subscriptions_toggle_select", sender_key = item.sender_key },
							to = "provider:mail",
							ui.icon {
								name = if checked then "square-check" else "square",
								size = "small",
								tone = if checked then "accent" else "muted",
							},
						},
						-- Sender / List name (clicking searches mail from this sender/list)
						ui.column {
							grow = true,
							shrink = true,
							gap = "none",
							justify = "center",
							class = "mail-table-cell",
							cursor = "pointer",
							tooltip = "Show mail from " .. (item.display_name or item.sender_key),
							msg = { action = "search", value = search_query, scope = "all" },
							ui.text { item.display_name or item.sender_key, truncate = true, weight = "medium" },
							if item.display_name ~= item.sender_key then
								ui.text { item.sender_key, size = "small", tone = "muted", truncate = true }
							else nil,
						},
						-- Method badge
						ui.row {
							width = 88,
							shrink = false,
							align = "center",
							class = "mail-table-cell",
							pill(method_meta.label, method_meta.class),
						},
						-- Messages count
						ui.column {
							width = 82,
							shrink = false,
							gap = "none",
							justify = "center",
							class = "mail-table-cell",
							ui.text { tostring(item.total or 0), truncate = true },
						},
						-- Read rate
						ui.column {
							width = 112,
							shrink = false,
							gap = "none",
							justify = "center",
							class = "mail-table-cell",
							ui.text {
								rate_text,
								truncate = true,
								style = if item.rarely_read then { color = "safety-warn", weight = "semibold" } else nil,
								tone = if item.rarely_read then nil else "muted",
							},
						},
						-- Quick actions
						row_actions(item, layout),
					}
				end,
			}
		else
			ui.column {
				grow = true,
				padding = "large",
				align = "center",
				justify = "center",
				gap = "small",
				ui.text {
					if filter == "rarely_read" then "No rarely-read senders (3+ messages with ≤15% read rate)"
					elseif filter == "done" then "No handled senders yet"
					else "No subscription senders found yet: messages with List-Id or List-Unsubscribe appear here",
					tone = "muted",
				},
			},
		-- Footer
		ui.row {
			class = "mail-table-footer",
			height = 30,
			shrink = false,
			align = "center",
			ui.text {
				if (subs.backfill_remaining or 0) > 0 then
					"Indexing older messages (" .. tostring(subs.backfill_remaining) .. " remaining) · Junk & Trash excluded · one-click POSTs always confirm target hosts first"
				else
					"Read rates exclude Junk & Trash · rarely read = 3+ messages and ≤15% read · one-click POSTs always confirm target hosts first",
				size = "small",
				tone = "muted",
				truncate = true,
			},
		},
	}
end

return component {
	title = "Bulk Unsubscriber",
	example = { mail = { subscriptions = { items = {}, counts = { unhandled = 0, rarely_read = 0, all = 0, done = 0 } } } },
	build = build,
}
