local layout_button = use "layout-button"

local function rsvp_label(status)
	if status == "accepted" then return "Accepted"
	elseif status == "tentative" then return "Tentative"
	elseif status == "declined" then return "Declined"
	elseif status == "needs_action" then return "No reply"
	else return nil end
end

local function exchange_summary(attendee)
	if attendee.first_time_contact then
		return "First meeting"
	end
	local total = attendee.total_count or ((attendee.sent_count or 0) + (attendee.received_count or 0))
	local noun = if total == 1 then "email" else "emails"
	local last = attendee.last_contact_label or ""
	if last ~= "" then
		return tostring(total) .. " " .. noun .. " · last " .. last
	end
	return tostring(total) .. " " .. noun
end

local function message_row(msg)
	local dir = if msg.outbound then "→" else "←"
	local subject = if msg.subject and msg.subject ~= "" then msg.subject else "(No subject)"
	return ui.row {
		align = "center",
		gap = "small",
		cursor = "pointer",
		padding = "small",
		style = { radius = 6, background = "muted/25" },
		msg = { action = "select", id = msg.id },
		ui.text { dir, size = "small", tone = if msg.outbound then "muted" else "accent" },
		ui.column { grow = true, gap = "none",
			ui.row { align = "center", gap = "small",
				ui.text { subject, size = "small", weight = if msg.unread then "semibold" else "normal", truncate = true },
				ui.spacer {},
				if msg.date_label and msg.date_label ~= "" then ui.text { msg.date_label, size = "small", tone = "muted" } else nil,
			},
			if msg.snippet and msg.snippet ~= "" then ui.text { msg.snippet, size = "small", tone = "muted", truncate = true } else nil,
		},
	}
end

local function attendee_card(attendee)
	local display = if attendee.name and attendee.name ~= "" then attendee.name else attendee.email
	local scope_label = if attendee.is_external then "External" else "Internal"
	local rsvp = rsvp_label(attendee.rsvp_status)
	local meta = exchange_summary(attendee)
	local parts = {
		ui.row { align = "center", gap = "small",
			ui.text {
				scope_label,
				size = "small",
				weight = "semibold",
				tone = if attendee.is_external then "accent" else "muted",
			},
			ui.text { display, size = "small", weight = "semibold", truncate = true },
			if attendee.is_organizer then ui.text { "Organizer", size = "small", tone = "muted" } else nil,
			if rsvp then ui.text { "· " .. rsvp, size = "small", tone = "muted" } else nil,
			ui.spacer {},
			ui.text { meta, size = "small", tone = if attendee.first_time_contact then "warning" else "muted" },
		},
	}
	if attendee.name and attendee.name ~= "" and attendee.email and attendee.email ~= "" then
		table.insert(parts, ui.text { attendee.email, size = "small", tone = "muted", truncate = true })
	end
	for _, msg in attendee.recent_messages or {} do
		table.insert(parts, message_row(msg))
	end
	return ui.column {
		gap = "small",
		padding = "small",
		style = { radius = 8, border = true, border_color = "border", background = "background" },
		table.unpack(parts),
	}
end

local function occurrence_key(event_id, recurrence_id, event_start)
	if not event_id or event_id == "" then return "" end
	local suffix = if recurrence_id and recurrence_id ~= "" then recurrence_id else (event_start or "")
	if suffix == "" then return event_id end
	return event_id .. "::" .. suffix
end

