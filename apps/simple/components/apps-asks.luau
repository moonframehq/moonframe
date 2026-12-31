-- What Simple's shell does for its Apps page (components/apps-page): opens it,
-- leaves it, and puts the idea picked there in a chat's message box. Only the
-- user sends it.
--
-- The page takes the place of Earlier Chats, so the shell's `history` is true
-- for both, and `place` says which: one of `PLACES` is the page's.
--
-- `apps_asks { data = true }` gives the functions.

type Sends = { any }
type Shell = {
	fresh: (state: any) -> (),
	-- Shows a chat, or a saved UI beside a new one.
	open: (state: any, chat: any, wake: boolean) -> Sends,
	saved: (state: any, id: string) -> Sends,
	-- Opens Earlier Chats, or this page at a place of its own.
	history: (state: any, place: string?) -> Sends,
	close: (state: any) -> Sends?,
	-- Closes it, and wakes the chat that was behind.
	leave: (state: any) -> Sends?,
}

local PLACES: { [string]: boolean } = { apps = true, examples = true, improve = true, new = true, saved = true }
-- What opens it, and where.
local OPENS: { [string]: string } = { apps = "apps", examples = "examples", ["show-saved"] = "saved" }
local PAGE = "apps-page#apps"

local function shown(state: any): boolean
	return state.history == true and PLACES[state.place or ""] == true
end

-- The place to reopen on: Earlier Chats goes back to its usual one.
local function kept(state: any): string?
	return if shown(state) then state.place else nil
end

local function hears(state: any, msg: any): boolean
	if type(msg) == "table" then
		return msg.apps ~= nil or msg.recipe ~= nil or msg.improve ~= nil or msg.apps_place ~= nil or (msg.activity == false and shown(state))
	end
	return OPENS[msg] ~= nil or (shown(state) and (msg == "find" or msg == "history" or msg == "show-chats" or msg == "leave-apps"))
end

local function suggest(state: any, seat: number, text: string)
	local last = state.suggested
	state.suggested = { n = (if last then last.n else 0) + 1, seat = seat, text = text, by = "App ideas" }
end

local function hear(state: any, msg: any, shell: Shell): Sends?
	if type(msg) ~= "table" or msg.apps then
		local place = if type(msg) == "table" then msg.apps else OPENS[msg]
		if place and shown(state) then
			state.place = place
			return { { to = PAGE, msg = { go = place } } }
		elseif place then
			return shell.history(state, place)
		elseif msg == "find" then
			return { { to = PAGE, msg = "find" } }
		elseif msg == "leave-apps" then
			return shell.leave(state)
		end
		return shell.history(state)
	elseif msg.apps_place then
		-- Where the page is now, to come back to.
		state.place = if shown(state) and PLACES[msg.apps_place] then msg.apps_place else state.place
		return nil
	elseif msg.recipe then
		shell.fresh(state)
		suggest(state, state.last + 1, msg.recipe)
		return shell.close(state)
	elseif msg.improve then
		local ask = msg.improve
		if ask.chat then
			local sends = shell.open(state, ask.chat, true)
			suggest(state, state.current, ask.text)
			return sends
		end
		local sends = shell.saved(state, ask.saved)
		suggest(state, state.last + 1, ask.text)
		return sends
	end
	return shell.leave(state)
end

local all = { shown = shown, kept = kept, hears = hears, hear = hear, PAGE = PAGE }

return component {
	title = "Apps Asks",
	category = "Simple",
	icon = "blocks",
	description = "Opens and leaves Simple's Apps page, and puts an idea picked there in a chat's box; it draws nothing.",
	when = "Simple's shell only.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "What the Apps page asks for", tone = "muted" }
	end,
}
