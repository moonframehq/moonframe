-- Classic multi-pane window shells: MailMate, Moonmail, and Mail.app.
-- Consumes the normalized workspace context assembled by `mail-workspace`.

local activity_bar = use "activity-bar"
local keymap = use "keymap"
local layout_segmented = use "layout-segmented"
local list_layout_switch = use "list-layout-switch"
local mail_toolbar = use "mail-toolbar"
local function ktip(mail, label, id) return keymap { tip = label, action = id, mail = mail } end

local function flat_tool(icon, tip, msg, to, disabled, on, color)
	return ui.row { width = 30, height = 28, shrink = false, align = "center", justify = "center", class = "mail-tool-flat",
		state = if disabled then "disabled" elseif on then "on" else nil,
		tooltip = tip, msg = if disabled then nil else msg, to = if disabled then nil else to,
		ui.icon { name = icon, style = { font_size = 15, color = if on then "accent" else color } },
	}
end

local function circle_btn(icon, tip, msg, to, disabled, on)
	return ui.row { width = 32, height = 32, shrink = false, align = "center", justify = "center", class = "mail-circle-btn",
		state = if disabled then "disabled" elseif on then "on" else nil,
		tooltip = tip, msg = if disabled then nil else msg, to = if disabled then nil else to,
		ui.icon { name = icon, style = { font_size = 15, color = if on then "accent" else nil } },
	}
end

local function sq_btn(icon, tip, msg, to, disabled, on, color)
	return ui.row { width = 28, height = 26, shrink = false, align = "center", justify = "center", class = "mail-sq-btn",
		state = if disabled then "disabled" elseif on then "on" else nil,
		tooltip = tip, msg = if disabled then nil else msg, to = if disabled then nil else to,
		ui.icon { name = icon, style = { font_size = 14, color = if on then "accent" else color } },
	}
end

local function rail_btn(icon, tip, selected, msg)
	return ui.row { width = 32, height = 32, shrink = false, align = "center", justify = "center", class = "rail-btn",
		selected = selected, tooltip = tip, msg = msg,
		ui.icon { name = icon, style = { font_size = 16 } },
	}
end

