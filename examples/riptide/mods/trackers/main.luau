local checkbox = use "checkbox"
local dialog = use "dialog"
local loading = use "loading"
local stat_tile = use "stat-tile"
local table_view = use "table"

local function editor(draft: any)
	local ratio, hours = tonumber(draft.ratio), tonumber(draft.hours)
	local valid = ratio and ratio >= 0 and ratio <= 9999 and hours and hours >= 0 and hours <= 87600 and hours % 1 == 0
		and (hours > 0 or (ratio > 0 and not draft.freeleech))
	return dialog {
		open = true, dismiss = "cancel", title = draft.host, icon = "network", size = "medium", plain = true,
		actions = {
			ui.button { "Use default", variant = "ghost", msg = { save_rule = { host = draft.host, reset = true } }, to = "provider:torrent" },
			ui.button { "Cancel", variant = "ghost", msg = "cancel" },
			ui.button {
				"Save rule", variant = "primary", disabled = not valid, to = "provider:torrent",
				msg = { save_rule = { host = draft.host, ratio = ratio, hours = hours, both = draft.both, freeleech = draft.freeleech } },
			},
		},
		ui.text { "Seeding requirements", weight = "medium" },
		ui.row {
			ui.column {
				grow = true, ui.text { "Minimum ratio", tone = "muted" },
				ui.input { id = "rule-ratio", value = draft.ratio, change = "ratio" },
			},
			ui.column {
				grow = true, ui.text { "Seed hours", tone = "muted" },
				ui.input { id = "rule-hours", value = draft.hours, change = "hours" },
			},
		},
		ui.text { "Zero disables one target. The default is a ratio of 1 or 72 hours.", tone = "muted", size = "small" },
		checkbox { label = "Require both targets", checked = draft.both, msg = "both" },
		checkbox { label = "Require time only for torrents tagged freeleech", checked = draft.freeleech, msg = "freeleech" },
		not valid and ui.text { "Enter a valid ratio and whole hours. Freeleech requires a seed time.", tone = "warning" } or nil,
		ui.text { "Local estimates only. Check the tracker before stopping a seed.", tone = "muted" },
	}
end

local function trackers(list: { any })
	local rows: { any } = {}
	for _, t in list do
		table.insert(rows, {
			id = t.id, tracker = if t.private then ui.row { align = "center", gap = "small", ui.icon { "lock", tone = "muted" }, ui.text { t.id, truncate = true } } else t.id, torrents = tostring(t.torrents), seeding = tostring(t.seeding),
			errors = tostring(t.errors), uploaded = t.uploaded, ratio = t.ratio,
			target = t.target .. (t.rule.freeleech and " · FL" or "") .. (t.custom and "" or " · default"),
			msg = { edit = t.id, rule = t.rule },
		})
	end
	return table_view {
		grow = true, bordered = true, sortable = false, rows = rows, empty = "No trackers yet",
		columns = {
			{ key = "tracker", title = "Tracker" },
			{ key = "target", title = "Seeding rule  ·  click to edit", width = 220 },
			{ key = "torrents", title = "Torrents", width = 86, align = "right" },
			{ key = "seeding", title = "Seeding", width = 86, align = "right" },
			{ key = "errors", title = "Issues", width = 76, align = "right" },
			{ key = "uploaded", title = "Uploaded", width = 116, align = "right" },
			{ key = "ratio", title = "Ratio", width = 80, align = "right" },
		},
	}
end

local function review(rows: { any })
	return table_view {
		grow = true, bordered = true, sortable = false, rows = rows, empty = "No torrents in this group",
		event = "focus", to = "provider:torrent",
		columns = {
			{ key = "name", title = "Torrent" },
			{ key = "target", title = "Tracker and target" },
			{ key = "status", title = "Status", width = 142 },
			{ key = "ratio", title = "Ratio", width = 80, align = "right" },
			{ key = "seeded", title = "Seeded", width = 96, align = "right" },
			{ key = "left", title = "Time left", width = 112, align = "right" },
			{ key = "limit", title = "Share limit", width = 220 },
		},
	}
end

