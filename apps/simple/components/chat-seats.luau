-- Which number the next new chat gets. What is typed for a new chat is kept
-- under its number, so a question asked in a chat of its own ("What's new")
-- leaves that number to the draft, and the next new chat has it again.
--
-- The shell's `last` stays the number before the one a new chat shows under:
-- everything else reads `last + 1`.

type Seats = {
	-- The number a draft waits under, while a later one was given away.
	kept: number?,
	-- The highest number given away since.
	top: number,
	-- The new chat that shows is the question's, not the draft's.
	asking: boolean?,
	-- The number of the last question.
	question: number?,
}
type State = { last: number, seats: Seats?, home: boolean?, history: boolean, begin: string?, aside: string? }

local function seats_of(state: State): Seats
	local seats: Seats = state.seats or { top = 0 }
	state.seats = seats
	return seats
end

-- Goes back to the draft: the question's number is not used again.
local function leave(state: State)
	local seats = seats_of(state)
	if not seats.asking or not seats.kept then
		return
	end
	seats.top = math.max(seats.top, state.last + 1)
	state.last, seats.asking = seats.kept - 1, nil
end

-- The new chat to show is for a question.
local function ask(state: State, workflow: boolean?)
	leave(state)
	local seats = seats_of(state)
	local kept = seats.kept or state.last + 1
	seats.kept, seats.asking = kept, true
	state.last = math.max(seats.top, kept)
	seats.question = if workflow then nil else state.last + 1
end

-- The chat `n` started. Whether it was the question's.
local function started(state: State, n: number): boolean
	leave(state)
	local seats = seats_of(state)
	if seats.kept and seats.kept ~= n then
		seats.top = math.max(seats.top, n)
	else
		state.last, seats.kept = math.max(state.last, seats.top, n), nil
	end
	return seats.question == n
end

-- A number for a chat that has none here.
local function take(state: State): number
	local seats = seats_of(state)
	if not seats.kept then
		state.last += 1
		return state.last
	end
	seats.top = math.max(seats.top, seats.kept, state.last + 1) + 1
	return seats.top
end

-- The next new chat starts empty, whatever was typed for one.
local function skip(state: State)
	local seats = seats_of(state)
	state.last = math.max(state.last, seats.top, seats.kept or 0) + 1
	seats.kept, seats.asking = nil, nil
end

-- Shows a new chat to be asked `start_from` as it is first drawn. With an
-- `aside`, a note for its agent alone, what is typed for a new chat stays there.
local function begin(state: State, msg: { start_from: string, aside: string? }, fresh: (any) -> ())
	state.history = false
	-- Asked already, and still waiting for its chat.
	if state.aside and msg.aside then
		return
	end
	local home = state.home
	fresh(state)
	if msg.aside then
		ask(state)
	elseif home then
		-- Never send the launcher's draft attachments with a Home request.
		skip(state)
	end
	state.begin, state.aside = msg.start_from, msg.aside
end

return component {
	title = "Chat Seats",
	category = "Simple",
	icon = "hash",
	description = "Which number Simple's next new chat gets, so that a draft outlives a question asked beside it, as functions; it draws nothing.",
	when = "Simple's shell only.",
	props = {
		["data"] = "true for the functions, as the shell takes them",
	},
	example = {},

	build = function(props: { data: boolean? }): any
		if not props.data then
			return ui.text { "Numbers new chats", tone = "muted" }
		end
		return { reserve = function(state: State) ask(state, true) end, begin = begin, leave = leave, skip = skip, started = started, take = take }
	end,
}
