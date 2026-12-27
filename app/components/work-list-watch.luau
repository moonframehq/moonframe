-- How the chats of a `work-list`'s items are, read apart from the list: a
-- chat's record changes with each word its agent writes, and the list draws
-- again only when what it shows of one does. It draws nothing, and tells the
-- list `{ doing = { [item id] = { title?, state } } }`.

local work_list_data = use "work-list-data"
local work_list_told = use "work-list-told"
local data: any = work_list_data {}

type Props = {
	id: string?,
	-- The chat of each item, by the item's id.
	chats: { [string]: string }?,
}

return component {
	title = "Work List Watch",
	category = "Lists",
	icon = "eye",
	description = "Tells a `work-list` as the chats of its items start, wait or end; it draws nothing.",
	when = "Inside `work-list` only.",
	props = {
		["chats"] = "the chat of each item, by the item's id",
	},
	example = { id = "example" },

	init = function()
		return {}
	end,

	update = function(state: any, msg: any)
		-- From `work-list-told`, on to the list.
		return state, if type(msg) == "table" and msg.doing then { { to = "parent", msg = msg } } else {}
	end,

	build = function(props: Props, _: any, app: any)
		-- With no chat left it says that too.
		local records: { [string]: any } = {}
		for _, chat in (props.chats and app and app.chat and app.chat.chats) or {} do
			records[chat.id] = chat
		end
		local doing: { [string]: any } = {}
		local said: { string } = {}
		for item, id in props.chats or {} do
			local chat = records[id]
			if chat then
				local view = chat.view
				local state = if chat.waiting then "waiting" elseif view and view.status == "working" then "working" else "there"
				local title = view and view.title
				doing[item] = { title = title, state = state }
				table.insert(said, `{item} {state} {title or ""}`)
			end
		end
		table.sort(said)
		return work_list_told { id = `t{data.sum(table.concat(said, "\n"))}`, doing = doing }
	end,
}
