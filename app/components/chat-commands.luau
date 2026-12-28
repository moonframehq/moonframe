-- What a message box offers as it is typed in: the agent's slash commands
-- that complete `/word`, and what `!` does. `chat_commands {}` gives the
-- functions.

local menu = use "menu"

-- The most commands listed; the menu scrolls.
local MOST = 50
-- A hint longer than this takes the description's line instead.
local HINT = 24

-- The commands that complete what is typed, when it is `/word`: those that
-- start with it first, then those that hold it. A running chat has its
-- agent's own; `offered` are what the agent offered as it last ran.
local function found(draft: string, view: any, offered: { any }?): { any }
	local typed = string.match(draft, "^/([^%s/]*)$")
	local commands = if view then view.commands else offered
	if typed == nil or commands == nil then
		return {}
	end
	local wanted = string.lower(typed)
	local first: { any } = {}
	local rest: { any } = {}
	for _, command in commands do
		local name = string.lower(command.name)
		if string.sub(name, 1, #wanted) == wanted then
			table.insert(first, command)
		elseif string.find(name, wanted, 1, true) then
			table.insert(rest, command)
		end
	end
	for _, command in rest do
		table.insert(first, command)
	end
	while #first > MOST do
		table.remove(first)
	end
	return first
end

-- The keys of the message box while the menu shows.
local function keys(commands: { any }, pick: number): { [string]: any }
	local chosen = { complete_with = commands[math.clamp(pick, 1, #commands)].name }
	return {
		up = "complete-up",
		down = { complete_down = #commands },
		tab = chosen,
		enter = chosen,
		escape = "complete-close",
	}
end

local function first_line(text: string?): string?
	local line = string.match(text or "", "[^\n]+")
	return line
end

-- The menu of `commands` over `box`: each one's name and what it takes, and
-- under them what it does, both cut to the menu's width.
local function popover(commands: { any }, pick: number, open: boolean, box: any): any
	local items: { any } = {}
	for _, command in commands do
		local hint: string? = command.hint
		local short = hint ~= nil and hint ~= "" and #hint <= HINT
		table.insert(items, {
			id = command.name,
			label = "/" .. command.name,
			detail = if short then hint else nil,
			subtitle = first_line(command.description) or first_line(hint),
		})
	end
	local highlighted = math.clamp(pick, 1, math.max(#items, 1))
	return ui.popover {
		open = open,
		dismiss = "complete-close",
		side = "top",
		align = "start",
		width = 460,
		anchor_clicks = true,
		content = menu { items = items, highlighted = highlighted, event = "complete_with", max_height = 320 },
		box,
	}
end

-- What to say under a draft that starts with `!`, where the app runs them.
local function bang(draft: string, runs: boolean?): any
	if not runs or string.sub(draft, 1, 1) ~= "!" then
		return nil
	end
	return ui.text { "Runs in this chat's folder, without asking the agent", size = "small", tone = "muted" }
end

local all = {
	bang = bang,
	found = found,
	keys = keys,
	popover = popover,
}

return component {
	title = "Chat Commands",
	category = "Data",
	icon = "slash",
	description = "The functions behind a chat's message box: the agent's slash commands that complete `/word`, their menu and keys, and the line that says what `!` does.",
	when = "Inside `agent-chat` only, or a message box of your own on the `chat` provider.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Completes a chat's commands", tone = "muted" } else all
	end,
}
