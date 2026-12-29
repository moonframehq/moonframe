-- Over the message box: what another chat's agent asks, so the user can
-- answer it without leaving the chat they are in. One at a time, the oldest
-- chat first, with `›` to the next.
--
-- A question with a few choices is answered here; a request to act, only
-- while its title is all it says and short enough to read whole (as
-- `chat-waiting` asks before allowing a long one), and only once: "always"
-- waits for the chat itself. Anything else, such as a request whose call
-- says more, or a guest's prompt, has only Open. It draws what the
-- shell reads of `app.chat`, and answers the `chat` provider as the chat's
-- own view does: `{ answer = chat, permission, option | answers }`.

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

-- A request to act is allowed here only up to this many bytes.
local SHORT = 200
-- Choices a question may have to be answered here.
local CHOICES = 3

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

-- The buttons that answer it here, none when only its chat can.
local function answers(asked: Asked): { Element }
	local chat, permission = asked.chat, asked.permission
	local out: { Element } = {}
	local question = permission.question
	if question then
		local options = question.options or {}
		if question.multiple or #options == 0 or #options > CHOICES then
			return out
		end
		for _, option in options do
			table.insert(out, ui.button {
				option.label,
				small = true,
				variant = "outline",
				tooltip = option.description,
				to = "provider:chat",
				msg = { answer = chat.id, permission = permission.id, answers = { option.label } },
			})
		end
		return out
	end
	-- What it runs may be in the call's own title, which the bar does not
	-- show: such a request, a long one and a guest's are allowed in the chat.
	local title = permission.title or ""
	if permission.guest or #title > SHORT or (permission.tool ~= nil and permission.tool ~= title) then
		return out
	end
	for _, option in permission.options or {} do
		if option.kind == "allow_once" or option.kind == "reject_once" then
			table.insert(out, ui.button {
				option.name,
				small = true,
				variant = if option.allows then "outline" else "ghost",
				to = "provider:chat",
				msg = { answer = chat.id, permission = permission.id, option = option.id },
			})
		end
	end
	return out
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
	for _, button in answers(asked) do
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
