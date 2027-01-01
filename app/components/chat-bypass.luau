-- How a chat stops asking before each thing its agent does: what `agent-chat`
-- and `chat-waiting` share. `chat_bypass {}` gives the functions, and
-- `chat_bypass { note = true, mode }` the note beside the chat's settings that
-- says where that is, the first time an agent asks.

type Props = {
	note: boolean?,
	mode: string?,
}

local chat_picks: any = use "chat-picks" {}

-- Kept across launches, and heard by every chat: the user met a request that
-- the asking could be turned off for, so no note shows any more.
local TOPIC = "chat/bypass-known"

-- What turns the asking off in the chat that `view` shows, `{ msg, name? }`:
-- its agent's mode that never asks, by name, else auto-accept. Either also
-- answers what waits. Nil where it is off already.
local function offer(view: any): any
	if view == nil or view.read_only or view.auto_accept then
		return nil
	end
	local mode = view.mode
	if mode == nil then
		return { msg = { auto_accept = true } }
	elseif mode.free then
		return nil
	end
	for _, choice in mode.choices or {} do
		if choice.free then
			return { msg = { [chat_picks.event(mode, true)] = choice.id }, name = choice.name }
		end
	end
	return { msg = { auto_accept = true } }
end

-- Whether what `bypass` turns on answers `permission` too, going by the kinds
-- of its options: a mode only ever allows once, auto-accept also for good.
-- Kind "other" is an answer only the user may give.
local function answers(bypass: any, permission: any): boolean
	for _, option in permission.options or {} do
		if option.kind == "allow_once" or (option.kind == "allow_always" and bypass.msg.auto_accept) then
			return true
		end
	end
	return false
end

-- What to offer beside the answers to `permission`. Nothing for a guest's
-- prompt or a question with choices, which only the user answers, nor where
-- the answers pick a mode themselves, as those to a plan do.
local function beside(view: any, permission: any): any
	if permission == nil or permission.guest or permission.question or permission.picks_mode then
		return nil
	end
	local bypass = offer(view)
	return if bypass and answers(bypass, permission) then bypass else nil
end

-- Whether the note shows: an agent asks, and the user never met that.
local function notes(view: any, known: boolean?): boolean
	return not known and view ~= nil and beside(view, (view.permissions or {})[1]) ~= nil
end

-- Notes in `state.bypass_known` that the user answered a request with an
-- `offered` bypass, changed whether the agent asks or closed the note, and
-- tells the other chats. Any other answer, as to a question with choices or a
-- plan, says nothing: the note never showed there, and is still to come. True
-- for the other chats' news and the note's ×.
local function hears(state: any, msg: any, sends: { any }): boolean
	if type(msg) ~= "table" then
		return false
	elseif msg.topic == TOPIC then
		state.bypass_known = msg.value == true
		return true
	end
	local met = (msg.answer ~= nil and msg.offered == true) or msg.auto_accept ~= nil or msg.bypass_known == true or chat_picks.picks_mode(msg)
	if met and not state.bypass_known then
		state.bypass_known = true
		table.insert(sends, { to = `topic:{TOPIC}`, msg = true })
	end
	return msg.bypass_known == true
end

local all = { beside = beside, notes = notes, hears = hears }

return component {
	title = "Chat Bypass",
	category = "Data",
	icon = "zap",
	description = "The functions that say how a chat stops asking before each thing its agent does, and the note beside its settings that says where, the first time an agent asks.",
	when = "Inside `agent-chat` and `chat-waiting` only, or a chat of your own with a card for its agent's questions.",
	props = {
		["note"] = "draws the note rather than returning the functions; its × sends `{ bypass_known = true }`",
		["mode"] = "the name of the mode that asks; unset where the agent has none",
	},
	styles = {
		[".chat-bypass-note"] = { color = "accent", padding = { 2, 5 } },
		[".chat-bypass-close"] = { color = "muted-foreground", radius = 6, padding = 3 },
		[".chat-bypass-close:hover"] = { background = "list-hover", color = "foreground" },
	},
	example = { note = true, mode = "Default" },

	build = function(props: Props): any
		if not props.note then
			return all
		end
		return ui.row {
			class = "chat-bypass-note",
			gap = "small",
			align = "center",
			ui.icon { name = "arrow-left", size = "small" },
			ui.text { `{props.mode or "This chat"} asks first. You can change that here.`, size = "small", wrap = true },
			ui.row {
				class = "chat-bypass-close",
				shrink = false,
				msg = { bypass_known = true },
				tooltip = "Don't show this again",
				ui.icon { name = "close", size = "small" },
			},
		}
	end,
}
