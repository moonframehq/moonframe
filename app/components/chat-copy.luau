-- A chat message with a Copy button under it, on the message's side of the
-- chat, shown while the pointer is on the message. Its room is always kept,
-- so nothing moves as the pointer crosses a conversation. The host copies the
-- text itself; the mod only keeps which message was copied last, for the check.

type Props = {
	text: string?,
	key: string?,
	mine: boolean?,
	branch: string?,
	pending: boolean?,
	copied: boolean?,
	to: string?,
	[number]: any,
}

return component {
	title = "Chat Copy",
	category = "Data",
	icon = "copy",
	description = "A chat message with a button under it that copies its whole text, shown while the pointer is on the message; it turns into a check once copied.",
	when = "Around a message of a chat of your own, the user's or the agent's; `agent-chat` has it already. For a command, a link or a path to copy use `copy-field`; for reply, edit and reactions on a message use `message-actions`.",
	props = {
		["text"] = "what the button copies, as written (an answer's markdown); no button without it",
		["key"] = "the message's key, so it stays in place as others arrive, and the `copied` of what it sends",
		["branch"] = "chat offering a fork from this prompt, sent to the parent",
		["mine"] = "the user's own message: the button goes to the right",
		["pending"] = "the message is still being written: its room is kept, without a button",
		["copied"] = "show the check (the mod sets it from the message it hears)",
		["to"] = "mod to send its message to, if not the drawing one",
		["[children]"] = "the message, one element, such as a `chat-prompt` or a `chat-markdown`",
	},
	styles = {
		-- The button's room, under the message.
		[".chat-copy"] = { padding = { bottom = 20 } },
		[".chat-copy-bar"] = { opacity = 0 },
		[".chat-copy:hover .chat-copy-bar"] = { opacity = 1 },
		[".chat-copy-button"] = { width = 20, height = 20, radius = 5, background = "#00000000", color = "muted-foreground" },
		[".chat-copy-button:hover"] = { background = "list-hover", color = "foreground" },
		[".chat-copy-done"] = { width = 20, height = 20, radius = 5, background = "#00000000", color = "accent" },
	},
	example = {
		key = "answer",
		text = "Three tests changed.",
		ui.text { "Three tests changed.", wrap = true },
	},
	usage = [[local chat_copy = use "chat-copy"

-- in view
chat_copy { key = row.key, text = row.text, mine = true, copied = state.copied == row.key,
	chat_prompt { text = row.text } }

-- in update: `on` once copied, and not `on` at the next click elsewhere
if msg.copied then
	state.copied = if msg.on then msg.copied elseif state.copied == msg.copied then nil else state.copied
end]],

	build = function(props: Props)
		local text = props.text or ""
		local copied = props.copied == true
		local key = props.key or "message"
		local shows = text ~= "" and not props.pending
		return ui.column {
			key = props.key,
			class = "chat-copy",
			outside = if copied then { copied = key, on = false } else nil,
			-- A box with nothing to send takes no `to`.
			to = if copied then props.to else nil,
			props[1],
			(shows or props.branch) and ui.row {
				class = "chat-copy-bar",
				-- Out by the button's own edge, so the icon lines up with the words.
				float = if props.mine then { bottom = 0, right = -3 } else { bottom = 0, left = -3 },
				props.branch and ui.button {
					class = "chat-copy-button", small = true, variant = "ghost", icon = "git-branch",
					tooltip = "Fork from this message", to = "parent",
					msg = { branch = { chat = props.branch, before = key } },
				},
				shows and ui.button {
					class = if copied then "chat-copy-done" else "chat-copy-button",
					icon = if copied then "check" else "copy",
					small = true,
					variant = "ghost",
					tooltip = if copied then "Copied" else "Copy",
					copy = text,
					msg = { copied = key, on = true },
					to = props.to,
				},
			},
		}
	end,
}