local function build(props)
	local event = props.event
	if not event then
		return ui.row { height = 0, shrink = false }
	end
	local layout = props.layout or "mail"
	local state = props.brief_state or {}
	local brief = state.brief
	local event_occ = occurrence_key(event.id, event.recurrence_id, event.start)
	local brief_occ = if brief then (brief.occurrence_key or occurrence_key(brief.event_id, brief.recurrence_id, brief.event_start)) else ""
	local matches_event = brief ~= nil and brief_occ == event_occ
	local active_brief = if matches_event then brief else nil
	local loading = state.loading == true
	local err = state.error or ""
	local account = props.account or ""
	local calendar_id = props.calendar_id or ""

	local refresh_msg = {
		action = "meeting_brief_refresh",
		account = account,
		calendar_id = calendar_id,
		calendar_event = props.calendar_event,
		event_id = event.id,
		recurrence_id = event.recurrence_id or "",
		event_etag = event.etag or "",
		event_title = event.title or "",
		event_start = event.start or "",
		event_end = event["end"] or "",
		location = event.location or "",
		notes_preview = event.notes_preview or "",
		participants = event.participants or {},
		accepted_guests = event.accepted_guests or {},
	}
	local summarize_msg = {
		action = "meeting_brief_summarize",
		account = account,
		calendar_id = calendar_id,
		event_id = event.id,
		recurrence_id = event.recurrence_id or "",
	}

	local sections = {
		ui.row { align = "center", gap = "small",
			ui.icon { name = "file-text", size = "small", tone = "accent" },
			ui.text { "Meeting Brief", weight = "semibold" },
			if loading then ui.text { "Loading…", size = "small", tone = "muted" } else nil,
			ui.spacer {},
			layout_button {
				layout = layout, compact = true,
				label = "Summarize with Assistant", icon = "bot", variant = "ghost",
				disabled = loading or active_brief == nil,
				msg = summarize_msg,
			},
			layout_button {
				layout = layout, compact = true,
				label = "Refresh Brief", icon = "refresh-cw", variant = "ghost",
				disabled = loading,
				msg = refresh_msg,
			},
		},
	}

	local location = (active_brief and active_brief.location) or event.location or ""
	if location ~= "" then
		table.insert(sections, ui.row { align = "center", gap = "small",
			ui.icon { name = "map-pin", size = "small", tone = "muted" },
			ui.text { location, size = "small", tone = "muted", truncate = true },
		})
	end

	local notes = (active_brief and active_brief.notes_preview) or event.notes_preview or ""
	if notes ~= "" then
		table.insert(sections, ui.text { notes, size = "small", tone = "muted", wrap = true, lines = 3 })
	end

	if err ~= "" then
		table.insert(sections, ui.text { err, size = "small", tone = "danger", wrap = true })
	end

	if active_brief then
		if active_brief.ai_summary and active_brief.ai_summary ~= "" then
			table.insert(sections, ui.column {
				gap = "small",
				padding = "small",
				style = { radius = 8, border = true, border_color = "accent/40", background = "accent/10" },
				ui.row { align = "center", gap = "small",
					ui.icon { name = "bot", size = "small", tone = "accent" },
					ui.text { "AI Summary", size = "small", weight = "semibold" },
				},
				ui.markdown { text = active_brief.ai_summary },
			})
		end

		local open_loops = active_brief.open_loops or {}
		if #open_loops > 0 then
			local loop_rows = {
				ui.text { "Open loops", size = "small", weight = "semibold" },
			}
			for _, item in open_loops do
				table.insert(loop_rows, ui.row {
					align = "center",
					gap = "small",
					cursor = "pointer",
					padding = "small",
					style = { radius = 6, background = "warning/10" },
					msg = { action = "select", id = item.message_id },
					ui.text { item.state or "open", size = "small", weight = "semibold", tone = "warning" },
					ui.text { item.counterparty or "", size = "small", tone = "muted", truncate = true },
					ui.text { item.subject or "(No subject)", size = "small", truncate = true },
					ui.spacer {},
					if item.last_label and item.last_label ~= "" then ui.text { item.last_label, size = "small", tone = "muted" } else nil,
				})
			end
			table.insert(sections, ui.column { gap = "small", table.unpack(loop_rows) })
		end

		local attendees = active_brief.attendees or {}
		if #attendees > 0 then
			table.insert(sections, ui.text { "Attendees & correspondence", size = "small", weight = "semibold" })
			for _, attendee in attendees do
				table.insert(sections, attendee_card(attendee))
			end
		elseif not loading then
			table.insert(sections, ui.text { "No external or internal attendees listed on this event.", size = "small", tone = "muted" })
		end

		local related = active_brief.related_messages or {}
		if #related > 0 then
			local rel_rows = {
				ui.text { "Related emails", size = "small", weight = "semibold" },
			}
			for _, msg in related do
				table.insert(rel_rows, message_row(msg))
			end
			table.insert(sections, ui.column { gap = "small", table.unpack(rel_rows) })
		end
	elseif loading then
		table.insert(sections, ui.text { "Assembling local correspondence for this meeting…", size = "small", tone = "muted" })
	else
		table.insert(sections, ui.text { "Click Refresh Brief to reload local correspondence for this meeting.", size = "small", tone = "muted" })
	end

	return ui.column {
		gap = "small",
		padding = "small",
		style = { radius = 8, border = true, border_color = "border", background = "muted/15" },
		table.unpack(sections),
	}
end

return component {
	title = "Meeting Brief",
	example = {
		account = "me@acme.com",
		calendar_id = "primary",
		event = {
			id = "ev-1",
			etag = "\"v1\"",
			title = "Apollo Renewal Call",
			start = "2026-10-12 14:00 UTC",
			location = "Zoom",
			notes_preview = "Confirm Q4 renewal pricing and rollout dates.",
		},
		brief_state = {
			loading = false,
			error = "",
			brief = {
				event_id = "ev-1",
				event_start = "2026-10-12 14:00 UTC",
				occurrence_key = "ev-1::2026-10-12 14:00 UTC",
				location = "Zoom",
				notes_preview = "Confirm Q4 renewal pricing and rollout dates.",
				ai_summary = "Alice sent updated contract redlines 2 days ago; confirm SLA carve-out before signing.",
				attendees = {
					{
						email = "alice@partner.io",
						name = "Alice Chen",
						is_external = true,
						is_organizer = true,
						rsvp_status = "accepted",
						total_count = 14,
						last_contact_label = "2d ago",
						first_time_contact = false,
						recent_messages = {
							{ id = 101, subject = "Re: Apollo redlines", date_label = "2 days ago", snippet = "Attached v3 with updated SLA language.", outbound = false, unread = true },
						},
					},
					{
						email = "sam@partner.io",
						name = "Sam Patel",
						is_external = true,
						is_organizer = false,
						rsvp_status = "tentative",
						total_count = 0,
						first_time_contact = true,
						recent_messages = {},
					},
				},
				open_loops = {
					{ message_id = 101, subject = "Re: Apollo redlines", counterparty = "alice@partner.io", state = "needs_reply", last_label = "2d ago" },
				},
				related_messages = {},
			},
		},
	},
	build = build,
}
