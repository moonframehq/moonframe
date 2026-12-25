-- Run with examples/simple/style.luau in a temporary --user directory.
-- Static fixtures only. No scheduler, network requests or agent turns.
local blue, green, orange, muted = "#4685eb", "#26a178", "#e68a37", "muted-foreground"

local function layout(props)
	props.style = props.style or {}
	props.style.gap = props.gap
	props.gap = nil
	return props
end

local function h(props)
	return ui.row(layout(props))
end

local function v(props)
	return ui.column(layout(props))
end

local function t(label, size, color, bold)
	return ui.text { label, size = size or 14, weight = bold and "semibold" or "normal", style = { color = color }, truncate = true }
end

local function i(icon, color, size)
	return ui.icon { name = icon, size = size or 16, style = { color = color or muted } }
end

local function row(gap, ...)
	return h { shrink = false, align = "center", gap = gap, ... }
end

local function line()
	return h { height = 1, shrink = false, style = { background = "border" } }
end

local function dot(color, n)
	return h { height = n, width = n, shrink = false, style = { background = color, radius = 99 } }
end

local function tile(icon, color)
	return h {
		shrink = false, width = 34, height = 34, justify = "center", align = "center",
		style = { background = color .. "1b", radius = 9 }, i(icon, color, 18),
	}
end

local function button(label, icon, primary)
	local ink = primary and "#ffffff" or nil
	return h {
		shrink = false, gap = 6, align = "center",
		style = { background = primary and "#286bdb" or "secondary", radius = 8, padding = { 7, 12 } },
		icon and i(icon, ink, 14), t(label, 13, ink, true),
	}
end

local function bar(title, chat)
	return h {
		height = 42, align = "center", shrink = false, style = { padding = { 0, 15 } },
		row(7, dot("#ff5f57", 12), dot("#febc2e", 12), dot("#28c840", 12)),
		ui.spacer(), t(title, 13, muted, true), ui.spacer(),
		chat and row(14, i "clock", i "square-pen") or row(14, i "pin", i "ellipsis"),
	}
end

local function field(icon, key, value, edit)
	return h {
		height = 35, gap = 9, shrink = false, align = "center",
		i(icon, muted, 15), t(key, 13, muted), ui.spacer(), t(value, 13, nil, true),
		edit and i("chevron-down", muted, 12),
	}
end

local function chat(...)
	return v {
		gap = 0, bar("Design feeds", true), line(),
		v {
			grow = true, gap = 16, style = { padding = 18 },
			...,
		},
	}
end

local function composer()
	return v {
		gap = 16, shrink = false, style = { radius = 14, padding = 13, border = "all", border_color = "border" },
		t("Ask anything", 14, muted),
		row(10, i "plus", t("Claude", 13, muted), i("chevron-down", muted, 12), ui.spacer(), i "mic", i "arrow-up"),
	}
end

local function proposal()
	return chat(
		row(0, ui.spacer(), h {
			style = { background = "secondary", radius = 14, padding = { 10, 14 } },
			t "Check every day for new items in these feeds.",
		}),
		t "I’ll only tell you when there’s something new.",
		v {
			gap = 9, shrink = false,
			style = { background = "card", border = "all", border_color = "border", radius = 14, padding = 16 },
			row(11, tile("rss", orange), v {
				gap = 2, t("Design feeds", 16, nil, true), t("Brand New, It’s Nice That, Dezeen", 13, muted),
			}, ui.spacer(), i "x"),
			line(),
			v {
				gap = 0, shrink = false, field("clock", "When", "Every day at 9 AM PT", true),
				field("bell", "Notify me", "Only for new items", true),
				field("message-circle", "Send to", "This chat", true),
				field("monitor", "Run on", "This Mac, even if Simple quits"),
			},
			line(),
			row(7, i("shield-check", green), t("Read feeds only  ·  No agent usage", 13, muted)),
			t("First check tomorrow, Dec 24. Existing posts won’t count.", 13, muted),
			row(8, ui.spacer(), button "Edit", button("Create schedule", "calendar-clock", true)),
		},
		ui.spacer(), composer()
	)
end

local function job(icon, color, name, when, selected)
	return h {
		align = "center", shrink = false, gap = 10, style = { radius = 9, padding = 10, background = selected and "#4685eb1e" or nil },
		tile(icon, color), v { gap = 3, t(name, 14, nil, true), t(when, 12, muted) },
	}
end

local function run(date, result, color)
	return h {
		gap = 9, shrink = false, height = 35, align = "center",
		dot(color, 7), t(date, 13, muted), ui.spacer(), t(result, 13), i("chevron-right", muted, 13),
	}
end

