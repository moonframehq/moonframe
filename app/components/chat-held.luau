-- What `agent-chat` does with a prompt sent before it is known which agent a
-- new chat starts: `chat_held {}` gives the functions. `state.undecided` is
-- true while the draft waits to go out, or the words spoken beside a draft
-- that is still being written, which stays.

type Send = (text: string, typed: boolean?) -> { any }

-- Puts `words` after the draft, for the user to send: they did not type them.
local function put(state: any, words: string)
	state.draft = if state.draft == "" then words else `{state.draft}\n{words}`
	state.borrowed = true
end

-- Has the draft `text` wait, behind words that were spoken already.
local function hold(state: any, text: string, typed: boolean?): { any }
	local spoken = if type(state.undecided) == "string" then state.undecided else nil
	state.draft = if spoken then `{spoken}\n{text}` else text
	state.borrowed = (spoken ~= nil or not typed) or nil
	state.undecided = true
	return {}
end

-- Sends `words`, never as typed, which alone may run a command; what is being
-- written stays, with its files. `waits` while the agent is not known.
local function speak(state: any, words: string, waits: boolean, send: Send): { any }
	local draft, from, borrowed, files = state.draft, state.from, state.borrowed, state.files
	local writing, before = string.find(draft, "%S") ~= nil, state.undecided
	if waits and before ~= true and (writing or before) then
		state.undecided = if before then `{before}\n{words}` else words
		return {}
	end
	state.files = if writing then {} else files
	local sends = send(words)
	state.from = from
	state.files = if writing then files else state.files
	state.draft, state.borrowed = draft, borrowed
	if #sends == 0 then
		put(state, words)
	end
	return sends
end

-- The agent is known: what waited goes out. It was for a `new` chat, so one
-- opened since does not get it.
local function decided(state: any, new: boolean, send: Send): { any }
	local waited = state.undecided
	state.undecided = nil
	if type(waited) == "string" then
		if new then
			return speak(state, waited, false, send)
		end
		put(state, waited)
		return {}
	end
	return if waited and new then send(state.draft, not (state.from or state.borrowed)) else {}
end

-- The app quit meanwhile: what waited is a draft again.
local function restored(state: any)
	if type(state.undecided) == "string" then
		put(state, state.undecided)
	end
	state.undecided = nil
end

-- The draft was emptied or sent, so it does not wait; spoken words still do.
local function gone(state: any)
	state.undecided = if state.undecided == true then nil else state.undecided
end

local all = {
	decided = decided,
	gone = gone,
	hold = hold,
	restored = restored,
	speak = speak,
}

return component {
	title = "Chat Held",
	category = "Data",
	icon = "hourglass",
	description = "The functions that keep a prompt sent before its agent is known, and words spoken beside a draft, until `chat-decided` says it is; it draws nothing.",
	when = "Inside `agent-chat` only, or a composer of your own that draws `chat-decided`.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Keeps a prompt until its agent is known", tone = "muted" } else all
	end,
}