return mod<<{ acted: number?, draft: any }>> {
	region = "trackers",
	title = "Trackers",
	subscribe = { "provider/torrent" },

	init = function()
		return {} :: any
	end,

	update = function(state, msg)
		if type(msg) == "table" then
			if msg.topic == "provider/torrent" then
				local acted = msg.value and msg.value.acted
				if acted and acted.seq ~= state.acted then
					if state.acted ~= nil and acted.kind == "save_rule" then
						state.draft = nil
					end
					state.acted = acted.seq
				end
			elseif msg.edit and msg.rule then
				state.draft = {
					host = msg.edit, ratio = tostring(msg.rule.ratio), hours = tostring(msg.rule.hours),
					both = msg.rule.both, freeleech = msg.rule.freeleech,
				}
			elseif state.draft and (msg.msg == "hours" or msg.msg == "ratio") then
				state.draft[msg.msg] = msg.value
			end
		elseif msg == "cancel" then
			state.draft = nil
		elseif state.draft and (msg == "both" or msg == "freeleech") then
			state.draft[msg] = not state.draft[msg]
		end
		return state
	end,

	view = function(state, app)
		local torrent = app.torrent
		local page = torrent and torrent.trackers
		if not page then
			return loading { block = true, text = "Counting…" }
		end
		local tabs: { [any]: any } = { gap = "small" }
		local group, offset, total = page.group, page.offset, page.counts[page.group] or 0
		for _, pair in { { "trackers", "Rules" }, { "risk", "Needs seeding" }, { "error", "Tracker issues" }, { "inactive", "Inactive" }, { "eligible", "Removal review" } } do
			local key, title = pair[1], pair[2]
			table.insert(tabs, ui.button {
				`{title}  {page.counts[key] or 0}`, variant = if group == key then "primary" else "ghost", small = true, msg = { review = { group = key } }, to = "provider:torrent",
			})
		end
		return ui.column {
			grow = true, gap = "normal", style = { padding = 24 },
			ui.row {
				align = "center", ui.text { "Trackers", size = "large", weight = "bold" }, ui.spacer(),
				ui.button { "Announce all again", icon = "refresh-cw", small = true, variant = "outline", msg = { reannounce = "all" }, to = "provider:torrent" },
			},
			ui.row {
				gap = "normal",
				ui.column { grow = true, stat_tile { label = "Overall ratio", value = torrent.status.ratio, icon = "repeat" } },
				ui.column { grow = true, stat_tile { label = "Uploaded", value = page.uploaded, icon = "arrow-up" } },
				ui.column { grow = true, stat_tile { label = "Seeding", value = tostring(page.seeding), icon = "upload", detail = `of {page.total} torrents` } },
				ui.column { grow = true, stat_tile { label = "Hit-and-run risk", value = tostring(page.counts.risk or 0), icon = "triangle-alert" } },
			},
			page.problem and ui.text { `Using defaults. Cannot read riptide-rules.json · {page.problem}`, tone = "danger" } or nil,
			ui.row(tabs),
			ui.text {
				if group == "trackers" then "Click a tracker to edit its local rule. Private torrents must satisfy every tracker."
				elseif group == "eligible" then "Complete torrents with known privacy, no tracker issues and no outstanding local requirements. Confirm with your tracker before removing."
				else "Click a torrent to inspect it. Time left counts seeding hours only. A ratio target may also apply.",
				tone = "muted", size = "small",
			},
			if group == "trackers" then trackers(page.trackers) else review(page.review),
			total > page.limit and ui.row {
				align = "center",
				ui.button { "Previous", small = true, variant = "outline", disabled = offset == 0, to = "provider:torrent",
					msg = { review = { group = group, offset = math.max(offset - page.limit, 0) } } },
				ui.text { `{offset + 1}–{math.min(offset + page.limit, total)} of {total}`, tone = "muted" },
				ui.button { "Next", small = true, variant = "outline", disabled = offset + page.limit >= total, to = "provider:torrent",
					msg = { review = { group = group, offset = offset + page.limit } } },
			} or nil,
			state.draft and editor(state.draft) or nil,
		}
	end,
}
