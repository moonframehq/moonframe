-- The issues as a board: a column for each status, cards dragged from one to
-- another, and a new issue written where it will land.

local issues_draft = use "issues-draft"
local issues_fields = use "issues-fields"
local issues_rows = use "issues-rows"
local kanban_column = use "kanban-column"
local pill = use "pill"
local priority_icon = use "priority-icon"
local fields: any = issues_fields {}
local rows: any = issues_rows {}

type Props = { c: any }

-- Cards a column starts with, and has more of at each "Show more": all are
-- built, seen or not.
local CARDS = 15

local function card(c: any, issue: any): any
	local labels: any = { style = { gap = 5 }, wrap = true }
	for _, one in issue.labels do
		table.insert(labels, (fields.label(one)))
	end
	return ui.column {
		class = "issues-card", shrink = false, key = issue.key,
		style = if c.state.cursor == issue.key then { border_color = c.service.color } :: any else nil,
		msg = { open = issue.key }, carry = { issue = issue.key }, accessibility_label = `{issue.key} {issue.title}`,
		ui.row {
			align = "center", gap = "small", fields.muted(issue.key),
			c.state.proposed[issue.key] and pill { label = "Proposed", color = c.service.color },
			ui.spacer(),
			fields.control(c, issue, issue.key, "assignee", fields.face(issue.assignee), "end"),
		},
		ui.text { issue.title, weight = "medium", lines = 3 },
		#issue.labels > 0 and ui.row(labels),
		ui.row {
			align = "center", style = { gap = 8 },
			fields.control(c, issue, issue.key, "priority", priority_icon { priority = fields.priority_key(issue.priority) }),
			issue.estimate and fields.count("triangle", fields.estimate_name(c.team, issue.estimate), "Estimate"),
			issue.subs and fields.count("list-tree", `{issue.subs.done}/{issue.subs.total}`, "Sub-issues done"),
			issue.pull and fields.count("git-pull-request", issue.pull.label, "Pull request"),
			ui.spacer(),
			fields.due(c.team, issue, c.today),
		},
	}
end

return component {
	title = "Issues Board",
	category = "Simple",
	icon = "square-kanban",
	description = "The issues as a board: a column for each status, cards dragged between them.",
	when = "Inside the `issues-*` components and the plugins that use them.",
	props = { ["c"] = "what every view of an issue app is given: components/issues-page" },
	styles = {
		[".issues-board"] = { gap = 12, padding = 14 },
		[".issues-card"] = { gap = 8, padding = 12, radius = 10, background = "card", border = "all", border_color = "border", shadow = "0 1px 2px #0000000d" },
		[".issues-card:hover"] = { border_color = "muted-foreground/40" },
	},
	example = {},

	build = function(props: Props): any
		local c = props.c
		if not c then
			return ui.text { "A board of issues", tone = "muted" }
		end
		local columns: any = { class = "issues-board", align = "start", shrink = false }
		for _, group in rows.groups(c.work, c.state) do
			local state = group.state
			local count = #group.issues
			local drafted = c.state.draft ~= nil and c.state.draft.column == state.id
			-- What was cancelled takes a column only when there is some.
			if state.type == "canceled" and count == 0 and not drafted then
				continue
			end
			local most = c.state.more[state.id] or CARDS
			local cards: { any } = {}
			if drafted then
				table.insert(cards, issues_draft { c = c })
			end
			for index = 1, math.min(most, count) do
				table.insert(cards, card(c, group.issues[index]))
			end
			if count > most then
				table.insert(cards, ui.button { `Show {math.min(CARDS, count - most)} more`, small = true, variant = "ghost", msg = { more = state.id, most = most + CARDS } })
			end
			table.insert(columns, kanban_column {
				title = state.name, color = state.color, count = count, width = 277,
				accept = { over = state.id }, over = c.state.over == state.id,
				add = if drafted then nil else { new = state.id }, add_label = "New issue", table.unpack(cards),
			})
		end
		return ui.column { grow = true, scroll = "both", ui.row(columns) }
	end,
}
