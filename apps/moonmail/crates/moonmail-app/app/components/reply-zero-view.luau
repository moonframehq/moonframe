-- Reply Zero views: full To Reply / Awaiting Reply triage table ("list")
-- and compact reader status banner ("banner").

local layout_button = use "layout-button"

local function resolve_layout(props)
	return props.layout or ((props.mail or {}).preferences or {}).layout or "mail"
end

local function heading(title, subtitle, ...)
	return ui.row { class = "drafts-heading", height = 48, shrink = false, align = "center", gap = "small",
		ui.text { title, class = "title" },
		if subtitle then ui.text { subtitle, tone = "muted", size = "small" } else nil,
		ui.row { grow = true },
		...,
	}
end

local function cell(text, width, heading_cell, tone, last)
	return ui.column { width = width, height = if heading_cell then 25 else nil, gap = "none", grow = width == nil, shrink = width == nil,
		justify = "center",
		class = if heading_cell then (if last then "mail-table-heading-cell mail-table-heading-last" else "mail-table-heading-cell") else "mail-table-cell",
		ui.text { text, truncate = true, tone = tone, weight = if heading_cell then "semibold" else "normal" },
	}
end

local function days_label(days, overdue)
	if days == 0 then
		return "Today"
	end
	local unit = if days == 1 then "1d" else (tostring(days) .. "d")
	if overdue then
		return unit .. " overdue"
	end
	return unit
end

local function age_pill(days, overdue)
	local label = days_label(days, overdue)
	if overdue then
		return ui.row { height = 20, shrink = false, hug = true, align = "center", justify = "center", padding = "small",
			style = { background = "#ef444424", radius = 999 },
			ui.text { label, size = "small", weight = "semibold", style = { color = "danger" } },
		}
	end
	return ui.row { height = 20, shrink = false, hug = true, align = "center", justify = "center", padding = "small",
		style = { background = "muted", radius = 999 },
		ui.text { label, size = "small", tone = "muted" },
	}
end

local function threshold_stepper(layout, label, field, value, settings)
	local down = math.max(1, value - 1)
	local up = math.min(365, value + 1)
	local function payload(next_value)
		return {
			action = "reply_zero_settings",
			enabled = settings.enabled ~= false,
			to_reply_days = if field == "to_reply_days" then next_value else (settings.to_reply_days or 3),
			awaiting_days = if field == "awaiting_days" then next_value else (settings.awaiting_days or 3),
			include_cc = settings.include_cc == true,
		}
	end
	return ui.row { align = "center", gap = "small", shrink = false,
		ui.text { label .. ":", size = "small", tone = "muted" },
		layout_button { layout = layout, compact = true, icon = "minus", variant = "ghost", disabled = value <= 1, tooltip = "Decrease threshold", msg = payload(down), to = "provider:mail" },
		ui.text { tostring(value) .. "d", size = "small", weight = "semibold" },
		layout_button { layout = layout, compact = true, icon = "plus", variant = "ghost", disabled = value >= 365, tooltip = "Increase threshold", msg = payload(up), to = "provider:mail" },
	}
end

local function banner_view(props)
	local rz = (props.mail or {}).reply_zero or {}
	local item = props.banner or rz.banner
	if not item then
		return ui.row { height = 0, shrink = false }
	end
	local layout = resolve_layout(props)
	local is_to_reply = item.state == "to_reply"
	local state_label = if is_to_reply then "To Reply" else "Awaiting Reply"
	local days = item.business_days or 0
	local day_words = if days == 0 then "today"
		elseif days == 1 then "1 business day"
		else (tostring(days) .. " business days")
	local icon_name = if item.overdue then "clock-alert" elseif is_to_reply then "reply" else "hourglass"
	local icon_tone = if item.overdue then "danger" elseif is_to_reply then "accent" else "muted"
	local follow_label = if is_to_reply then "Reply" else "Follow Up"
	return ui.row { class = "reader-notice", height = 34, shrink = false, align = "center", gap = "small",
		ui.icon { name = icon_name, size = "small", tone = icon_tone },
		ui.text { state_label .. " · " .. day_words, size = "small", weight = "semibold", tone = if item.overdue then "danger" else nil },
		if item.overdue then age_pill(days, true) else nil,
		if item.counterparty and item.counterparty ~= "" then ui.text { item.counterparty, size = "small", tone = "muted", truncate = true } else nil,
		if item.reason and item.reason ~= "" then ui.text { "· " .. item.reason, size = "small", tone = "muted", truncate = true } else nil,
		ui.spacer {},
		layout_button {
			layout = layout, compact = true, icon = "check", label = "Mark Done", variant = "ghost",
			tooltip = "Dismiss until a newer message arrives in this thread",
			msg = { action = "reply_zero_done", account = item.account, thread_ref = item.thread_ref },
			to = "provider:mail",
		},
		layout_button {
			layout = layout, compact = true, icon = "reply", label = follow_label, variant = if item.overdue then "primary" else "default",
			tooltip = "Draft a follow-up reply",
			msg = { action = "reply" },
			to = "provider:mail",
		},
	}
end

