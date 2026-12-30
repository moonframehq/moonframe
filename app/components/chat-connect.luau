-- What stands under `agent-chat`'s field while there is no agent, in place of
-- the installed ones to pick from: the way to get one before anything is sent,
-- and back.

type Props = { setup: any, open: boolean? }

return component {
	title = "Chat Connect",
	category = "Data",
	icon = "plug",
	description = "The button under a chat's field that opens the setup of an agent, and puts it away again.",
	when = "`agent-chat` draws it with `compact` while its `setup` stands in the way; for the setup itself pass `setup.card` there.",
	props = {
		["setup"] = "`agent-chat`'s: without its `later` the card shows already, so this only says there is no agent yet",
		["open"] = "the card shows: the button puts it away",
	},
	example = { setup = { later = true } },

	build = function(props: Props)
		if not (props.setup and props.setup.later) then
			return ui.text { "No agent yet", class = "chat-box-quiet" }
		elseif props.open then
			return ui.button { "Not now", icon = "chevron-left", small = true, variant = "ghost", msg = "connect" }
		end
		return ui.button { "Install an agent", icon = "download", small = true, variant = "outline", msg = "connect" }
	end,
}