local function library()
	local rail = v {
		shrink = false, width = 48, gap = 19, align = "center", i("message-circle", muted, 19),
		tile("calendar-clock", blue), i("notebook", muted, 19), ui.spacer(), i("settings", muted, 18),
	}
	local list = v {
		shrink = false, width = 236, gap = 6, style = { padding = 10 },
		row(6, t("Schedules", 17, nil, true), ui.spacer(), i("plus", blue, 19)),
		job("rss", orange, "Design feeds", "Tomorrow at 9 AM", true),
		job("bell", green, "Renew passport", "Dec 28 at 10 AM"),
		job("sparkles", "#a07aec", "Weekly briefing", "Monday at 8 AM"),
		job("folder", blue, "Archive receipts", "Jan 1 at midnight"),
		line(), t("Needs attention", 12, orange, true),
		job("mail", orange, "Client replies", "Reconnect account"),
		line(), t("Paused", 12, muted, true),
		job("globe", "#888891", "Flight prices", "Every 6 hours"),
		ui.spacer(), row(7, dot(green, 7), t("Running on this Mac", 12, muted)),
	}
	local detail = v {
		grow = true, gap = 12, style = { background = "background", radius = 11, padding = 20 },
		row(10, tile("rss", orange), t("Design feeds", 20, nil, true), ui.spacer(), i "ellipsis"),
		t("Brand New, It’s Nice That, Dezeen", 14, muted),
		row(8, button("Run now", "play"), button("Pause", "pause"), button("Edit", "sliders-horizontal")),
		line(),
		v {
			gap = 0, shrink = false, field("clock", "Schedule", "Daily at 9 AM PT"),
			field("bell", "Delivery", "Only new items"),
			field("message-circle", "Chat", "Design feeds  ↗"),
		},
		line(), row(6, t("Recent runs", 15, nil, true), ui.spacer(), t("View all", 13, blue)),
		v {
			gap = 0,
			run("Today, 9:00 AM", "2 new items", green),
			run("Yesterday, 9:00 AM", "No changes", green),
			run("Dec 25, 9:12 AM", "1 new item after wake", green),
			run("Dec 24, 9:00 AM", "No changes", green),
		},
	}
	return v {
		gap = 0, style = { background = "secondary", padding = { 0, 8, 8, 0 } }, bar("Schedules", false),
		h { grow = true, gap = 0, rail, list, detail },
	}
end

local function story(icon, color, title, source)
	return row(11, tile(icon, color), v {
		gap = 3, t(title, 14, nil, true), t(source, 12, muted),
	}, ui.spacer(), i("arrow-up-right", muted, 15))
end

local function result()
	return chat(
		row(7, i("calendar-clock", blue), t("Daily at 9 AM PT", 13, blue), ui.spacer(), t("Manage", 13, blue)),
		ui.spacer(),
		row(10, ui.spacer(), t("Today", 12, muted), ui.spacer()),
		row(7, i("rss", orange), t("Design feeds", 13, nil, true), t("·  Scheduled check  ·  9:00 AM", 12, muted)),
		t("2 new items since yesterday", 19, nil, true),
		v {
			gap = 14, shrink = false, style = { border = "all", border_color = "border", radius = 13, padding = 15 },
			story("file-text", "#a07aec", "A new identity for the city library", "Brand New  ·  8:12 AM"),
			line(),
			story("file-text", green, "Inside a timber studio in Kyoto", "Dezeen  ·  6:45 AM"),
		},
		row(8, button("Summarize both", "sparkles"), button("Open reader", "newspaper")),
		ui.spacer(), composer()
	)
end

local function builder()
	return v {
		gap = 0, bar("New schedule", false), line(),
		v {
			gap = 14, grow = true, style = { padding = 20 },
			row(9, tile("sparkles", "#a07aec"), t("Weekly briefing", 19, nil, true)),
			row(8, button("Reminder", "bell"), button("App action", "rss"), button("Ask an agent", "sparkles", true)),
			v {
				gap = 5, shrink = false, style = { border = "all", border_color = "border", radius = 10, padding = 13 },
				t "Summarize last week’s saved design articles.",
				t "Pick three ideas worth sharing and link the originals.",
			},
			v {
				gap = 0, shrink = false, field("calendar-days", "Repeat", "Every Monday", true),
				field("clock", "Time", "8 AM  ·  Los Angeles", true),
				field("bot", "Agent", "Claude  ·  New session", true),
				field("shield-check", "Access", "Read saved design articles", true),
				field("timer", "Limit", "1 turn  ·  3 minutes", true),
				field("message-circle", "Post to", "Design feeds", true),
			},
			line(), row(6, i("monitor", muted), t("This Mac  ·  Uses your Claude plan", 13, muted)),
			t("Next runs   Dec 28, Jan 4, Jan 11", 13, muted),
			ui.spacer(), row(8, ui.spacer(), button "Cancel", button("Create schedule", "calendar-clock", true)),
		},
	}
end

return {
	ask = "Schedules in Simple",
	width = 482, height = 660,
	variants = {
		{ name = "From a chat", note = "Check the source and time before saving.", body = proposal() },
		{ name = "Schedules", note = "All chats and tasks on this Mac.", width = 722, height = 630, body = library() },
		{ name = "Delivery", note = "A scheduled result can start a conversation.", height = 566, body = result() },
		{ name = "Without a chat prompt", note = "Choose a bounded agent when a check needs judgment.", body = builder() },
	},
}
