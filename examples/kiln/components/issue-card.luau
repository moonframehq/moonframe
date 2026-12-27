-- An issue on the board: its number and owner, its status and title, and a
-- foot of chips with what the agent on it is doing or did.

local status_icon = use "status-icon"
local priority_icon = use "priority-icon"

type Issue = {
	id: string,
	title: string,
	label: string,
	priority: string,
	owner: number,
	phase: string?,
	step: number?,
	sandboxes: number?,
	added: number?,
	removed: number?,
}

type Props = {
	issue: Issue,
	column: string,
	labels: boolean?,
	owners: boolean?,
	compact: boolean?,
}

local LABELS: { [string]: { name: string, color: string } } = {
	feature = { name = "Feature", color = "#b07cf5" },
	bug = { name = "Bug", color = "#ef5350" },
	improvement = { name = "Improvement", color = "#4aa3f0" },
}

-- Each owner's ball: a light corner falling into a dark one.
local OWNERS = {
	"145deg, #c9ccd1, #5c6066",
	"145deg, #6ee0c4, #1d7f6c",
	"145deg, #f79ab4, #b23a5e",
	"145deg, #c8dc7a, #6b8a2a",
	"145deg, #8fc6ff, #2c6fc4",
	"145deg, #f9b489, #c25f2a",
	"145deg, #a9aeff, #4a4fc9",
	"145deg, #c99af0, #6c3a9c",
}

local STATUSES: { [string]: string } = { backlog = "backlog", todo = "todo", progress = "progress", done = "done" }

return component {
	title = "Issue Card",
	category = "Data",
	icon = "circle-dot",
	description = "An issue an agent works on: number, owner, status and title over priority, label, sandboxes and phase, or the change it made.",
	when = "On Kiln's board. For a card with a subtitle, an amount or people use `board-card`.",
	props = {
		["issue"] = "an entry of `app.issues`' cards",
		["column"] = "backlog, todo, progress or done",
		["labels"] = "false hides the label",
		["owners"] = "false hides the owner's ball",
		["compact"] = "for a narrow column: the phase shows in the status icon alone",
	},
	styles = {
		[".issue-card"] = {
			background = "issue",
			border = "all",
			border_color = "rim",
			radius = 7,
			padding = { 9, 10, 9, 11 },
			gap = 6,
		},
		[".issue-card:hover"] = { background = "#1a1f22", border_color = "#2b3337" },
		[".issue-card-id"] = { size = 12, color = "muted-foreground" },
		[".issue-card-title"] = { weight = "medium" },
		[".issue-card-chip"] = { border = "all", border_color = "rim", radius = 5, padding = { 0, 6 }, gap = 5, size = 11.5, color = "#b4b8ba" },
		[".issue-card-phase"] = { size = 11.5, color = "muted-foreground" },
		[".issue-card-added"] = { size = 11.5, color = "success" },
		[".issue-card-removed"] = { size = 11.5, color = "danger" },
	},
	example = {
		column = "progress",
		issue = { id = "ENG-2631", title = "Share links with expiry", label = "feature", priority = "medium", owner = 3, phase = "Editing", step = 2, sandboxes = 23 },
	},

	build = function(props: Props)
		local issue = props.issue
		local label = LABELS[issue.label] or LABELS.feature
		local done = props.column == "done"
		local color = if done then "violet" elseif props.column == "progress" then "warning" else "#c3c7c9"
		return ui.column {
			class = "issue-card",
			shrink = false,
			ui.row {
				height = 16,
				align = "center",
				justify = "between",
				ui.text { issue.id, class = "issue-card-id" },
				props.owners ~= false and ui.row {
					width = 15,
					height = 15,
					shrink = false,
					style = { gradient = OWNERS[issue.owner] or OWNERS[1], radius = 8 },
				},
			},
			ui.row {
				height = 18,
				align = "center",
				style = { gap = 8 },
				status_icon {
					status = STATUSES[props.column] or "todo",
					progress = if issue.step then issue.step / 4 else nil,
					color = color,
					size = 14,
					tooltip = issue.phase,
				},
				ui.text { issue.title, class = "issue-card-title", truncate = true },
			},
			ui.row {
				height = 20,
				align = "center",
				style = { gap = 6 },
				ui.row { class = "issue-card-chip", height = 20, shrink = false, align = "center", style = { padding = { 0, 3 } }, priority_icon { priority = issue.priority, size = 13 } },
				props.labels ~= false and ui.row {
					class = "issue-card-chip",
					height = 20,
					shrink = false,
					align = "center",
					ui.row { width = 7, height = 7, shrink = false, style = { background = label.color, radius = 4 } },
					label.name,
				},
				issue.sandboxes and ui.row {
					class = "issue-card-chip",
					height = 20,
					shrink = false,
					align = "center",
					tooltip = "Sandboxes at work on it",
					ui.icon { name = "box", size = 12 },
					ui.text { tostring(issue.sandboxes) },
				},
				ui.spacer(),
				issue.phase and not props.compact and ui.text { issue.phase, class = "issue-card-phase", wrap = false },
				issue.added and ui.text { `+{issue.added}`, class = "issue-card-added" },
				issue.removed and ui.text { `−{issue.removed}`, class = "issue-card-removed" },
			},
		}
	end,
}
