-- What an agent's chat runs with, under its composer: dropdowns for the
-- mode, the model, the effort and any other setting (a toggle is a small
-- button), and whether it asks before acting.
--
-- `controls` is a chat's view from `app.chat`, or, before there is a chat,
-- `app.chat.controls[agent]`: then `picks` holds what was picked so far, to
-- send with `start`, and `agent` whom it is for. Its buttons send their
-- messages to the module that draws it: `{ open = name }` ("" closes),
-- `{ ["pick:<send>:<id>"] = choice }`, `{ toggle_setting = id, on }` and
-- `{ auto_accept = on }`; before a chat `{ picks_for = agent }` goes along
-- with all but the choice itself, which only an open dropdown can send.

type Props = {
	controls: any,
	picks: any,
	agent: string?,
	open: string?,
	compact: boolean?,
}

local dropdown = use "dropdown"

local ICONS: { [string]: string } = {
	mode = "compass",
	model = "cpu",
	effort = "brain",
}

-- Modes in which the agent is not to ask: the `chat` provider allows what it
-- asks all the same (`own.rs`).
local FREE: { [string]: boolean } = { bypassPermissions = true, ["full-access"] = true, yolo = true }

local function options_of(control: any): { any }
	local options: { any } = {}
	local group: string? = nil
	for _, choice in control.choices or {} do
		if choice.group and choice.group ~= group then
			group = choice.group
			table.insert(options, { heading = choice.group })
		end
		table.insert(options, { id = choice.id, label = choice.name, subtitle = choice.description })
	end
	return options
end

-- The value a control shows, and its name: what was picked, else its own.
local function current(control: any, picks: any): (string, string)
	local picked = nil
	if picks and control.send == "mode" then
		picked = picks.mode
	elseif picks and picks.settings then
		picked = picks.settings[control.id]
	end
	if picked == nil then
		return control.current, control.current_name
	end
	for _, choice in control.choices or {} do
		if choice.id == picked then
			return choice.id, choice.name
		end
	end
	if control.kind == "toggle" then
		return tostring(picked), control.current_name
	end
	return control.current, control.current_name
end

local function control_element(name: string, control: any, props: Props): any
	if control == nil then
		return nil
	end
	local value, value_name = current(control, props.picks)
	if control.kind == "toggle" then
		return ui.button {
			control.name,
			small = true,
			variant = if value == "true" then "outline" else "ghost",
			msg = { toggle_setting = control.id, on = value ~= "true", picks_for = props.agent },
		}
	end
	if props.compact and value_name then
		-- One line has no room for "Opus 5.6 (recommended)".
		value_name = (string.gsub(value_name, "%s*%([^)]*%)$", ""))
	end
	local open = props.open == name
	return dropdown {
		icon = ICONS[name],
		value = value_name,
		selected = value,
		options = options_of(control),
		open = open,
		toggle = { open = if open then "" else name, picks_for = props.agent },
		dismiss = { open = "" },
		-- The choice's message names how it is sent and the setting's id,
		-- which a module's `update` (with no `app`) could not look up.
		event = `pick:{control.send}:{control.id}`,
		plain = props.compact,
		side = "top",
		width = 300,
		max_height = 400,
	}
end

return component {
	title = "Chat Controls",
	category = "Data",
	icon = "sliders-horizontal",
	description = "What an agent's chat runs with: dropdowns for its mode, model, effort and other settings, and a button for whether it asks before acting. Works on a running chat and on one not started yet.",
	when = "Under the composer of an agent conversation from `app.chat`, or where a mod starts one with a model the user picks; `agent-chat` draws it already. For one choice of your own use `dropdown`; for a page of settings use `settings-row`.",
	props = {
		["controls"] = "the chat's `view`, or `app.chat.controls[agent]` before it starts: { mode?, model?, effort?, settings, auto_accept? }",
		["picks"] = "before it starts, what was picked: { mode?, settings? = { [id] = value }, auto_accept? }, as `start` takes them",
		["agent"] = "before it starts, the agent they are for; sent back as `picks_for`",
		["compact"] = "only their values, as small text with no boxes or icons, for one quiet line; whether it asks is an icon there while it does, and words once it does not",
		["open"] = "the open dropdown: \"mode\", \"model\", \"effort\" or \"setting-<id>\"",
	},
	styles = {
		[".chat-controls-quiet"] = { color = "muted-foreground", weight = "normal", background = "#00000000", padding = { 2, 5 } },
		[".chat-controls-auto-accept"] = { color = "warning", border_color = "warning/50" },
	},
	example = {
		controls = {
			mode = { id = "mode", name = "Mode", send = "mode", kind = "select", current = "default", current_name = "Ask first", choices = { { id = "default", name = "Ask first" }, { id = "plan", name = "Plan" } } },
			model = { id = "model", name = "Model", send = "setting", kind = "select", current = "opus", current_name = "Opus 5.5", choices = { { id = "opus", name = "Opus 5.5" }, { id = "haiku", name = "Haiku 5.5" } } },
			effort = { id = "effort", name = "Effort", send = "setting", kind = "select", current = "auto", current_name = "Auto", choices = { { id = "auto", name = "Auto" }, { id = "high", name = "High" } } },
			settings = {},
		},
	},

	build = function(props: Props)
		local controls = props.controls
		if controls == nil then
			return nil
		end
		local children: { any } = {}
		for _, name in { "mode", "model", "effort" } do
			local element = control_element(name, controls[name], props)
			if element then
				table.insert(children, element)
			end
		end
		for _, setting in controls.settings or {} do
			table.insert(children, control_element(`setting-{setting.id}`, setting, props))
		end
		local auto_accept = controls.auto_accept == true
		if props.picks and props.picks.auto_accept ~= nil then
			auto_accept = props.picks.auto_accept
		end
		-- A mode that never asks says so by its name; any other's does not say
		-- what happens to a request.
		local mode = controls.mode and current(controls.mode, props.picks)
		if mode and FREE[mode] and not auto_accept then
			return ui.row { gap = if props.compact then "none" else "small", align = "center", wrap = true, table.unpack(children) }
		end
		table.insert(children, ui.button {
			(if auto_accept then "Auto-accepting" elseif props.compact then nil else "Asks first") :: any,
			icon = if auto_accept then "zap" else "shield",
			small = true,
			variant = if auto_accept and not props.compact then "outline" else "ghost",
			class = if auto_accept then "chat-controls-auto-accept" elseif props.compact then "chat-controls-quiet" else nil,
			msg = { auto_accept = not auto_accept, picks_for = props.agent },
			tooltip = if auto_accept then "Allows every request without asking; click to ask first again" else "Asks before acting; click to allow every request",
		})
		return ui.row { gap = if props.compact then "none" else "small", align = "center", wrap = true, table.unpack(children) }
	end,
}
