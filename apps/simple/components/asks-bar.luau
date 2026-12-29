-- Over the message box: what another chat's agent asks, so the user can
-- answer it without leaving the chat they are in. One at a time, the oldest
-- chat first, with `›` to the next.
--
-- What can be answered here and what only opens its chat is components/
-- ask-answers' to say. It draws what the shell reads of `app.chat`.

local ask_answers = use "ask-answers"
local progress_question = use "progress-question"

type Props = {
	questions: any?,
	id: string?,
	-- A preview's stand-in for the app's own.
	app: any?,
	-- The chat shown, whose questions are in its own view.
	current: string?,
}

type State = { at: number, helper: number? }

type Asked = { chat: any, permission: any }

local function waiting(props: Props, app: any): { Asked }
	local found: { Asked } = {}
	local shared = props.app or app
	local service = shared and shared.chat
	for _, chat in (service and service.chats) or {} do
		local permissions = chat.view and chat.view.permissions
		if chat.owner == "shell" and chat.id ~= props.current and chat.waiting and permissions and permissions[1] then
			table.insert(found, { chat = chat, permission = permissions[1] })
		end
	end
	return found
end

-- A helper reply must never replace a permission as the user pages through it.
local function permission_bar(found: { Asked }, index: number): Element
	local total = #found
	local at = ((index - 1) % total) + 1
	local asked = found[at]
	local chat, permission = asked.chat, asked.permission
	local title = (chat.view and chat.view.title) or "A chat"
	local said: string = (if permission.question then permission.question.text else permission.title) or ""
	if permission.guest then
		said = `{permission.guest}: {permission.guest_text or said}`
	end
	local children: { any } = {
		ui.column {
			grow = true,
			gap = "none",
			ui.text { if permission.question then `{title} asks` else `{title} would like to`, size = "small", tone = "muted", truncate = true },
			ui.text { said, size = "small", weight = "medium", truncate = true, tooltip = said },
		},
	}
	for _, button in ask_answers { chat = chat.id, permission = permission } :: any do
		table.insert(children, button)
	end
	table.insert(children, ui.button {
		"Open",
		small = true,
		variant = "ghost",
		to = "shell",
		msg = { open = { chat = chat.id, cwd = chat.cwd, title = title } },
	})
	if total > 1 then
		table.insert(children, ui.text { `{at} of {total}`, size = "small", tone = "muted" })
		table.insert(children, ui.button { icon = "chevron-right", small = true, variant = "ghost", tooltip = "The next one", msg = "next" })
	end
	return ui.row {
		class = "asks-bar",
		align = "center",
		key = `asks-{chat.id}-{permission.id}`,
		ui.row { width = 8, shrink = false, justify = "center", ui.row { width = 6, height = 6, style = { radius = 3, background = "danger" } } },
		table.unpack(children),
	}
end

return component {
	description = "What another chat's agent asks, over the message box, answered there or opened",
	when = "In Simple's chat, so a question elsewhere waits neither for a visit nor in silence. The chat's own questions are its `chat-waiting`.",
	props = {
		["id"] = "an id for this bar",
		["app"] = "for a preview: stands in for `app`, the chats and what each asks. A real one reads its own: given here, every chat is copied for each word an agent writes",
		["questions"] = "decisions in other chats",
		["current"] = "the chat shown, left out",
	},
	example = {
		app = {
			chat = {
				chats = {
					{
						id = "a",
						owner = "shell",
						cwd = "/mods/window-3",
						waiting = true,
						view = {
							title = "Lisbon road trip",
							permissions = {
								{ id = 1, title = "Stay two nights in Porto?", options = {}, question = { text = "Stay two nights in Porto, or drive on to Braga?", options = { { label = "Porto" }, { label = "Braga" } } } },
							},
						},
					},
				},
			},
		},
	},

	styles = {
		[".asks-bar"] = { padding = { 6, 6, 6, 10 }, gap = 8, radius = 8, background = "warning/10", border = true, border_color = "warning/40" },
	},

	init = function(previous: State?)
		return previous or { at = 1 }
	end,

	update = function(state: State, msg: any)
		if msg == "next-helper" then
			state.helper = (state.helper or 1) + 1
			return state
		elseif msg == "next" then
			state.at += 1
			return state
		end
		return nil
	end,

	build = function(props: Props, state: State, app: any)
		local found = waiting(props, app)
		local questions = props.questions or {}
		if #questions == 0 then
			return if #found > 0 then permission_bar(found, state.at) else ui.text { "", size = "small" }
		end
		local index = ((state.helper or 1) - 1) % #questions + 1
		return ui.column {
			gap = "small",
			#found > 0 and permission_bar(found, state.at),
			ui.row {
				align = "center", gap = "small",
				ui.column { grow = true, width = 0, progress_question { question = questions[index] } },
				#questions > 1 and ui.button { "Next helper", small = true, variant = "ghost", msg = "next-helper" },
			},
		}
	end,
}
