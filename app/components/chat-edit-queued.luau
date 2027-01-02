-- Editing a queued prompt keeps its position, hidden context and files.
-- Retain the original token while editing, including across a remote edit.
local queued_row = use "chat-queued-row"

return component {
	title = "Edit Queued Message",
	category = "Data",
	icon = "pencil",
	description = "Edit a message while it waits for the current turn to finish.",
	when = "Inside chat-waiting for an editable queue entry.",
	props = { ["chat"] = "Chat id", ["data"] = "Queue entry and current chat capabilities" },
	example = { id = "example", chat = "example", data = { queued = { id = "q1", text = "Try green" } } },
	init = function()
		return {}
	end,
	update = function(state: any, msg: any, props: any)
		local queued = props.data.queued
		if type(msg) == "table" and (msg.unqueue or msg.send_now) then
			return state, { { to = "parent", msg = msg } }
		elseif msg == "edit" then
			return { text = queued.text, token = queued.edit_token }
		elseif msg == "cancel" then
			return {}
		elseif type(msg) == "table" and msg.msg == "change" then
			state.text = msg.value
		elseif msg == "save" and state.token and not state.waiting then
			state.waiting = true
			return state, { { to = "provider:chat", msg = {
				chat = props.chat, edit_queued = queued.id, token = state.token, replacement = state.text,
			} } }
		elseif type(msg) == "table" and msg.action == "edit_queued" then
			if msg.ok then return {} end
			state.waiting, state.error = false, msg.error
		end
		return state
	end,
	build = function(props: any, state: any)
		if not state.token then
			return ui.row { gap = "small", align = "center",
				ui.column { grow = true, queued_row(props.data) },
				ui.button { icon = "pencil", small = true, variant = "ghost", tooltip = "Edit queued message", msg = "edit" },
			}
		end
		local stale = state.token ~= props.data.queued.edit_token and not state.waiting
		local error = if stale then "This message changed. Cancel and reopen to edit it." else state.error
		return ui.column { gap = "small",
			ui.input { id = "edit", value = state.text, multiline = true, rows = 3, change = "change" },
			error and ui.text { error, wrap = true, size = "small" },
			ui.row { gap = "small", justify = "end",
				ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel", disabled = state.waiting },
				ui.button { "Save edit", small = true, variant = "primary", msg = "save", disabled = stale or state.waiting or not string.match(state.text, "%S") },
			},
		}
	end,
}
