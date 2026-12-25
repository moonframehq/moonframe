-- Journal layout view for the embedded Moonbase entry: today's outline + recent
-- days on the left, append-and-review inbox on the right.

local journal_day = use "journal-day"

local function retry_text(state: any, card: string): string?
	return if state.retry and state.retry.card == card then state.retry.text else nil
end

local function notice_text(state: any, card: string): Element?
	local notice = state.journal_notice
	if not notice or notice.card ~= card then
		return nil
	end
	return ui.row {
		align = "center",
		gap = "small",
		max_width = 240,
		tooltip = notice.text,
		ui.icon { "circle-alert", tone = "danger", size = "small" },
		ui.text { notice.text, tone = "danger", size = "small", truncate = true },
	}
end

local function items(text: string): { any }
	local out: { any } = {}
	local number = 0
	for line in string.gmatch(text .. "\n", "([^\n]*)\n") do
		number += 1
		local item = string.match(line, "^[-*+] (.*)$")
		if item then
			table.insert(out, { line = number, text = item })
		end
	end
	return out
end

local function journal_card(state: any)
	local days = (state.views.days or {}).rows or {}
	local blocks: { Element } = {}
	for index, day in days do
		table.insert(blocks, journal_day { day = day, link = "resolve_link" })
		if day.today then
			table.insert(
				blocks,
				ui.row {
					class = "mb-search",
					style = { margin = { 0, 24 } },
					align = "center",
					ui.icon { "plus", class = "mb-muted" },
					ui.input {
						id = `mb-today-{state.round}`,
						value = retry_text(state, "today"),
						placeholder = "Add a line to today…",
						submit = { capture = "today" },
						grow = true,
						class = "mb-bare-input",
					},
				}
			)
		end
		if index < #days then
			table.insert(blocks, ui.divider())
		end
	end
	return ui.column {
		class = "mb-card",
		grow = true,
		gap = "none",
		ui.row {
			class = "mb-card-head",
			align = "center",
			ui.icon { "sun", class = "mb-muted" },
			ui.row { grow = true, gap = "none", ui.text { "Journal", class = "mb-card-title" } },
			notice_text(state, "today") or ui.text { "journal/", class = "mb-muted mb-small" },
		},
		ui.column {
			grow = true,
			scroll = true,
			ui.row {
				justify = "center",
				shrink = false,
				ui.column { max_width = 720, grow = true, table.unpack(blocks) },
			},
		},
	}
end

local function inbox_card(state: any)
	local note = state.views.inbox or {}
	local list = items(note.text or "")
	local pick = state.pick or #list
	local rows: { Element } = {}
	for index, item in list do
		table.insert(
			rows,
			ui.row {
				class = "mb-note-row",
				selected = index == pick,
				align = "start",
				msg = { pick = index },
				ui.text { "•", class = "mb-muted" },
				ui.column { grow = true, gap = "none", ui.text { item.text, wrap = true } },
			}
		)
	end
	local picked = list[pick]
	return ui.column {
		class = "mb-card",
		grow = true,
		gap = "none",
		ui.row {
			class = "mb-card-head",
			align = "center",
			ui.icon { "inbox" },
			ui.row { grow = true, gap = "none", ui.text { "Inbox", class = "mb-card-title" } },
			notice_text(state, "inbox") or ui.text { `{#list}`, class = "mb-muted mb-small" },
		},
		ui.row {
			padding = "normal",
			ui.row {
				class = "mb-search",
				grow = true,
				align = "center",
				ui.icon { "plus", class = "mb-muted" },
				ui.input {
					id = `mb-inbox-{state.round}`,
					value = retry_text(state, "inbox"),
					placeholder = "Write anything…",
					submit = { capture = "inbox" },
					grow = true,
					class = "mb-bare-input",
				},
			},
		},
		#rows == 0 and ui.column { padding = "large", ui.text { "Empty. Capture anything above.", class = "mb-muted" } },
		ui.column { grow = true, scroll = true, gap = "small", table.unpack(rows) },
		picked and ui.column {
			padding = "normal",
			gap = "small",
			border = "top",
			ui.text { "Review", class = "mb-section-label" },
			ui.row {
				gap = "small",
				wrap = true,
				ui.button { "Keep", icon = "arrow-up", small = true, msg = { review = "keep" }, tooltip = "Back to the top" },
				ui.button { "Note", icon = "file-text", small = true, msg = { review = "note" }, tooltip = "A note of its own" },
				ui.button { "Task", icon = "square-check", small = true, msg = { review = "task" }, tooltip = "To today, as a task" },
				ui.button { "Done", icon = "check", small = true, variant = "ghost", msg = { review = "drop" }, tooltip = "Remove it" },
				ui.button { "Let sink", small = true, variant = "ghost", msg = "sink", tooltip = "Leave it; look at the next one" },
			},
		},
	}
end

return component {
	title = "Moonbase Journal View",
	category = "Moonbase",
	icon = "sun",
	description = "Embedded Journal layout: daily outlines alongside the append-and-review inbox.",
	props = {
		state = "the mod's state",
	},
	example = { state = { views = {}, tabs = {}, folded = {}, sent = {}, pages = 1, round = 1, query = "", ws_query = "", section = "notes", tab = "links" } },
	build = function(props: any)
		local state = props.state or {}
		return ui.hsplit {
			id = "mb-journal-split",
			divider = false,
			ui.pane { class = "mb-pane-first", journal_card(state) },
			ui.pane { size = 340, fixed = true, class = "mb-pane-last", inbox_card(state) },
		}
	end,
}
