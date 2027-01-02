-- Left navigation for the Studio workspace (`navigation = "own"`).
-- Renders workspace sections, Projects from `provider:collections`, and named
-- Agents (`Director`, `Editor`) that open and switch Simple's side chat panel.

type ProjectItem = { id: string, title: string, icon: string? }
type AgentItem = { id: string, name: string, icon: string?, about: string? }

type Props = {
	section: string,
	project: string?,
	active_agent: string?,
	projects: { ProjectItem },
	agents: { AgentItem },
	adding_project: boolean?,
	project_draft: string?,
}

local SECTIONS = {
	{ id = "work", title = "Work", icon = "layout-grid" },
	{ id = "artifacts", title = "Artifacts", icon = "layers" },
	{ id = "workshops", title = "Workshops", icon = "clapperboard" },
}

local function nav_row(label: string, icon: string, active: boolean, msg: any, trailing: any?)
	return ui.row {
		align = "center",
		gap = "small",
		padding = "small",
		msg = msg,
		style = {
			radius = 6,
			background = if active then "accent/12" else nil,
		},
		ui.icon { icon, tone = if active then "accent" else "muted" },
		ui.text {
			label,
			size = "small",
			weight = if active then "semibold" else "normal",
			tone = if active then "accent" else nil,
			truncate = true,
		},
		ui.spacer(),
		trailing or false,
	}
end

return component {
	title = "Studio Navigation",
	category = "Studio",
	icon = "panel-left",
	description = "Left navigation sidebar for the Studio plugin.",
	props = {
		["section"] = "active workspace section id",
		["project"] = "selected project id, if any",
		["active_agent"] = "active persona id in app-chat, if any",
		["projects"] = "list of project records `{ id, title, icon? }`",
		["agents"] = "list of studio personas `{ id, name, icon?, about? }`",
		["adding_project"] = "whether the new-project input is shown",
		["project_draft"] = "draft title for a new project",
	},
	example = {
		section = "workshops",
		projects = { { id = "film", title = "Film", icon = "film" } },
		agents = { { id = "director", name = "Director", icon = "clapperboard" } },
	},

	build = function(props: Props)
		local section_rows: { any } = {}
		for _, item in SECTIONS do
			table.insert(section_rows, nav_row(item.title, item.icon, props.section == item.id and props.project == nil, { nav_section = item.id }))
		end

		local project_rows: { any } = {}
		for _, proj in props.projects do
			local active = props.project == proj.id
			table.insert(project_rows, nav_row(proj.title, proj.icon or "folder", active, { nav_project = proj.id }))
		end
		if #project_rows == 0 then
			table.insert(project_rows, ui.text {
				"No projects yet",
				size = "small",
				tone = "muted",
				style = { padding = { 4, 8 } },
			})
		end

		local agent_rows: { any } = {}
		for _, agent in props.agents do
			local active = props.active_agent == agent.id
			table.insert(agent_rows, nav_row(
				agent.name,
				agent.icon or "sparkles",
				active,
				{ nav_agent = agent.id },
				active and ui.badge { "On", tone = "accent" }
			))
		end

		return ui.column {
			grow = true,
			gap = "small",
			padding = "small",
			style = { background = "sidebar" },
			ui.row {
				align = "center",
				gap = "small",
				padding = "small",
				shrink = false,
				ui.icon { "clapperboard", tone = "accent" },
				ui.text { "Studio", weight = "semibold", truncate = true },
				ui.spacer(),
				ui.button {
					icon = "arrow-left",
					small = true,
					variant = "ghost",
					tooltip = "Back to Chats",
					msg = "back_to_chats",
				},
			},
			ui.column {
				gap = "none",
				shrink = false,
				table.unpack(section_rows),
			},
			ui.divider(),
			ui.row {
				align = "center",
				gap = "small",
				shrink = false,
				style = { padding = { 0, 6 } },
				ui.text { "Projects", size = "small", weight = "medium", tone = "muted" },
				ui.spacer(),
				ui.button {
					icon = if props.adding_project then "x" else "plus",
					small = true,
					variant = "ghost",
					tooltip = if props.adding_project then "Cancel" else "New project",
					msg = "toggle_add_project",
				},
			},
			props.adding_project and ui.row {
				gap = "small",
				shrink = false,
				ui.input {
					id = "studio-new-project",
					value = props.project_draft or "",
					placeholder = "Project name",
					change = "project_draft",
					submit = "create_project",
					grow = true,
				},
				ui.button {
					"Add",
					small = true,
					variant = "primary",
					disabled = (props.project_draft or "") == "",
					msg = "create_project",
				},
			},
			ui.column {
				gap = "none",
				grow = true,
				scroll = "y",
				table.unpack(project_rows),
			},
			ui.divider(),
			ui.row {
				align = "center",
				gap = "small",
				shrink = false,
				style = { padding = { 0, 6 } },
				ui.text { "Agents", size = "small", weight = "medium", tone = "muted" },
				ui.spacer(),
			},
			ui.column {
				gap = "none",
				shrink = false,
				table.unpack(agent_rows),
			},
		}
	end,
}
