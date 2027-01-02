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
	strong: boolean?,
}

local dropdown = use "dropdown"
local chat_picks: any = use "chat-picks" {}

local ICONS: { [string]: string } = {
	mode = "compass",
	model = "cpu",
	effort = "brain",
}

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

-- The value a control shows, its name, and whether it is a mode that never
-- asks: what was picked, else its own.
local function current(control: any, picks: any): (string, string, boolean)
	local picked = nil
	if picks and control.send == "mode" then
		picked = picks.mode
	elseif picks and picks.settings then
		picked = picks.settings[control.id]
	end
	local free = control.free == true
	if picked == nil then
		return control.current, control.current_name, free
	end
	for _, choice in control.choices or {} do
		if choice.id == picked then
			return choice.id, choice.name, choice.free == true
		end
	end
	if control.kind == "toggle" then
		return tostring(picked), control.current_name, false
	end
	return control.current, control.current_name, free
end

local function control_element(name: string, control: any, props: Props): any
	if control == nil then
		return nil
	end
	local value, value_name = current(control, props.picks)
	if props.agent == "moltis" and name == "model" and props.picks and props.picks.settings then
		local selected = props.picks.settings[control.id]
		if selected and selected ~= value then
			value, value_name = "", "Model unavailable · Choose another"
		end
	end
	if control.kind == "toggle" then
		return ui.button {
			control.name,
			small = true,
			variant = if value == "true" then "outline" else "ghost",
			msg = { toggle_setting = control.id, on = value ~= "true", switches_mode = name == "mode" or nil, picks_for = props.agent },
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
		event = chat_picks.event(control, name == "mode"),
		plain = props.compact,
		strong = name == "mode" and props.strong,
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
		["compact"] = "only their values, as small text with no boxes or icons, for one quiet line; whether it asks is an icon alone: a shield while it does, a highlighted bolt once it does not",
		["strong"] = "the mode stands out from the rest, as something beside it speaks of it",
		["open"] = "the open dropdown: \"mode\", \"model\", \"effort\" or \"setting-<id>\"",
	},
	styles = {
		[".chat-controls-quiet"] = { color = "muted-foreground", weight = "normal", background = "#00000000", padding = { 2, 5 } },
		[".chat-controls-auto-accept"] = { color = "warning", border_color = "warning/50" },
		-- As tall as the quiet one, so turning it on moves nothing.
		[".chat-controls-quiet-auto-accept"] = { color = "warning", weight = "normal", background = "warning/18", padding = { 2, 5 } },
		[".chat-controls-quiet-auto-accept:hover"] = { background = "warning/30" },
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
		local free = controls.mode and select(3, current(controls.mode, props.picks))
		if free and not auto_accept then
			return ui.row { gap = if props.compact then "none" else "small", align = "center", wrap = true, table.unpack(children) }
		end
		local class = if auto_accept then "chat-controls-auto-accept" else nil
		if props.compact then
			class = if auto_accept then "chat-controls-quiet-auto-accept" else "chat-controls-quiet"
		end
		table.insert(children, ui.button {
			(if props.compact then nil elseif auto_accept then "Auto-accepting" else "Asks first") :: any,
			icon = if auto_accept then "zap" else "shield",
			small = true,
			variant = if auto_accept and not props.compact then "outline" else "ghost",
			class = class,
			msg = { auto_accept = not auto_accept, picks_for = props.agent },
			tooltip = if auto_accept then "Auto-accept is on: every request is allowed without asking. Click to ask first." else "Asks before acting. Click to allow every request without asking.",
		})
		return ui.row { gap = if props.compact then "none" else "small", align = "center", wrap = true, table.unpack(children) }
	end,
}
