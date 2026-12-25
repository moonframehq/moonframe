-- What Simple keeps drawn beside its chat and mostly out of sight: what opens
-- a copy, what asks for room, and what tells the shell that
-- something changed.

local history_watch = use "history-watch"
local make_room = use "make-room"
local open_copy = use "open-copy"
local quick_chat = use "quick-chat"
local room_check = use "room-check"
local state_keeper = use "state-keeper"
local went_back = use "went-back"

type Props = {
	service: any,
	hidden: boolean?,
	fresh: boolean?,
	begin: boolean?,
	tight: boolean,
	keeper: { id: string, chat: string, mod: string, version: string }?,
	back: { title: string, replaced: string }?,
	asked: { id: string, width: number, height: number }?,
	tabs: { id: string, width: number, height: number }?,
}

return component {
	title = "Simple Helpers",
	category = "Simple",
	icon = "wrench",
	description = "The parts of Simple that show only when asked for: opening a copy, asking for room, going back a version, and a new chat from any app.",
	when = "Simple's shell only: it hears what those send, `new`, `begun` and `{ stale_favorites = true }`.",
	props = {
		["service"] = "`app.chat`",
		["hidden"] = "`app.window.hidden`",
		["fresh"] = "a new chat shows, which offers favorites",
		["begin"] = "a new chat waits to be asked something as it is drawn",
		["tight"] = "the chat has no room for a window beside it",
		["keeper"] = "the chat's window, to keep the state of with its version",
		["back"] = "the version its window went back to, while that can be undone",
		["asked"] = "the room an agent asked for",
		["tabs"] = "the room a chat's first tab needs",
	},
	example = { service = {}, tight = false },

	build = function(props: Props)
		local service = props.service
		local history = service and service.history
		return ui.column {
			shrink = false,
			gap = "none",
			props.keeper and state_keeper(props.keeper),
			props.back and went_back(props.back),
			open_copy { id = "open" },
			-- A few ids, taken in turn: each is kept as saved state.
			props.fresh and history and history.revision and history_watch { id = `favorites-{history.revision % 97}`, msg = { stale_favorites = true } },
			props.begin and history_watch { id = "begin", msg = "begun" },
			room_check { id = "room", tight = props.tight },
			props.asked and make_room(props.asked),
			service and service.menu_bar and quick_chat { id = "menu-bar", hidden = props.hidden },
			-- An id for each shortcut, as it is asked for once; not with the
			-- signs an id can't have.
			service and service.new_chat_keys and quick_chat { id = "keys-" .. string.gsub(service.new_chat_keys, "[^%w%-]", string.byte :: any), keys = service.new_chat_keys, hidden = props.hidden },
			props.tabs and make_room(props.tabs),
		}
	end,
}
