-- Opens a chat someone sent, a `.simple` file: the user picks it, reads who
-- it says it is from and what is in it, and only then is it kept.

local dialog = use "dialog"
local attachment: any = use "workflow-attachment" {}

type State = {
	-- The file picked, and what the `chat` provider says is in it.
	path: string?,
	about: any,
	busy: boolean,
	waiting_pick: boolean,
	problem: string?,
	review: boolean?, imported: boolean?, importing: boolean?,
}

local function plural(count: number, one: string): string
	return if count == 1 then `1 {one}` else `{count} {one}s`
end

return component(attachment.private {
	title = "Open Copy",
	category = "Simple",
	icon = "folder-open",
	guarded = true,
	description = "Opens a chat someone sent: picks the file, says who it says it is from and what is in it, and asks before it is kept.",
	when = "Simple's shell only. Send it `pick`; the shell hears `{ opened = <id> }`.",
	props = {},
	example = {},

	init = function(): State
		return { busy = false, waiting_pick = false }
	end,

	update = function(state: State, msg: any): (State?, { any }?)
		if type(msg) == "table" and msg.workflow_reply == "receive" and state.importing then
			state.importing, state.problem = nil, msg.error
			state.imported = msg.data and msg.data.saved
			return state, nil
		elseif state.importing then
			return nil, nil
		elseif msg == "review" and state.about and state.about.attachment then
			state.review = not state.review
			return state, nil
		elseif msg == "import-workflow" and state.review and not state.imported and state.about and not state.busy then
			state.importing = true
			return state, { { to = "provider:chat", msg = { workflow = { op = "receive", text = state.about.attachment } } } }
		elseif msg == "pick" then
			state.waiting_pick = true
			return state, { { to = "app:pick", msg = { kind = "open", types = { "simple" }, prompt = "Open", reply = { picked = true } } } }
		elseif msg == "cancel" then
			return { busy = false, waiting_pick = false }, nil
		elseif msg == "open" then
			if state.busy or not state.about then
				return nil, nil
			end
			state.busy = true
			return state, { { to = "provider:chat", msg = { open_copy = state.path } } }
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.picked then
			if not state.waiting_pick then
				return nil, nil
			end
			state.waiting_pick = false
			if msg.paths then
				local path: string = msg.paths[1]
				state.path = path
				state.review, state.imported = nil, nil
				state.about = nil
				state.problem = nil
				state.busy = true
				return state, { { to = "provider:chat", msg = { read_copy = path, id = path } } }
			end
		elseif msg.action == "read_copy" then
			-- One given up on, or another picked since.
			if msg.reply ~= state.path then
				return nil, nil
			end
			state.busy = false
			state.problem = if msg.ok then nil else msg.error or "It could not be read."
			state.about = if msg.ok then msg else nil
			return state, nil
		elseif msg.action == "open_copy" then
			if not state.busy then
				return nil, nil
			end
			if msg.ok then
				return { busy = false, waiting_pick = false }, { { to = "parent", msg = { opened = msg.copy } } }
			end
			state.busy = false
			state.problem = msg.error or "It could not be opened."
			return state, nil
		end
		return nil, nil
	end,

	build = function(_: any, state: State, app: any)
		local about = state.about
		local title = if about then `Open “{if about.title == "" then "A chat" else about.title}”?` elseif state.problem then "This copy can't be opened" else "Reading the copy…"
		return dialog {
			open = state.path ~= nil,
			dismiss = "cancel",
			title = title,
			size = "small",
			width = if state.review then 560 else 420,
			height = if state.review then math.clamp(((app and app.window.height) or 560) - 180, 160, 490)
				elseif about and about.purpose and #about.purpose > 120 then math.clamp(((app and app.window.height) or 560) - 180, 160, 360) else nil,
			hint = false,
			plain = true,
			close = false,
			submit = if about then "open" else nil,
			buttons = {
				{ label = if state.problem and not about then "Close" else "Cancel", msg = "cancel", variant = "ghost" },
				about and { label = "Open", msg = "open", variant = "primary", disabled = state.busy } or nil,
			},
			if about and about.purpose then ui.text { `Sender’s description — {about.purpose}`, wrap = true } else nil,
			about and ui.text { if about.from then `It says it is from {about.from}. Anyone could have written that name.` else "It doesn't say who it is from.", wrap = true },
			about and ui.text {
				if about.window and about.messages == 0
					then "A UI without a conversation. It can’t see your chats or files, or open pages."
					else `{plural(about.messages, "message")}{if about.window then " and a window. The window can't see your chats or files, or open pages." else ", and no window."}`,
				size = "small",
				tone = "muted",
				wrap = true,
			},
			if about and about.attachment and not state.busy then attachment.receiver(state, app and app.window.platform ~= "windows") else nil,
			state.problem and ui.text { state.problem, size = "small", tone = "danger", wrap = true },
		}
	end,
})
