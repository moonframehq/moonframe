-- Settings, General: the skill that teaches agents outside Simple to build
-- plugins for it. A row says whether they have it, and a dialog names each
-- folder, to install it there or take it away. The `agent_skill` provider
-- does both, and never over a copy the user changed.

local checkbox = use "checkbox"
local dialog = use "dialog"
local icon_button = use "icon-button"
local settings_row = use "settings-row"

type Place = { id: string, name: string, path: string, state: "missing" | "installed" | "yours", changed: boolean?, edited: string? }

type Props = { id: string?, skill: any }

type State = {
	open: boolean,
	-- The agents the user unticked, by id.
	skipped: { [string]: boolean },
}

local PROVIDER = "provider:agent_skill"

local function named(places: { Place }, state: string): { Place }
	local found: { Place } = {}
	for _, place in places do
		if place.state == state then
			table.insert(found, place)
		end
	end
	return found
end

local function line(place: Place, state: State): Element
	if place.state == "missing" then
		return checkbox {
			checked = not state.skipped[place.id],
			label = place.name,
			description = place.path,
			msg = { skip = place.id },
		}
	end
	local installed = place.state == "installed"
	return ui.row {
		align = "center",
		class = "skill-place",
		ui.row {
			width = 16,
			justify = "center",
			ui.icon { name = if installed then "circle-check" else "pencil", tone = if installed then "success" else "muted" },
		},
		ui.column {
			grow = true,
			gap = "none",
			ui.text { place.name },
			ui.text { if installed then place.path elseif place.changed then `You edited {place.path}, and Simple has a newer one. Replace moves yours aside.` else `{place.path} is a copy of yours: Simple leaves it alone.`, size = "small", tone = "muted", wrap = true },
		},
		installed and ui.button { "Remove", small = true, variant = "outline", to = PROVIDER, msg = { remove = place.id } },
		place.changed and ui.button { "Replace", small = true, variant = "outline", to = PROVIDER, msg = { replace = { place.id } } },
	}
end

return component {
	title = "Skill Setting",
	category = "Simple",
	icon = "sparkles",
	description = "A setting: whether agents outside Simple have its plugin-building skill, and the dialog that installs or removes it.",
	when = "Simple's Settings, General, only: the `agent_skill` provider hears no other page.",
	props = {
		["skill"] = "`app.agent_skill`",
	},
	-- The gap of a checkbox, so the names line up.
	styles = { [".skill-place"] = { gap = 8 } },
	example = {
		skill = {
			available = true,
			places = {
				{ id = "claude", name = "Claude Code", path = "~/.claude/skills/simple-plugins", state = "installed" },
				{ id = "agents", name = "Codex and others", path = "~/.agents/skills/simple-plugins", state = "missing" },
			},
		},
	},

	-- The user may have removed a copy by hand since.
	init = function(_: any, _: Props)
		return { open = false, skipped = {} } :: State, { { to = PROVIDER, msg = { look = true } } }
	end,

	update = function(state: State, msg: any, props: Props)
		if msg == "open" then
			return { open = true, skipped = {} }, { { to = PROVIDER, msg = { look = true } } }
		elseif msg == "close" then
			state.open = false
		elseif msg == "install" then
			local ids: { string } = {}
			for _, place in named((props.skill and props.skill.places) or {}, "missing") do
				if not state.skipped[place.id] then
					table.insert(ids, place.id)
				end
			end
			if #ids > 0 then
				return state, { { to = PROVIDER, msg = { install = ids } } }
			end
		elseif type(msg) == "table" and msg.skip then
			state.skipped[msg.skip] = not state.skipped[msg.skip] or nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		local skill = props.skill or {}
		local places: { Place } = skill.places or {}
		local installed, missing = named(places, "installed"), named(places, "missing")
		local picked = 0
		for _, place in missing do
			picked += if state.skipped[place.id] then 0 else 1
		end
		local who: { string } = {}
		for _, place in installed do
			table.insert(who, place.name)
		end
		local changed = false
		local lines: { Element } = {}
		for _, place in places do
			changed = changed or place.changed == true
			table.insert(lines, line(place, state))
			if place.edited then
				table.insert(lines, ui.text { `What you had edited is in {place.edited}`, size = "small", tone = "muted", wrap = true })
			end
		end
		if skill.error then
			table.insert(lines, ui.text { skill.error, size = "small", tone = "danger", wrap = true })
		end
		return ui.column {
			shrink = false,
			gap = "none",
			settings_row {
				title = "Agent skill",
				description = if changed
					then "The skill has changed since you edited your copy of it."
					elseif #installed > 0
					then `{table.concat(who, " and ")} can build plugins for Simple. It updates with the app.`
					else "Teaches agents outside Simple, such as Claude Code and Codex, to build plugins for it.",
				border = false,
				#installed > 0 and not changed and ui.icon { name = "circle-check", size = "small", tone = "success" },
				#installed > 0 and not changed and ui.text { "Installed", size = "small", tone = "muted" },
				if changed
					then ui.button { "Update…", small = true, variant = "outline", msg = "open" }
					elseif #installed > 0
					then icon_button { icon = "ellipsis", size = "small", tooltip = "Choose agents, or remove it", msg = "open" }
					else ui.button { "Install…", small = true, variant = "outline", msg = "open" },
			},
			dialog {
				open = state.open,
				dismiss = "close",
				title = if #missing > 0 then "Teach your other agents to build plugins?" else "Agents that can build plugins",
				width = 460,
				hint = false,
				plain = true,
				close = false,
				submit = if picked > 0 then "install" else nil,
				buttons = {
					{ label = if #missing > 0 then "Not now" else "Done", msg = "close", variant = "ghost" },
					#missing > 0 and { label = "Install", msg = "install", variant = "primary", disabled = picked == 0 } or nil,
				},
				ui.text { "Simple adds one skill, a few text files. Your agents read it when you ask them for a Simple plugin.", size = "small", tone = "muted", wrap = true },
				table.unpack(lines),
			},
		}
	end,
}
