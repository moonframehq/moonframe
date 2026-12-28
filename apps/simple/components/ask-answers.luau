-- The buttons that answer what a chat's agent asks from outside that chat:
-- over another chat's message box (asks-bar) and in the command palette
-- (simple-palette). None when only the chat itself can.
--
-- A question with a few choices is answered so; a request to act, only while
-- its title is all it says and short enough to read whole (as `chat-waiting`
-- asks before allowing a long one), and only once: "always" waits for the chat
-- itself. A request whose call says more, or a guest's prompt, has none.
-- Whoever draws them shows the request's title whole beside them. They answer
-- the `chat` provider as the chat's own view does.

type Props = { chat: string?, permission: any }

-- A request to act is allowed only up to this many bytes.
local SHORT = 200
-- Choices a question may have.
local CHOICES = 3

return component {
	title = "Ask Answers",
	category = "Simple",
	icon = "shield",
	description = "The buttons that answer what a chat's agent asks from outside that chat, or none when it has to be read there.",
	when = "Simple's `asks-bar` and `simple-palette` only. It returns a list of buttons, which send `{ answer = chat, permission, option | answers }` to the chat provider.",
	props = {
		["chat"] = "the id of the chat that asks",
		["permission"] = "one of its view's `permissions`",
	},
	example = {},

	build = function(props: Props): any
		local permission = props.permission
		if not permission then
			return ui.row {}
		end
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
					msg = { answer = props.chat, permission = permission.id, answers = { option.label } },
				})
			end
			return out
		end
		-- What it runs may be in the call's own title, which is not shown: such a
		-- request, a long one and a guest's are allowed in the chat.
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
					msg = { answer = props.chat, permission = permission.id, option = option.id },
				})
			end
		end
		return out
	end,
}
