-- Separate opt-in example UI for the host-scoped typed desktop shelf.
-- Keeps Cabinet's path shelf and Player's native drop target untouched.

local typed_shelf = use "typed-shelf"

type PendingChoice = {
	item: string,
	command: string,
	candidates: { any },
}

type State = {
	next_req: number,
	pending_choice: PendingChoice?,
	status_text: string?,
	status_tone: ("muted" | "success" | "warning" | "danger")?,
}

local function next_request(state: State): string
	state.next_req += 1
	return "shelf-" .. tostring(state.next_req)
end

local function handle_reply(state: State, reply: any)
	local status = reply.status
	if status == "choose" and type(reply.candidates) == "table" then
		state.pending_choice = {
			item = tostring(reply.item or ""),
			command = tostring(reply.command or "audio.play-object"),
			candidates = reply.candidates,
		}
		state.status_text = nil
		state.status_tone = "muted"
	elseif status == "completed" or status == "running" or status == "accepted" then
		state.pending_choice = nil
		state.status_text = if status == "completed" then "Recording delivered." else "Sending recording…"
		state.status_tone = "success"
	elseif status == "exported" then
		state.status_text = `Exported {tostring(reply.suggested_name or "")} ({tostring(reply.media_type or "")}, {tostring(reply.bytes or 0)} bytes)`
		state.status_tone = "success"
	elseif status == "relinked" then
		state.status_text = `Relinked item to revision {tostring(reply.revision or "")}.`
		state.status_tone = "success"
	elseif status == "removed" then
		state.pending_choice = nil
		state.status_text = "Removed from the shelf."
		state.status_tone = "muted"
	elseif status == "revoked" then
		state.pending_choice = nil
		state.status_text = "Sharing stopped."
		state.status_tone = "warning"
	elseif status == "preference_saved" then
		state.status_text = "Default player saved."
		state.status_tone = "muted"
	elseif status == "preference_cleared" then
		state.status_text = "You’ll choose a player each time."
		state.status_tone = "muted"
	else
		state.pending_choice = nil
		state.status_text = `Refused: {tostring(reply.code or status or "error")}`
		state.status_tone = "danger"
	end
end

return mod<<State>> {
	about = {
		version = "0.1",
		description = "Opt-in UI for the host-scoped typed desktop shelf and explicit player choice.",
	},
	window = { size = { width = 720, height = 400 } },

	init = function(): State
		return { next_req = 0 }
	end,

	update = function(state: State, msg: any)
		if type(msg) ~= "table" then return end
		if type(msg.shelf_reply) == "table" then
			handle_reply(state, msg.shelf_reply)
			return
		end
		local action = msg.shelf_action
		if type(action) ~= "string" then return end
		if action == "dismiss_chooser" then
			state.pending_choice = nil
			return
		end
		local request = next_request(state)
		if action == "choose_play" then
			return state, {
				{
					to = "provider:desktop_shelf",
					msg = {
						action = "choose_play",
						request = request,
						item = msg.item,
						command = "audio.play-object",
					},
				},
			}
		elseif action == "pick_player" then
			state.pending_choice = nil
			return state, {
				{
					to = "provider:desktop_shelf",
					msg = {
						action = "pick_player",
						request = request,
						item = msg.item,
						command = msg.command or "audio.play-object",
						app = msg.app,
						instance = msg.instance,
						generation = msg.generation,
					},
				},
			}
		elseif action == "set_preference" then
			return state, {
				{
					to = "provider:desktop_shelf",
					msg = {
						action = "set_preference",
						request = request,
						app = msg.app,
						kind = "audio",
						representation = "audio/wav",
						command = "audio.play-object",
					},
				},
			}
		elseif action == "clear_preference" then
			return state, {
				{
					to = "provider:desktop_shelf",
					msg = {
						action = "clear_preference",
						request = request,
						kind = "audio",
						representation = "audio/wav",
						command = "audio.play-object",
					},
				},
			}
		elseif action == "remove" or action == "revoke" or action == "relink" then
			return state, {
				{
					to = "provider:desktop_shelf",
					msg = {
						action = action,
						request = request,
						item = msg.item,
					},
				},
			}
		elseif action == "export_foreign" then
			return state, {
				{
					to = "provider:desktop_shelf",
					msg = {
						action = "export_foreign",
						request = request,
						item = msg.item,
						media_type = msg.media_type or "audio/wav",
					},
				},
			}
		end
	end,

	view = function(state: State, app)
		local shelf = app.desktop_shelf
		local available = type(shelf) == "table" and shelf.available == true
		return ui.column {
			grow = true,
			surface = "background",
			typed_shelf {
				available = available,
				items = if available and type(shelf.items) == "table" then shelf.items else {},
				players = if available and type(shelf.players) == "table" then shelf.players else {},
				preference = if available then shelf.preference else nil,
				pending_choice = state.pending_choice,
				status_text = state.status_text,
				status_tone = state.status_tone,
			},
		}
	end,
}