local function mail_activity_bar(pane, mail, total_unread, dry_run_visible)
	local active = if pane == "calendars" or pane == "people" or pane == "operations" or pane == "dry-run" or pane == "settings" then pane else "mail"
	local items = {
		{ id = "mail", icon = "mails", tooltip = "Mail", count = total_unread, msg = "mail" },
		{ id = "calendars", icon = "calendar", tooltip = "Calendars", msg = "calendars" },
		{ id = "people", icon = "users", tooltip = "Contacts", msg = "people" },
		{ id = "operations", icon = "list-checks", tooltip = "Mail operations", count = mail.unresolved_operations or 0, msg = "operations" },
	}
	if dry_run_visible then
		table.insert(items, { id = "dry-run", icon = "bug", tooltip = "Dry run · what read-only accounts held back", count = #(mail.dry_runs or {}), msg = "dry-run" })
	end
	return activity_bar {
		selected = active,
		items = items,
		bottom = {
			{ id = "settings", icon = "settings", tooltip = "Settings", msg = "settings" },
		},
	}
end

local function search_field(class_name, width, height, placeholder, state)
	return ui.row { width = width, height = height, shrink = false, align = "center", class = class_name,
		ui.icon { name = "search", style = { font_size = 13, color = "muted-foreground" } },
		ui.input { id = "search", class = "mail-search-input", grow = true, value = state.query, placeholder = placeholder, change = "query", submit = { action = "search" }, focus = state.focus },
	}
end

local function build_mail_body(ctx)
	local state, mail, sync, layout = ctx.state, ctx.mail, ctx.sync, ctx.layout
	local outgoing = ctx.outgoing
	if state.pane ~= "mail" and not outgoing then
		return ctx.reader
	end
	local list = ctx.list
	local m = ctx.list_model
	local list_footer = ctx.list_footer
	local correspondence_pane = ctx.correspondence_pane
	local effective_position = ctx.effective_position
	local mail_body
	if effective_position == "left" then
		local mail_app_list_pane = ui.column { grow = true, gap = "none",
			keys = { up = { action = "move", value = "up" }, down = { action = "move", value = "down" } }, to = "provider:mail",
			list.left_list_header(state, mail, outgoing),
			(not outgoing and ctx.first_sync) or list.mail_app_rows(m.items, m.anchor, m.main_multi, m.key, m.threaded, outgoing, m.list_font_size, m.list_scroll_to, not outgoing and m.date_asc, m.opt_mut),
			list_footer,
		}
		mail_body = ui.hsplit { id = "mail-app-columns-v1", divider = false,
			ui.pane { size = 390, min = 280, max = 640, fixed = true, class = "mail-pane-right",
				if outgoing then mail_app_list_pane else ui.vsplit { id = "mail-app-list-and-correspondence", divider = false,
					ui.pane { size = 500, min = 200, fixed = true, class = "mail-pane-bottom", mail_app_list_pane },
					ui.pane { min = 180, correspondence_pane },
				},
			},
			ui.pane { min = 360, ctx.reader },
		}
	else
		local message_list_pane = ui.column { grow = true, gap = "none",
			keys = { up = { action = "move", value = "up" }, down = { action = "move", value = "down" } }, to = "provider:mail",
			m.list_header,
			(not outgoing and ctx.first_sync) or list.rows(m.items, m.anchor, m.main_multi, false, m.key, m.threaded, m.list_columns, outgoing, m.list_font_size, m.list_scroll_to, not outgoing and m.date_asc, false, m.opt_mut),
			list_footer,
		}
		mail_body = ui.vsplit { id = "message-table-and-preview", divider = false,
			ui.pane { size = 380, min = 160, fixed = true, class = "mail-pane-bottom", message_list_pane },
			ui.pane { min = 220,
				if outgoing then ctx.reader else ui.hsplit { id = "correspondence-and-reader", divider = false,
					ui.pane { size = 390, min = 260, max = 650, fixed = true, class = "mail-pane-right", correspondence_pane },
					ui.pane { min = 320, ctx.reader },
				},
			},
		}
	end
	return mail_body
end

return component {
	example = {},
	title = "Classic mail layouts",
	build = function(ctx)
		if not ctx or not ctx.mail then return ui.column {} end
		local state, mail, sync, layout = ctx.state, ctx.mail, ctx.sync, ctx.layout
		local cal = ctx.cal
		local linux = ctx.linux
		local showing_calendar = ctx.showing_calendar
		local outgoing = ctx.outgoing

		local mail_body = build_mail_body(ctx)
		local waiting = mail.agent and mail.agent.approvals and #mail.agent.approvals > 0
		if state.agent_open or waiting then
			mail_body = ui.hsplit { id = "mail-agent-split-v1", divider = false,
				ui.pane { min = 480, class = "mail-pane-right", mail_body },
				ui.pane { size = 380, min = 300, max = 640, fixed = true, ui.mount "mail-agent" },
			}
		end

		local cal_rev = if cal then (cal.revision or "") else ""
		local pending_mode = if state.calendar_pending and state.calendar_pending.revision == cal_rev then state.calendar_pending.mode else nil
		local active_cal_mode = pending_mode or (if cal then cal.mode else "month")
		local function cal_tool_btn(icon, tip, msg, on)
			if layout == "mailmate" then
				return flat_tool(icon, tip, msg, nil, false, on, "muted-foreground")
			elseif layout == "moonmail" then
				return sq_btn(icon, tip, msg, nil, false, on, "muted-foreground")
			end
			return circle_btn(icon, tip, msg, nil, false, on)
		end
		local cal_toolbar_class = if layout == "mailmate" then "toolbar-mailmate" elseif layout == "moonmail" then "toolbar-moonmail" else "toolbar-mail"
		local calendar_toolbar = if showing_calendar then
			ui.row { height = if layout == "mailmate" then 46 else 52, shrink = false, align = "center", drag = true, class = cal_toolbar_class,
				if not linux and (layout ~= "moonmail" or state.sidebar_hidden) then ui.row { width = 76, shrink = false } else nil,
				if state.sidebar_hidden and layout ~= "mailmate" then cal_tool_btn("panel-left", ktip(mail, "Show sidebar", "view.toggle_sidebar"), "toggle-sidebar") else nil,
				cal_tool_btn("panel-left", "Calendar sources", "calendar-sources", state.calendar_sources),
				if cal and cal.selected and not cal.folder then cal_tool_btn("plus", "New invitation", { calendar_compose = cal.invitation_id, day = cal.anchor }) else nil,
				ui.spacer {},
				layout_segmented {
					layout = layout,
					selected = active_cal_mode,
					options = {
						{ id = "day", label = "Day", msg = { calendar_mode = "day", revision = cal_rev } },
						{ id = "week", label = "Week", msg = { calendar_mode = "week", revision = cal_rev } },
						{ id = "month", label = "Month", msg = { calendar_mode = "month", revision = cal_rev } },
						{ id = "year", label = "Year", msg = { calendar_mode = "year", revision = cal_rev } },
					},
				},
				ui.spacer {}, ui.text { "Local time", tone = "muted" }, cal_tool_btn("bot", ktip(mail, "Assistant", "view.toggle_agent"), "toggle-agent", state.agent_open),
			} else nil

		if showing_calendar and layout == "mail" then
			return ui.column { grow = true, gap = "none",
				calendar_toolbar,
				ui.row { grow = true, gap = "none",
					if not state.sidebar_hidden then mail_activity_bar(state.pane, mail, ctx.total_unread, ctx.dry_run_visible) else nil,
					ui.column { grow = true, gap = "none", ctx.alerts, mail_body },
				}, ctx.status_bar,
			}
		elseif layout == "mailmate" then
			return ui.column { grow = true, gap = "none",
				calendar_toolbar or ui.row { class = "toolbar-mailmate", height = 46, shrink = false, align = "center", drag = true,
					if not linux then ui.row { width = 76, shrink = false } else nil,
					flat_tool("panel-left", ktip(mail, "Toggle sidebar", "view.toggle_sidebar"), "toggle-sidebar", nil, false, not state.sidebar_hidden, "muted-foreground"),
					mail_toolbar { mail = mail, sync = sync, layout = "mailmate", selected = ctx.selected, no_action = ctx.no_action, no_bulk = ctx.no_bulk, outgoing = outgoing, sync_hovered = state.sync_hovered == true },
					ui.spacer {},
					ui.row { align = "center", shrink = false, style = { gap = 6 }, msg = if outgoing then "outbox" else "mail",
						ui.text { ctx.title, style = { font_size = 13, weight = "semibold" } },
						ui.text { "· " .. ctx.count_summary, style = { font_size = 12, color = "muted-foreground" } },
						if mail.demo then ui.text { "Demo", class = "muted" } else nil,
					},
					ui.spacer {},
					list_layout_switch { layout = "mailmate", position = ctx.effective_position, mail = mail },
					search_field("mail-search-box", 210, 28, "Search messages", state),
					flat_tool("bot", ktip(mail, "Assistant", "view.toggle_agent"), "toggle-agent", nil, false, state.agent_open, "muted-foreground"),
					ui.mount "feedback",
				},
				ctx.alerts,
				ui.row { grow = true, gap = "none",
					ui.column { width = 44, shrink = false, align = "center", class = "rail-compact",
						rail_btn("mails", "Mail", state.pane ~= "calendars" and state.pane ~= "people" and state.pane ~= "operations" and state.pane ~= "dry-run" and state.pane ~= "settings", "mail"),
						rail_btn("calendar", "Calendars", state.pane == "calendars", "calendars"),
						rail_btn("users", "Contacts", state.pane == "people", "people"),
						rail_btn("list-checks", "Mail operations", state.pane == "operations", "operations"),
						if ctx.dry_run_visible then rail_btn("bug", "Dry run", state.pane == "dry-run", "dry-run") else nil,
						ui.spacer {},
						rail_btn("settings", ktip(mail, "Settings", "app.settings"), state.pane == "settings", "settings"),
					},
					if showing_calendar then mail_body else ui.hsplit { id = "mailmate-layout-v1", divider = false,
						ui.pane { size = 220, min = 170, max = 340, fixed = true, visible = not state.sidebar_hidden, class = "sidebar mail-pane-right",
							ui.column { grow = true, scroll = true, style = { gap = 1 }, table.unpack(ctx.sidebar) },
						},
						ui.pane { min = 600, mail_body },
					},
				},
				ctx.status_bar,
			}
		elseif layout == "moonmail" then
			return ui.column { grow = true, gap = "none",
				ui.hsplit { id = "moonmail-layout-v1", divider = false,
					ui.pane { size = 232, min = 190, max = 340, fixed = true, visible = not state.sidebar_hidden, class = "sidebar-moonmail mail-pane-right",
						ui.column { grow = true, gap = "none",
							ui.row { height = 48, shrink = false, align = "center", drag = true, style = { padding = { 0, 2, 0, if linux then 2 else 74 } },
								ui.spacer {},
								sq_btn("panel-left", ktip(mail, "Toggle sidebar", "view.toggle_sidebar"), "toggle-sidebar", nil, false, false, "muted-foreground"),
							},
							ui.column { grow = true, scroll = true, style = { gap = 1 }, table.unpack(ctx.sidebar) },
							ui.row { height = 34, shrink = false, align = "center", class = "sidebar-footer", msg = "settings", tooltip = ktip(mail, "Settings", "app.settings"),
								ui.icon { name = "settings", style = { font_size = 15, color = "muted-foreground" } },
								ui.text { "Settings", style = { font_size = 13, color = "muted-foreground" } },
							},
						},
					},
					ui.pane { min = 600,
						ui.column { grow = true, gap = "none",
							calendar_toolbar or ui.row { class = "toolbar-moonmail", height = 52, shrink = false, align = "center", drag = true,
								if state.sidebar_hidden and not linux then ui.row { width = 72, shrink = false } else nil,
								if state.sidebar_hidden then sq_btn("panel-left", ktip(mail, "Show sidebar", "view.toggle_sidebar"), "toggle-sidebar", nil, false, false, "muted-foreground") else nil,
								ui.row { shrink = false, align = "center", msg = if outgoing then "outbox" else "mail", ui.text { ctx.title, style = { font_size = 15, weight = "bold" } } },
								ui.text { ctx.count_summary, class = "mailbox-pill-badge" },
								if mail.demo then ui.text { "Demo", class = "muted" } else nil,
								ui.spacer {},
								mail_toolbar { mail = mail, sync = sync, layout = "moonmail", selected = ctx.selected, no_action = ctx.no_action, no_bulk = ctx.no_bulk, outgoing = outgoing, sync_hovered = state.sync_hovered == true },
								list_layout_switch { layout = "moonmail", position = ctx.effective_position, mail = mail },
								search_field("mail-search-sq", 185, 30, "Search", state),
								sq_btn("bot", ktip(mail, "Assistant", "view.toggle_agent"), "toggle-agent", nil, false, state.agent_open, "muted-foreground"),
								ui.mount "feedback",
							},
							ctx.alerts,
							mail_body,
						},
					},
				},
				ctx.status_bar,
			}
		end

		-- Mail.app layout (Variant B with activity bar)
		return ui.column { grow = true, gap = "none",
			ui.hsplit { id = "mail-app-sidebar-v1", divider = false,
				ui.pane { size = 272, min = 220, max = 380, fixed = true, visible = not state.sidebar_hidden, class = "mail-pane-right",
					ui.column { grow = true, style = { background = "settings-sidebar" }, gap = "none",
						ui.row { height = 52, shrink = false, align = "center", drag = true, class = "sidebar-mail-head",
							if not linux then ui.row { width = 76, shrink = false } else nil,
							ui.spacer {},
							circle_btn("panel-left", ktip(mail, "Hide sidebar", "view.toggle_sidebar"), "toggle-sidebar"),
						},
						ui.row { grow = true, gap = "none",
							mail_activity_bar(state.pane, mail, ctx.total_unread, ctx.dry_run_visible),
							ui.column { grow = true, scroll = true, class = "sidebar-mail", table.unpack(ctx.sidebar) },
						},
					},
				},
				ui.pane { min = 600,
					ui.column { grow = true, gap = "none",
						ui.row { class = "toolbar-mail", height = 52, shrink = false, align = "center", drag = true,
							if state.sidebar_hidden and not linux then ui.row { width = 76, shrink = false } else nil,
							if state.sidebar_hidden then circle_btn("panel-left", ktip(mail, "Show sidebar", "view.toggle_sidebar"), "toggle-sidebar") else nil,
							ui.column { gap = "none", shrink = false, msg = if outgoing then "outbox" else "mail",
								ui.text { ctx.title, style = { font_size = 14, weight = "semibold" } },
								ui.text { ctx.count_summary .. (if mail.demo then " · Demo" else ""), style = { font_size = 11, color = "muted-foreground" } },
							},
							ui.spacer {},
							mail_toolbar { mail = mail, sync = sync, layout = "mail", selected = ctx.selected, no_action = ctx.no_action, no_bulk = ctx.no_bulk, outgoing = outgoing, sync_hovered = state.sync_hovered == true },
							list_layout_switch { layout = "mail", position = ctx.effective_position, mail = mail },
							search_field("mail-search-pill", 190, 32, "Search", state),
							circle_btn("bot", ktip(mail, "Assistant", "view.toggle_agent"), "toggle-agent", nil, false, state.agent_open),
							ui.mount "feedback",
						},
						ctx.alerts,
						mail_body,
					},
				},
			},
			ctx.status_bar,
		}
	end,
}