local function list_view(props)
	local mail = props.mail or {}
	local rz = mail.reply_zero or {}
	local layout = resolve_layout(props)
	local row_height = math.max(props.row_height or 30, 30)
	local tab = rz.tab or "to_reply"
	local counts = rz.counts or {}
	local items = rz.items or {}
	local settings = rz.settings or { enabled = true, to_reply_days = 3, awaiting_days = 3, include_cc = false }
	local to_count = counts.to_reply or 0
	local to_overdue = counts.to_reply_overdue or 0
	local awaiting_count = counts.awaiting_reply or 0
	local awaiting_overdue = counts.awaiting_overdue or 0
	local subtitle = tostring(to_count) .. " to reply · " .. tostring(awaiting_count) .. " awaiting"
	local cc_toggle_msg = {
		action = "reply_zero_settings",
		enabled = settings.enabled ~= false,
		to_reply_days = settings.to_reply_days or 3,
		awaiting_days = settings.awaiting_days or 3,
		include_cc = not (settings.include_cc == true),
	}

	return ui.column { grow = true, gap = "none",
		heading("Reply Zero", subtitle,
			layout_button {
				layout = layout, label = "To Reply", icon = "reply",
				variant = if tab == "to_reply" then "primary" else "ghost",
				chip = if to_count > 0 then tostring(to_count) else nil,
				chip_danger = tab ~= "to_reply" and to_overdue > 0,
				msg = { action = "reply_zero_tab", tab = "to_reply" }, to = "provider:mail",
			},
			layout_button {
				layout = layout, label = "Awaiting Reply", icon = "hourglass",
				variant = if tab == "awaiting_reply" then "primary" else "ghost",
				chip = if awaiting_count > 0 then tostring(awaiting_count) else nil,
				chip_danger = tab ~= "awaiting_reply" and awaiting_overdue > 0,
				msg = { action = "reply_zero_tab", tab = "awaiting_reply" }, to = "provider:mail",
			},
			layout_button {
				layout = layout, label = "Refresh", icon = "refresh-cw",
				msg = { action = "reply_zero_refresh", tab = tab }, to = "provider:mail",
			}),
		ui.row { class = "reader-notice", height = 34, shrink = false, align = "center", gap = "normal",
			ui.text { "Overdue thresholds (business days):", size = "small", weight = "semibold" },
			threshold_stepper(layout, "To Reply", "to_reply_days", settings.to_reply_days or 3, settings),
			threshold_stepper(layout, "Awaiting", "awaiting_days", settings.awaiting_days or 3, settings),
			layout_button {
				layout = layout, compact = true,
				label = if settings.include_cc then "CC Included" else "To Only",
				variant = if settings.include_cc then "accent" else "ghost",
				on = settings.include_cc == true,
				tooltip = "Include messages where your address is in CC",
				msg = cc_toggle_msg, to = "provider:mail",
			},
			ui.spacer {},
			layout_button {
				layout = layout, compact = true, icon = "search", label = "Search Overdue", variant = "ghost",
				msg = { action = "search", value = "is:overdue", scope = "all" }, to = "provider:mail",
			},
		},
		ui.row { height = 25, shrink = false, gap = "none", class = "mail-table-heading",
			cell(if tab == "to_reply" then "From" else "Waiting On", 220, true),
			cell("Subject", nil, true),
			cell("Waiting", 120, true),
			cell("Actions", 210, true, nil, true),
		},
		if #items > 0 then ui.list { id = "reply-zero-list", count = #items, row_height = row_height, grow = true,
			row = function(i)
				local item = items[i]
				local person = if tab == "to_reply" and item.sender and item.sender ~= "" then item.sender else (item.counterparty or item.sender or "")
				local days = item.business_days or 0
				return ui.row {
					height = row_height, shrink = false, align = "center", gap = "none",
					class = if i % 2 == 0 then "mail-table-row mail-table-row-even" else "mail-table-row",
					tooltip = "Open thread in mail view",
					msg = { action = "select", id = item.message_id }, to = "provider:mail",
					cell(person, 220, false),
					cell(item.subject or "(No subject)", nil, false),
					ui.row { width = 120, shrink = false, align = "center", class = "mail-table-cell",
						age_pill(days, item.overdue == true),
					},
					ui.row { width = 210, shrink = false, align = "center", gap = "small", class = "mail-table-cell",
						layout_button {
							layout = layout, compact = true, icon = "check", label = "Done", variant = "ghost",
							tooltip = "Mark done until a newer message arrives",
							msg = { action = "reply_zero_done", account = item.account, thread_ref = item.thread_ref },
							to = "provider:mail",
						},
						layout_button {
							layout = layout, compact = true, icon = "reply", label = "Follow-up",
							variant = if item.overdue then "primary" else "default",
							tooltip = "Draft a follow-up reply",
							msg = { action = "reply_zero_follow_up", id = item.message_id },
							to = "provider:mail",
						},
					},
				}
			end,
		} else ui.column { grow = true, padding = "large", align = "center", justify = "center", gap = "small",
			ui.icon { name = "circle-check", size = "large", tone = "muted" },
			ui.text {
				if tab == "to_reply" then "All caught up: no messages waiting on your reply"
				else "No threads waiting on an external reply",
				tone = "muted",
			},
		},
		ui.row { class = "mail-table-footer", height = 30, shrink = false, align = "center",
			ui.text { "Skips weekends, mailing lists, muted threads, and automated senders · search with is:to-reply, is:awaiting-reply, or is:overdue", size = "small", tone = "muted" },
		},
	}
end

local function build(props)
	if props.mode == "banner" then
		return banner_view(props)
	end
	return list_view(props)
end

return component {
	title = "Reply Zero",
	example = {
		mode = "list",
		mail = {
			reply_zero = {
				tab = "to_reply",
				counts = { to_reply = 2, to_reply_overdue = 1, awaiting_reply = 1, awaiting_overdue = 0 },
				settings = { enabled = true, to_reply_days = 3, awaiting_days = 3, include_cc = false },
				items = {
					{
						account = "me@example.org", thread_ref = "graph:1", message_id = 1,
						subject = "Q2 Roadmap Review", sender = "Alice Chen", counterparty = "alice@client.org",
						business_days = 4, overdue = true, state = "to_reply", source = "heuristic", reason = "Direct message in Inbox",
					},
				},
			},
		},
	},
	build = build,
}
